//! Repositories in storage whose identity this node can't verify.
//!
//! Storage listings skip these, so they would otherwise vanish from the app.

use std::collections::BTreeSet;
use std::ops::Deref as _;

use serde::Serialize;
use ts_rs::TS;

use radicle::cob::identity::{self, Identity};
use radicle::crypto::PublicKey;
use radicle::git;
use radicle::identity::doc::GetPayload as _;
use radicle::identity::{Doc, RepoId};
use radicle::node::AliasStore;
use radicle::storage::git::{Repository, Storage};
use radicle::storage::{ReadRepository, ReadStorage};

use crate::cobs::Author;
use crate::error::Error;

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "repo/")]
pub struct UnloadableRepo {
    #[ts(as = "String")]
    pub rid: RepoId,
    /// Name in the first identity document. The RID commits to that
    /// document, so it is authentic, but it may be out of date.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// Description in the first identity document.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub description: Option<String>,
    /// The only delegate of the first identity document.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub founder: Option<Author>,
    /// Why the identity can't be loaded.
    pub reason: String,
    /// People whose data this node lacks to verify the identity.
    pub missing: Vec<Author>,
    /// The copy holds the user's own namespace, so deleting it may lose data.
    pub local_data: bool,
    /// The copy lacks `refs/rad/id`. Fetching into it can't succeed, since
    /// the node loads the local identity first.
    pub damaged: bool,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "repo/")]
pub struct FetchOutcome {
    /// What is still missing, or `None` once the identity loads.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub repo: Option<UnloadableRepo>,
    /// Whether any seed answered a fetch.
    pub reached: bool,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "repo/")]
pub struct UnloadableRepoSummary {
    #[ts(as = "String")]
    pub rid: RepoId,
    /// Name in the first identity document, see [`UnloadableRepo::name`].
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// The copy holds the user's own namespace, so it mustn't be pruned.
    pub local_data: bool,
}

/// Every repository in storage whose identity document doesn't load.
pub fn list(storage: &Storage) -> Result<Vec<UnloadableRepoSummary>, Error> {
    let mut repos = Vec::new();
    for entry in std::fs::read_dir(storage.path())? {
        let entry = entry?;
        let name = entry.file_name();
        // Hidden entries and temporary clones (`<rid>.tmp`) aren't repositories.
        if !entry.file_type()?.is_dir()
            || name.to_string_lossy().starts_with('.')
            || std::path::Path::new(&name).extension().is_some()
        {
            continue;
        }
        let Ok(rid) = RepoId::try_from(name) else {
            continue;
        };
        match storage.repository(rid) {
            Ok(repo) if load_problem(&repo).is_none() => {}
            Ok(repo) => repos.push(UnloadableRepoSummary {
                rid,
                name: root_doc(&repo, rid)
                    .and_then(|doc| doc.project())
                    .and_then(Result::ok)
                    .map(|project| project.name().to_string()),
                local_data: holds_namespace(&repo, &storage.info().key),
            }),
            Err(_) => repos.push(UnloadableRepoSummary {
                rid,
                name: None,
                local_data: true,
            }),
        }
    }
    repos.sort_by(|a, b| (&a.name, a.rid).cmp(&(&b.name, b.rid)));

    Ok(repos)
}

/// Why the repository list would skip `repo`, which checks the same things.
fn load_problem(repo: &Repository) -> Option<String> {
    let doc = match repo.identity_doc() {
        Ok(doc) => doc.doc,
        Err(err) => return Some(err.to_string()),
    };
    let Some(payload) = doc
        .payload()
        .get(radicle::identity::doc::PayloadId::project())
    else {
        return Some("the identity document has no project payload".to_owned());
    };
    crate::repo::ProjectPayloadData::try_from((*payload).clone())
        .err()
        .map(|err| format!("the project payload can't be read: {err}"))
}

/// Whether any ref of `key`'s namespace is in `repo`. Unknown counts as yes.
pub(crate) fn holds_namespace(repo: &Repository, key: &PublicKey) -> bool {
    repo.backend
        .references_glob(&format!("refs/namespaces/{key}/*"))
        .map_or(true, |mut refs| refs.next().is_some())
}

/// The first identity document, which is the one the RID commits to.
fn root_doc(repo: &Repository, rid: RepoId) -> Option<Doc> {
    let blob = repo.backend.find_blob(rid.deref().into()).ok()?;
    Doc::from_blob(&blob).ok()
}

/// What is known about `rid` and who to fetch to verify its identity.
/// Returns `None` if the identity loads.
pub fn diagnose(
    storage: &Storage,
    rid: RepoId,
    aliases: &impl AliasStore,
    local: &PublicKey,
) -> Result<Option<UnloadableRepo>, Error> {
    let repo = match storage.repository(rid) {
        Ok(repo) => repo,
        Err(err) => {
            return Ok(Some(UnloadableRepo {
                rid,
                name: None,
                description: None,
                founder: None,
                reason: err.to_string(),
                missing: Vec::new(),
                local_data: true,
                damaged: true,
            }));
        }
    };
    let Some(reason) = load_problem(&repo) else {
        return Ok(None);
    };

    let root_doc = root_doc(&repo, rid);
    let founder = root_doc
        .as_ref()
        .filter(|doc| doc.delegates().len() == 1)
        .map(|doc| *doc.delegates().first());
    let project = root_doc
        .as_ref()
        .and_then(|doc| doc.project())
        .and_then(Result::ok);

    let mut missing = BTreeSet::new();
    let has_namespace = |key: &PublicKey| {
        repo.reference_oid(key, &git::refs::storage::SIGREFS_BRANCH)
            .is_ok()
    };

    // Authors of identity operations that none of their own refs vouch for.
    if let Some(root) = identity_root(&repo, rid, founder.as_ref().map(|did| **did)) {
        match radicle::cob::object::info::unreachable_authors(
            &repo,
            &identity::TYPENAME,
            &root.into(),
        ) {
            Ok(authors) => missing.extend(authors),
            Err(err) => log::warn!("Can't tell who {rid} is missing: {err}"),
        }
    }
    // Namespaces the advertised identity head needs: delegates who may hold
    // deciding votes, and authors of votes on rejected revisions.
    if let Ok(head) = repo.identity_head() {
        match Identity::discover_namespaces(&repo, head, None) {
            Ok(keys) => missing.extend(keys.into_iter().filter(|key| !has_namespace(key))),
            Err(err) => log::warn!("Can't discover the namespaces {rid} needs: {err}"),
        }
    }
    if let Some(founder) = &founder
        && !has_namespace(founder)
    {
        missing.insert(**founder);
    }
    missing.remove(local);

    Ok(Some(UnloadableRepo {
        rid,
        name: project.as_ref().map(|p| p.name().to_string()),
        description: project.as_ref().map(|p| p.description().to_string()),
        founder: founder.map(|did| Author::new(&did, aliases)),
        reason,
        missing: missing
            .into_iter()
            .map(|key| Author::new(&key.into(), aliases))
            .collect(),
        local_data: holds_namespace(&repo, local),
        damaged: repo
            .backend
            .refname_to_id(radicle::storage::git::CANONICAL_IDENTITY.as_str())
            .is_err(),
    }))
}

/// The root of the identity COB, as the repository or any namespace has it.
/// A candidate counts only if its document is the one the RID commits to.
fn identity_root(repo: &Repository, rid: RepoId, founder: Option<PublicKey>) -> Option<git::Oid> {
    if let Ok(root) = repo.identity_root() {
        return Some(root);
    }
    let remotes = repo
        .remote_ids()
        .ok()?
        .filter_map(Result::ok)
        .filter(|remote| Some(*remote) != founder);
    founder.into_iter().chain(remotes).find_map(|remote| {
        let root = repo
            .reference_oid(&remote, &git::refs::storage::IDENTITY_ROOT)
            .ok()?;
        Doc::load_at(root, repo)
            .is_ok_and(|doc| doc.blob == *rid)
            .then_some(root)
    })
}
