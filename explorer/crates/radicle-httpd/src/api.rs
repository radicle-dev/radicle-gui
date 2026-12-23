use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use serde_json::{json, Value};

use radicle::identity::doc::PayloadId;
use radicle::identity::{DocAt, RepoId};
use radicle::issue::cache::Issues as _;
use radicle::node::routing::Store;
use radicle::patch::cache::Patches as _;
use radicle::storage::git::Repository;
use radicle::storage::{ReadRepository, ReadStorage};
use radicle::{git, web, Profile};
#[cfg(feature = "artifacts")]
use radicle_artifact::{cache_db_path, Releases};
use tokio::sync::RwLock;

mod error;
mod job_index;
mod json;
pub(crate) mod query;
mod v1;

pub(crate) use radicle_search::query::SearchClient;

use crate::api::error::Error;
use crate::cache::Cache;
use crate::Options;

pub const RADICLE_HTTPD_VERSION: &str = env!("RADICLE_HTTPD_VERSION");

/// Prefix of a qualified branch reference.
const REFS_HEADS: &str = "refs/heads/";

/// Thread-safe wrapper around radicle's web configuration.
///
/// This struct provides concurrent read/write access to web configuration
/// that can be dynamically reloaded (e.g., via SIGHUP) without restarting the server.
/// All access is synchronized via an async [`RwLock`] to prevent race conditions.
#[derive(Clone)]
pub struct WebConfig {
    inner: Arc<RwLock<web::Config>>,
}

impl WebConfig {
    /// Creates a new WebConfig from a [`Profile`]'s web configuration.
    pub fn from_profile(profile: &Profile) -> Self {
        let config = profile.config.web.clone();
        Self {
            inner: Arc::new(RwLock::new(config)),
        }
    }

    /// Return the underlying web configuration.
    pub async fn read(&self) -> web::Config {
        self.inner.read().await.clone()
    }

    /// Atomically updates the config by applying a function while holding the write lock.
    /// This prevents lost updates when multiple tasks attempt concurrent modifications.
    pub async fn update<F>(&self, f: F)
    where
        F: FnOnce(&mut web::Config),
    {
        let mut config = self.inner.write().await;
        f(&mut config);
    }
}

#[derive(Clone)]
pub struct Context {
    profile: Arc<Profile>,
    cache: Option<Cache>,
    web_config: WebConfig,
    /// Search backend client, present only when configured via
    /// `RADICLE_SEARCH_URL`. When absent, listing and search fall back to
    /// the storage walk.
    search: Option<SearchClient>,
    /// The repo aliases configured via `--alias`, mapping each alias to its
    /// [`RepoId`]. Used to resolve alias path segments to a repo and to
    /// advertise a repo's short name in its info.
    repo_aliases: Arc<HashMap<String, RepoId>>,
    /// Permits for diffing commits, see [`Context::diff_permit`].
    diffs: Arc<tokio::sync::Semaphore>,
    /// Locks for filling job indexes, see [`Context::job_fills`].
    job_fills: Arc<job_index::JobFills>,
    /// Permits for looking up jobs, see [`Context::job_lookup_permit`].
    job_lookups: Arc<tokio::sync::Semaphore>,
}

impl Context {
    /// The number of commit diffs computed at the same time. Each one stays
    /// within about 150 MiB under the diff limits in `api::v1::repos`, so
    /// this bounds httpd's memory under many concurrent requests for large
    /// diffs.
    const CONCURRENT_DIFFS: usize = 4;

    /// The number of job lookups run at the same time. Each one takes about
    /// 40 MiB on a repository with 10,000 jobs, mostly for listing its job
    /// refs, so this bounds httpd's memory under many concurrent requests for
    /// jobs.
    const CONCURRENT_JOB_LOOKUPS: usize = 8;

    pub fn new(
        profile: Arc<Profile>,
        web_config: WebConfig,
        options: &Options,
    ) -> anyhow::Result<Self> {
        // Search is optional and resolved at runtime: build a client only
        // when configured. A construction failure is non-fatal — httpd still
        // starts and serves everything from the storage walk.
        let search = match &options.search {
            Some(cfg) => match SearchClient::new(
                &cfg.url,
                cfg.api_key.as_deref(),
                &cfg.index_name,
                cfg.query_timeout,
            ) {
                Ok(client) => {
                    tracing::info!(
                        "search backend enabled: url={} index={}",
                        cfg.url,
                        cfg.index_name
                    );
                    Some(client)
                }
                Err(e) => {
                    tracing::warn!(
                        "failed to construct search backend client, \
                         falling back to storage walk: {e:#}"
                    );
                    None
                }
            },
            None => None,
        };

        Ok(Self {
            profile: profile.clone(),
            cache: options.cache.map(Cache::new),
            web_config,
            search,
            repo_aliases: Arc::new(options.aliases.clone()),
            diffs: Arc::new(tokio::sync::Semaphore::new(Self::CONCURRENT_DIFFS)),
            job_fills: Arc::default(),
            job_lookups: Arc::new(tokio::sync::Semaphore::new(Self::CONCURRENT_JOB_LOOKUPS)),
        })
    }

    /// The locks that serialise job lookups on a repository until its job
    /// index is filled.
    pub(crate) fn job_fills(&self) -> &job_index::JobFills {
        &self.job_fills
    }

    /// Wait for a permit to look up jobs, or fail with [`error::Error::Busy`]
    /// after [`Context::DIFF_PERMIT_TIMEOUT`]. The permit is held until it is
    /// dropped, so a request whose client disconnects keeps it while its
    /// blocking task runs.
    #[allow(clippy::result_large_err)]
    pub(crate) async fn job_lookup_permit(
        &self,
    ) -> Result<tokio::sync::OwnedSemaphorePermit, error::Error> {
        match tokio::time::timeout(
            Self::DIFF_PERMIT_TIMEOUT,
            self.job_lookups.clone().acquire_owned(),
        )
        .await
        {
            Ok(Ok(permit)) => Ok(permit),
            Ok(Err(_)) | Err(_) => Err(error::Error::Busy),
        }
    }

    /// How long a request waits for a permit to diff commits before it
    /// fails. Waiting requests take no memory beyond the request itself.
    const DIFF_PERMIT_TIMEOUT: Duration = Duration::from_secs(10);

    /// Wait for a permit to diff commits, or fail with [`error::Error::Busy`]
    /// after [`Context::DIFF_PERMIT_TIMEOUT`]. The permit is held until it
    /// is dropped, so a request whose client disconnects keeps it while its
    /// blocking task runs.
    #[allow(clippy::result_large_err)]
    pub(crate) async fn diff_permit(
        &self,
    ) -> Result<tokio::sync::OwnedSemaphorePermit, error::Error> {
        match tokio::time::timeout(
            Self::DIFF_PERMIT_TIMEOUT,
            self.diffs.clone().acquire_owned(),
        )
        .await
        {
            Ok(Ok(permit)) => Ok(permit),
            Ok(Err(_)) | Err(_) => Err(error::Error::Busy),
        }
    }

    /// Resolve a repo path segment (RID or alias) to a [`RepoId`], mapping an
    /// unknown segment to [`Error::NotFound`].
    #[allow(clippy::result_large_err)]
    pub(crate) fn resolve_repo(&self, repo: &str) -> Result<RepoId, error::Error> {
        crate::resolve_rid(repo, &self.repo_aliases).ok_or(error::Error::NotFound)
    }

    /// Return the configured alias for a repo, if any. When several aliases
    /// point at the same repo, the lexicographically smallest is returned so
    /// the result is stable across requests.
    fn repo_alias(&self, rid: &RepoId) -> Option<String> {
        self.repo_aliases
            .iter()
            .filter(|(_, id)| *id == rid)
            .map(|(alias, _)| alias.clone())
            .min()
    }

    #[cfg(test)]
    pub fn set_repo_aliases(&mut self, aliases: HashMap<String, RepoId>) {
        self.repo_aliases = Arc::new(aliases);
    }

    /// The search backend client, if one is configured and reachable at
    /// startup. `None` means listing and search use the storage walk.
    pub fn search(&self) -> Option<&SearchClient> {
        self.search.as_ref()
    }

    /// Repo metadata for listings. Leaves out the release counts, because
    /// they read every release of the repo.
    #[allow(clippy::result_large_err)]
    pub fn repo_info(&self, repo: &Repository, doc: DocAt) -> Result<repo::Info, error::Error> {
        self.build_repo_info(repo, doc, false)
    }

    /// Repo metadata for a single repo, with the release counts.
    #[allow(clippy::result_large_err)]
    pub fn repo_info_with_releases(
        &self,
        repo: &Repository,
        doc: DocAt,
    ) -> Result<repo::Info, error::Error> {
        self.build_repo_info(repo, doc, true)
    }

    #[allow(clippy::result_large_err)]
    fn build_repo_info(
        &self,
        repo: &Repository,
        doc: DocAt,
        with_releases: bool,
    ) -> Result<repo::Info, error::Error> {
        let DocAt { doc, .. } = doc;
        let rid = repo.id();

        let aliases = self.profile.aliases();
        let delegates = doc
            .delegates()
            .iter()
            .map(|did| json::Author::new(did).as_json(&aliases))
            .collect::<Vec<_>>();
        let db = &self.profile.database()?;
        let seeding = db.count(&rid).unwrap_or_default();

        // Heartwood resolves this from the `xyz.radicle.crefs` symbolic HEAD,
        // falling back to the project payload, so it works for repos that have
        // neither a name nor a description. Reported qualified, to match the
        // crefs payload and the keys of `refs`.
        //
        // Only ever a branch: explorer is branch-shaped throughout, so a
        // HEAD resolving elsewhere leaves the repo without a default branch
        // rather than a tag rendered as a branch it is not.
        let default_branch = doc
            .default_branch()
            .ok()
            .filter(|branch| branch.as_str().starts_with(REFS_HEADS))
            .map(|branch| branch.to_string());

        // Counts are computed rather than declared, so they can differ between
        // seeds. A count this node cannot determine is omitted: zero is a claim
        // we would not be entitled to make.
        let patches = self
            .profile
            .patches(repo)
            .ok()
            .and_then(|patches| patches.counts().ok());
        let issues = self
            .profile
            .issues(repo)
            .ok()
            .and_then(|issues| issues.counts().ok());

        let mut cobs = json!({});
        if let Some(issues) = &issues {
            cobs["issues"] = json!(issues);
        }
        if let Some(patches) = &patches {
            cobs["patches"] = json!(patches);
        }
        if with_releases {
            add_releases_count(&mut cobs, repo, &self.profile);
        }

        // Compat: older clients read the counts and the head from inside the
        // project payload. Server: remove this and the `head` below in a major
        // release, see docs/api-changes.md.
        //
        // Those clients require every field of `meta`, so when one is missing
        // `meta` is left out. The project payload is still sent, for newer
        // clients to read the name and description from.
        //
        // `meta.releases` stays a single number, the releases a user can browse.
        let head = repo.head().ok().map(|(_, oid)| oid);
        let legacy_meta = match (head, &issues, &patches) {
            (Some(head), Some(_), Some(_)) => {
                let mut meta = cobs.clone();
                meta["head"] = json!(head);
                if let Some(releases) = cobs.get("releases") {
                    let count = ["delegate", "other"]
                        .iter()
                        .filter_map(|bucket| releases[*bucket].as_u64())
                        .sum::<u64>();
                    meta["releases"] = json!(count);
                }
                Some(meta)
            }
            _ => None,
        };

        let payloads: BTreeMap<PayloadId, Value> = doc
            .payload()
            .iter()
            .map(|(id, payload)| {
                let mut value = json!({ "data": payload });
                if id == PayloadId::project() {
                    if let Some(meta) = &legacy_meta {
                        value["meta"] = json!(meta);
                    }
                }
                (id.clone(), value)
            })
            .collect();

        let refs = canonical_refs(repo, &doc)
            .inspect_err(|e| tracing::warn!("failed to read canonical refs for {rid}: {e}"))
            .unwrap_or_default();

        Ok(repo::Info {
            payloads,
            cobs,
            default_branch,
            delegates,
            threshold: doc.threshold(),
            visibility: doc.visibility().clone(),
            rid,
            seeding,
            refs,
            alias: self.repo_alias(&rid),
        })
    }

    /// Get a repository by RID, checking to make sure we're allowed to view it.
    /// When its identity can't be loaded, the error names the people whose
    /// data the node lacks to verify it, see [`Context::listed_repo`].
    #[allow(clippy::result_large_err)]
    pub fn repo(&self, rid: RepoId) -> Result<(Repository, DocAt), error::Error> {
        let repo = self.profile.storage.repository(rid)?;
        let doc = match repo.identity_doc() {
            Ok(doc) => doc,
            Err(err) => return Err(self.identity_error(&repo, err.into())),
        };
        // Don't allow accessing private repos.
        if doc.visibility().is_private() {
            return Err(Error::NotFound);
        }
        Ok((repo, doc))
    }

    /// Like [`Context::repo`], for listings, which skip the repos that fail:
    /// it doesn't work out why an identity can't be loaded.
    #[allow(clippy::result_large_err)]
    pub fn listed_repo(&self, rid: RepoId) -> Result<(Repository, DocAt), error::Error> {
        let repo = self.profile.storage.repository(rid)?;
        let doc = repo.identity_doc()?;
        if doc.visibility().is_private() {
            return Err(Error::NotFound);
        }
        Ok((repo, doc))
    }

    /// The error for a repository whose identity failed to load with `err`.
    ///
    /// Nothing here is verified, so a repository counts as private if the
    /// document its RID commits to is, or the one at its identity head.
    fn identity_error(&self, repo: &Repository, err: error::Error) -> error::Error {
        use radicle::cob::identity::{Identity, TYPENAME};
        use radicle::git::refs::storage::{IDENTITY_ROOT, SIGREFS_BRANCH};
        use radicle::identity::Doc;

        let rid = repo.id();
        let Some(root_doc) = repo
            .backend
            .find_blob((*rid).into())
            .ok()
            .and_then(|blob| Doc::from_blob(&blob).ok())
        else {
            return Error::NotFound;
        };
        let head = repo.identity_head().ok();
        let head_is_private = head
            .and_then(|head| Doc::load_at(head, repo).ok())
            .is_some_and(|doc| doc.visibility().is_private());
        if root_doc.visibility().is_private() || head_is_private {
            return Error::NotFound;
        }
        let founder = (root_doc.delegates().len() == 1).then(|| **root_doc.delegates().first());
        let has_namespace =
            |key: &radicle::crypto::PublicKey| repo.reference_oid(key, &SIGREFS_BRANCH).is_ok();
        let mut missing = std::collections::BTreeSet::new();

        // The root of the identity COB, as the repository or any namespace
        // has it. A namespace's counts only if its document is the one the
        // RID commits to.
        let root = repo.identity_root().ok().or_else(|| {
            let remotes = repo
                .remote_ids()
                .ok()?
                .filter_map(Result::ok)
                .filter(|remote| Some(*remote) != founder);
            founder.into_iter().chain(remotes).find_map(|remote| {
                let root = repo.reference_oid(&remote, &IDENTITY_ROOT).ok()?;
                Doc::load_at(root, repo)
                    .is_ok_and(|doc| doc.blob == *rid)
                    .then_some(root)
            })
        });
        // Authors of identity operations that none of their own refs vouch for.
        if let Some(root) = root {
            match radicle::cob::object::info::unreachable_authors(repo, &TYPENAME, &root.into()) {
                Ok(authors) => missing.extend(authors),
                Err(e) => tracing::warn!("can't tell who {rid} is missing: {e}"),
            }
        }
        // Namespaces the identity head needs: delegates who may hold deciding
        // votes, and authors of votes on rejected revisions.
        if let Some(head) = head {
            match Identity::discover_namespaces(repo, head, None) {
                Ok(keys) => missing.extend(keys.into_iter().filter(|key| !has_namespace(key))),
                Err(e) => tracing::warn!("can't discover the namespaces {rid} needs: {e}"),
            }
        }
        if let Some(founder) = founder.filter(|founder| !has_namespace(founder)) {
            missing.insert(founder);
        }
        missing.remove(self.profile.id());

        if missing.is_empty() {
            return err;
        }
        Error::UnverifiableIdentity {
            rid,
            authors: json::unreachable_authors(&missing, &self.profile.aliases()),
            total: missing.len(),
        }
    }

    /// Returns a reference to the thread-safe web configuration.
    ///
    /// Use this instead of accessing [`radicle::web::Config`] from the [`Profile`] to ensure
    /// you get the latest config after dynamic reloads.
    pub fn web_config(&self) -> &WebConfig {
        &self.web_config
    }

    #[cfg(test)]
    pub fn profile(&self) -> &Arc<Profile> {
        &self.profile
    }
}

/// Add the bucketed release counts to a repo's `cobs` object. A count this
/// node cannot determine is omitted, like the issue and patch counts.
#[cfg(feature = "artifacts")]
fn add_releases_count(cobs: &mut Value, repo: &Repository, profile: &Profile) {
    let Some(counts) = Releases::open_cached(repo, cache_db_path(profile.cobs()))
        .ok()
        .and_then(|releases| releases.counts().ok())
    else {
        return;
    };

    cobs["releases"] = json!({
        "delegate": counts.delegate,
        "delegateRedacted": counts.delegate_redacted,
        "other": counts.other,
        "otherRedacted": counts.other_redacted,
    });
}

/// Without artifact support there is no release store, so the key is omitted.
/// Its absence is how clients learn this node cannot serve releases.
#[cfg(not(feature = "artifacts"))]
fn add_releases_count(_cobs: &mut Value, _repo: &Repository, _profile: &Profile) {}

/// Run a blocking closure on the blocking thread pool.
///
/// Repository reads go through libgit2 and the COB cache, which are
/// synchronous and can take seconds on large repositories. Running them
/// directly in a handler would pin a runtime worker for the call's full
/// duration and let a slow read stall every other request. [`Context`] is
/// cheaply cloneable (it holds only `Arc`s), so callers move a clone into `f`.
pub(crate) async fn blocking<T, F>(f: F) -> Result<T, Error>
where
    F: FnOnce() -> Result<T, Error> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(f).await?
}

pub trait ReadCanonicalRefs {
    fn find_by_pattern(
        &self,
        pattern: &git::fmt::refspec::QualifiedPattern,
    ) -> Result<Vec<(git::fmt::RefString, git::Oid)>, error::Error>;
}

pub trait PeelToCommit {
    fn peel_to_commit(&self, oid: git::Oid) -> Result<git::Oid, git::raw::Error>;
}

pub trait ResolveTag {
    fn resolve_tag(&self, oid: git::Oid) -> Result<repo::Tag, git::raw::Error>;
}

impl ReadCanonicalRefs for Repository {
    fn find_by_pattern(
        &self,
        pattern: &git::fmt::refspec::QualifiedPattern,
    ) -> Result<Vec<(git::fmt::RefString, git::Oid)>, error::Error> {
        let mut refs = Vec::new();
        for r in self.backend.references_glob(pattern.as_str())? {
            let r = match r {
                Ok(r) => r,
                Err(e) => {
                    tracing::warn!("skipping unreadable ref matching {pattern}: {e}");
                    continue;
                }
            };
            let Some(refname) = r
                .name()
                .ok()
                .and_then(|n| git::fmt::RefString::try_from(n).ok())
            else {
                continue;
            };
            let Some(oid) = r.target().map(git::Oid::from) else {
                continue;
            };
            refs.push((refname, oid));
        }
        Ok(refs)
    }
}

impl PeelToCommit for Repository {
    fn peel_to_commit(&self, oid: git::Oid) -> Result<git::Oid, git::raw::Error> {
        let obj = self.backend.find_object(oid.into(), None)?;
        let commit = obj.peel_to_commit()?;
        Ok(commit.id().into())
    }
}

impl ResolveTag for Repository {
    fn resolve_tag(&self, oid: git::Oid) -> Result<repo::Tag, git::raw::Error> {
        // Annotated tag: carries tagger/message.
        if let Ok(tag) = self.backend.find_tag(oid.into()) {
            return Ok(repo::Tag {
                commit: tag.target_id().into(),
                tagger: tag.tagger().map(|t| repo::Tagger {
                    name: t.name().unwrap_or_default().to_owned(),
                    email: t.email().unwrap_or_default().to_owned(),
                    timestamp: t.when().seconds(),
                }),
                message: tag.message().ok().flatten().map(str::to_owned),
            });
        }
        // Lightweight tag: ref points directly at a commit.
        let commit = self.backend.find_commit(oid.into())?;
        Ok(repo::Tag {
            commit: commit.id().into(),
            tagger: None,
            message: None,
        })
    }
}

#[allow(clippy::result_large_err)]
fn canonical_refs<R: ReadCanonicalRefs + PeelToCommit + ResolveTag>(
    repo: &R,
    doc: &radicle::identity::Doc,
) -> Result<repo::CanonicalReferences, error::Error> {
    let crefs = doc.canonical_refs()?;
    let raw: radicle::git::canonical::rules::RawRules = crefs.rules().clone().into();
    canonical_refs_for_patterns(repo, raw.iter().map(|(p, _)| p))
}

#[allow(clippy::result_large_err)]
fn canonical_refs_for_patterns<'a, R, I>(
    repo: &R,
    patterns: I,
) -> Result<repo::CanonicalReferences, error::Error>
where
    R: ReadCanonicalRefs + PeelToCommit + ResolveTag,
    I: IntoIterator<Item = &'a git::fmt::refspec::QualifiedPattern<'static>>,
{
    let mut canonical = repo::CanonicalReferences::default();
    for pattern in patterns {
        let matches = match repo.find_by_pattern(pattern) {
            Ok(matches) => matches,
            Err(e) => {
                tracing::warn!("skipping canonical refs rule {pattern}: {e}");
                continue;
            }
        };
        for (refname, oid) in matches {
            if refname.as_str().starts_with("refs/tags/") {
                match repo.resolve_tag(oid) {
                    Ok(tag) => {
                        canonical.tags.insert(refname, tag);
                    }
                    Err(e) => tracing::warn!("skipping canonical tag {refname}: {e}"),
                }
            } else {
                match repo.peel_to_commit(oid) {
                    Ok(commit) => {
                        canonical.refs.insert(refname, commit);
                    }
                    Err(e) => tracing::warn!("skipping canonical ref {refname}: {e}"),
                }
            }
        }
    }
    Ok(canonical)
}

/// Compat: explorer and the Open Graph worker call the API at `/api/v1` until
/// explorer drops httpd 0.30. Server: remove in the first major release after
/// they switch to `/api`, see docs/api-changes.md.
pub fn router(ctx: Context) -> Router {
    let routes = v1::router(ctx);
    routes.clone().nest("/v1", routes)
}

mod search {
    use std::cmp::Ordering;
    use std::collections::BTreeMap;

    use serde::{Deserialize, Serialize};
    use serde_json::json;

    use radicle::identity::doc::{GetPayload as _, Payload, PayloadId};
    use radicle::identity::RepoId;
    use radicle::node::routing::Store;
    use radicle::node::{AliasStore, Database};
    use radicle::profile::Aliases;
    use radicle::storage::RepositoryInfo;

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct SearchQueryString {
        pub q: Option<String>,
        pub page: Option<usize>,
        pub per_page: Option<usize>,
    }

    #[derive(Serialize, Deserialize, Eq, Debug)]
    pub struct SearchResult {
        pub rid: RepoId,
        pub payloads: BTreeMap<PayloadId, Payload>,
        pub delegates: Vec<serde_json::Value>,
        pub seeds: usize,
        #[serde(skip)]
        pub index: usize,
    }

    impl SearchResult {
        pub fn new(
            q: &str,
            info: RepositoryInfo,
            db: &Database,
            aliases: &Aliases,
        ) -> Option<Self> {
            if info.doc.visibility().is_private() {
                return None;
            }
            let Some(Ok(Some(index))) = info.doc.project().map(|p| p.map(|p| p.name().find(q)))
            else {
                return None;
            };
            let seeds = db.count(&info.rid).unwrap_or_default();
            let delegates = info
                .doc
                .delegates()
                .iter()
                .map(|did| match aliases.alias(did) {
                    Some(alias) => json!({
                        "id": did,
                        "alias": alias,
                    }),
                    None => json!({
                        "id": did,
                    }),
                })
                .collect::<Vec<_>>();

            Some(SearchResult {
                rid: info.rid,
                payloads: info.doc.payload().clone(),
                delegates,
                seeds,
                index,
            })
        }
    }

    impl Ord for SearchResult {
        fn cmp(&self, other: &Self) -> Ordering {
            let primary = match (self.index, other.index) {
                (0, 0) => self.seeds.cmp(&other.seeds),
                (0, _) => Ordering::Less,
                (_, 0) => Ordering::Greater,
                _ => self.seeds.cmp(&other.seeds),
            };
            primary.then_with(|| self.rid.cmp(&other.rid))
        }
    }

    impl PartialOrd for SearchResult {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
            Some(self.cmp(other))
        }
    }

    impl PartialEq for SearchResult {
        fn eq(&self, other: &Self) -> bool {
            self.rid == other.rid
        }
    }
}

mod repo {
    use std::collections::BTreeMap;

    use serde::Serialize;
    use serde_json::Value;

    use radicle::git::fmt::RefString;
    use radicle::git::Oid;
    use radicle::identity::doc::PayloadId;
    use radicle::identity::{RepoId, Visibility};

    #[derive(Default, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CanonicalReferences {
        pub tags: BTreeMap<RefString, Tag>,
        pub refs: BTreeMap<RefString, Oid>,
    }

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Tag {
        pub commit: Oid,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tagger: Option<Tagger>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub message: Option<String>,
    }

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Tagger {
        pub name: String,
        pub email: String,
        pub timestamp: i64,
    }

    /// Repos info.
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Info {
        pub payloads: BTreeMap<PayloadId, Value>,
        /// Repo-level COB counts. Each is absent when this node cannot
        /// determine it; the object itself is always present.
        pub cobs: Value,
        /// The qualified default branch, resolved from either the canonical
        /// refs or the project payload. Absent when neither names a branch.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub default_branch: Option<String>,
        pub delegates: Vec<Value>,
        pub threshold: usize,
        pub visibility: Visibility,
        pub rid: RepoId,
        pub seeding: usize,
        pub refs: CanonicalReferences,
        /// The alias configured for this repo via `--alias`, if any.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub alias: Option<String>,
    }
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;

    use crate::test;

    #[tokio::test]
    async fn test_v1_serves_the_api() {
        let tmp = tempfile::tempdir().unwrap();
        let app = super::router(test::seed(tmp.path()));

        for (path, v1_path) in [("/", "/v1"), ("/repos?show=all", "/v1/repos?show=all")] {
            let response = test::get(&app, path).await;
            let v1_response = test::get(&app, v1_path).await;

            assert_eq!(v1_response.status(), StatusCode::OK);
            assert_eq!(v1_response.json().await, response.json().await);
        }
    }

    #[tokio::test]
    async fn test_web_config_accessor() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = test::seed(tmp.path());

        let config = ctx.web_config.read().await;
        assert_eq!(config.pinned.repositories.len(), 0);
    }

    #[tokio::test]
    async fn test_web_config_reload_simulation() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = test::seed(tmp.path());

        {
            let config = ctx.web_config.read().await;
            assert_eq!(config.pinned.repositories.len(), 0);
            assert_eq!(config.description, None);
        }

        {
            ctx.web_config
                .update(|config| {
                    config.description = Some("Updated description".to_string());
                    config.avatar_url = Some("https://example.com/avatar.png".to_string());
                })
                .await;
        }

        {
            let config = ctx.web_config.read().await;
            assert_eq!(config.description, Some("Updated description".to_string()));
            assert_eq!(
                config.avatar_url,
                Some("https://example.com/avatar.png".to_string())
            );
        }
    }

    #[tokio::test]
    async fn test_web_config_concurrent_reads() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = test::seed(tmp.path());

        let mut handles = vec![];
        for _ in 0..10 {
            let ctx_clone = ctx.clone();
            let handle = tokio::spawn(async move {
                let config = ctx_clone.web_config.read().await;
                config.pinned.repositories.len()
            });
            handles.push(handle);
        }

        for handle in handles {
            handle.await.unwrap();
        }
    }

    #[tokio::test]
    async fn test_web_config_preserves_data_across_reads() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = test::seed(tmp.path());

        {
            ctx.web_config
                .update(|config| {
                    config.banner_url = Some("https://example.com/banner.png".to_string());
                })
                .await;
        }

        for _ in 0..5 {
            let config = ctx.web_config.read().await;
            assert_eq!(
                config.banner_url,
                Some("https://example.com/banner.png".to_string())
            );
        }
    }

    #[tokio::test]
    async fn test_profile_immutable_after_reload() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = test::seed(tmp.path());
        let original_key = ctx.profile.public_key;
        let original_home = ctx.profile.home.path().to_path_buf();

        {
            ctx.web_config
                .update(|config| {
                    config.description = Some("Updated".to_string());
                    config.avatar_url = Some("https://example.com/new-avatar.png".to_string());
                })
                .await;
        }

        assert_eq!(ctx.profile.public_key, original_key);
        assert_eq!(ctx.profile.home.path(), original_home);
    }

    #[tokio::test]
    async fn test_empty_pinned_repos_transitions() {
        use radicle::identity::RepoId;
        use std::str::FromStr;

        let tmp = tempfile::tempdir().unwrap();
        let ctx = test::seed(tmp.path());

        assert_eq!(ctx.web_config.read().await.pinned.repositories.len(), 0);

        let rid1 = RepoId::from_str("rad:z4FucBZHZMCsxTyQE1dfE2YR59Qbp").unwrap();
        let rid2 = RepoId::from_str("rad:z4GypKmh1gkEfmkXtarcYnkvtFUfE").unwrap();

        {
            ctx.web_config
                .update(|config| {
                    config.pinned.repositories.insert(rid1);
                    config.pinned.repositories.insert(rid2);
                })
                .await;
        }
        assert_eq!(ctx.web_config.read().await.pinned.repositories.len(), 2);

        {
            ctx.web_config
                .update(|config| {
                    config.pinned.repositories.clear();
                })
                .await;
        }
        assert_eq!(ctx.web_config.read().await.pinned.repositories.len(), 0);
    }

    mod refs {
        use std::str::FromStr;

        use radicle::git::fmt::RefStr;
        use radicle::identity::RepoId;
        use radicle::storage::{ReadRepository, ReadStorage};

        use crate::test;

        fn r(s: &str) -> &RefStr {
            RefStr::try_from_str(s).unwrap()
        }

        #[test]
        fn test_canonical_refs_synthesized_without_config() {
            let tmp = tempfile::tempdir().unwrap();
            let ctx = test::seed(tmp.path());
            let rid = RepoId::from_str(test::RID).unwrap();

            let repo = ctx.profile.storage.repository(rid).unwrap();
            let doc = repo.identity_doc().unwrap();

            let refs = super::super::canonical_refs(&repo, &doc.doc).unwrap();
            assert!(refs.tags.is_empty());
            assert!(refs.refs.contains_key(r("refs/heads/master")));
        }

        #[test]
        fn test_repo_info_includes_refs() {
            let tmp = tempfile::tempdir().unwrap();
            let ctx = test::seed(tmp.path());
            let rid = RepoId::from_str(test::RID).unwrap();

            let (repo, doc) = ctx.repo(rid).unwrap();
            let info = ctx.repo_info(&repo, doc).unwrap();

            assert!(info.refs.tags.is_empty());
            assert!(info.refs.refs.contains_key(r("refs/heads/master")));
        }

        #[test]
        fn test_multi_peer_canonical_refs() {
            let tmp = tempfile::tempdir().unwrap();
            let ctx = test::seed_multi_peer(tmp.path());
            let rid = RepoId::from_str(test::RID).unwrap();

            let repo = ctx.profile.storage.repository(rid).unwrap();
            let doc = repo.identity_doc().unwrap();

            let refs = super::super::canonical_refs(&repo, &doc.doc).unwrap();

            assert!(refs.refs.contains_key(r("refs/heads/master")));
            assert!(refs.tags.contains_key(r("refs/tags/v1.0")));
            assert!(refs.refs.contains_key(r("refs/heads/feature/branch")));
            assert!(!refs.tags.contains_key(r("refs/tags/v2.0-rc")));
            // Fixture uses a lightweight tag (ref → commit, no tag object).
            let tag = refs.tags.get(r("refs/tags/v1.0")).unwrap();
            assert!(tag.tagger.is_none());
            assert!(tag.message.is_none());
        }

        mod mock {
            use std::collections::{HashMap, HashSet};
            use std::str::FromStr;

            use radicle::git;
            use radicle::git::fmt::refspec::{PatternString, QualifiedPattern};
            use radicle::git::fmt::RefString;

            use crate::api::error;
            use crate::api::{
                canonical_refs_for_patterns, repo, PeelToCommit, ReadCanonicalRefs, ResolveTag,
            };

            struct StubRepo {
                refs: HashMap<String, Vec<(RefString, git::Oid)>>,
                failing_patterns: HashSet<String>,
                peel_errors: HashMap<git::Oid, String>,
                annotated_tags: HashMap<git::Oid, (String, String, i64, String)>,
            }

            impl ReadCanonicalRefs for StubRepo {
                fn find_by_pattern(
                    &self,
                    pattern: &QualifiedPattern,
                ) -> Result<Vec<(RefString, git::Oid)>, error::Error> {
                    if self.failing_patterns.contains(pattern.as_str()) {
                        return Err(error::Error::NotFound);
                    }
                    Ok(self.refs.get(pattern.as_str()).cloned().unwrap_or_default())
                }
            }

            impl PeelToCommit for StubRepo {
                fn peel_to_commit(&self, oid: git::Oid) -> Result<git::Oid, git::raw::Error> {
                    if let Some(msg) = self.peel_errors.get(&oid) {
                        Err(git::raw::Error::from_str(msg))
                    } else {
                        Ok(oid)
                    }
                }
            }

            impl ResolveTag for StubRepo {
                fn resolve_tag(&self, oid: git::Oid) -> Result<repo::Tag, git::raw::Error> {
                    if let Some(msg) = self.peel_errors.get(&oid) {
                        return Err(git::raw::Error::from_str(msg));
                    }
                    let (tagger, message) = self
                        .annotated_tags
                        .get(&oid)
                        .map(|(name, email, ts, msg)| {
                            (
                                Some(repo::Tagger {
                                    name: name.clone(),
                                    email: email.clone(),
                                    timestamp: *ts,
                                }),
                                Some(msg.clone()),
                            )
                        })
                        .unwrap_or((None, None));
                    Ok(repo::Tag {
                        commit: oid,
                        tagger,
                        message,
                    })
                }
            }

            fn pat(s: &str) -> QualifiedPattern<'static> {
                QualifiedPattern::from_patternstr(&PatternString::try_from(s).unwrap())
                    .unwrap()
                    .to_owned()
            }

            fn oid(hex: &str) -> git::Oid {
                git::Oid::from_str(hex).unwrap()
            }

            fn refname(s: &str) -> RefString {
                RefString::try_from(s).unwrap()
            }

            #[test]
            fn classifies_tags_and_non_tags() {
                let head = oid("1111111111111111111111111111111111111111");
                let tag = oid("2222222222222222222222222222222222222222");
                let heads = pat("refs/heads/*");
                let tags = pat("refs/tags/*");
                let stub = StubRepo {
                    refs: HashMap::from([
                        (
                            heads.as_str().to_owned(),
                            vec![(refname("refs/heads/main"), head)],
                        ),
                        (
                            tags.as_str().to_owned(),
                            vec![(refname("refs/tags/v1"), tag)],
                        ),
                    ]),
                    failing_patterns: HashSet::new(),
                    peel_errors: HashMap::new(),
                    annotated_tags: HashMap::new(),
                };

                let result = canonical_refs_for_patterns(&stub, [&heads, &tags]).unwrap();
                assert_eq!(result.refs.get(&refname("refs/heads/main")), Some(&head));
                assert_eq!(
                    result.tags.get(&refname("refs/tags/v1")).map(|t| t.commit),
                    Some(tag),
                );
                assert!(!result.tags.contains_key(&refname("refs/heads/main")));
                assert!(!result.refs.contains_key(&refname("refs/tags/v1")));
            }

            #[test]
            fn annotated_tag_metadata_is_included() {
                let tag = oid("3333333333333333333333333333333333333333");
                let pattern = pat("refs/tags/*");
                let stub = StubRepo {
                    refs: HashMap::from([(
                        pattern.as_str().to_owned(),
                        vec![(refname("refs/tags/v1"), tag)],
                    )]),
                    failing_patterns: HashSet::new(),
                    peel_errors: HashMap::new(),
                    annotated_tags: HashMap::from([(
                        tag,
                        (
                            "Alice".to_owned(),
                            "alice@example.com".to_owned(),
                            1700000000i64,
                            "Release v1".to_owned(),
                        ),
                    )]),
                };

                let result = canonical_refs_for_patterns(&stub, [&pattern]).unwrap();
                let resolved = result.tags.get(&refname("refs/tags/v1")).unwrap();
                assert_eq!(resolved.message.as_deref(), Some("Release v1"));
                let tagger = resolved.tagger.as_ref().unwrap();
                assert_eq!(tagger.name, "Alice");
                assert_eq!(tagger.email, "alice@example.com");
                assert_eq!(tagger.timestamp, 1700000000);
            }

            #[test]
            fn skips_refs_whose_peel_fails() {
                let good = oid("1111111111111111111111111111111111111111");
                let bad = oid("2222222222222222222222222222222222222222");
                let heads = pat("refs/heads/*");
                let stub = StubRepo {
                    refs: HashMap::from([(
                        heads.as_str().to_owned(),
                        vec![
                            (refname("refs/heads/ok"), good),
                            (refname("refs/heads/broken"), bad),
                        ],
                    )]),
                    failing_patterns: HashSet::new(),
                    peel_errors: HashMap::from([(bad, "missing".to_owned())]),
                    annotated_tags: HashMap::new(),
                };

                let result = canonical_refs_for_patterns(&stub, [&heads]).unwrap();
                assert_eq!(result.refs.get(&refname("refs/heads/ok")), Some(&good));
                assert!(!result.refs.contains_key(&refname("refs/heads/broken")));
            }

            #[test]
            fn skips_rules_whose_lookup_fails() {
                let head = oid("1111111111111111111111111111111111111111");
                let heads = pat("refs/heads/*");
                let tags = pat("refs/tags/*");
                let stub = StubRepo {
                    refs: HashMap::from([(
                        heads.as_str().to_owned(),
                        vec![(refname("refs/heads/main"), head)],
                    )]),
                    failing_patterns: HashSet::from([tags.as_str().to_owned()]),
                    peel_errors: HashMap::new(),
                    annotated_tags: HashMap::new(),
                };

                let result = canonical_refs_for_patterns(&stub, [&tags, &heads]).unwrap();
                assert_eq!(result.refs.get(&refname("refs/heads/main")), Some(&head));
                assert!(result.tags.is_empty());
            }

            #[test]
            fn empty_patterns_yield_empty_result() {
                let stub = StubRepo {
                    refs: HashMap::new(),
                    failing_patterns: HashSet::new(),
                    peel_errors: HashMap::new(),
                    annotated_tags: HashMap::new(),
                };
                let result: Vec<&QualifiedPattern<'static>> = vec![];
                let result = canonical_refs_for_patterns(&stub, result).unwrap();
                assert!(result.refs.is_empty());
                assert!(result.tags.is_empty());
            }
        }
    }
}
