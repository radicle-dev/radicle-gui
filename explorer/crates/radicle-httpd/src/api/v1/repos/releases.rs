use std::collections::BTreeSet;

use axum::extract::State;
use axum::response::IntoResponse;
use axum::Json;
use serde_json::{json, Value};

use radicle::cob::change::Storage as _;
use radicle::cob::object::{info, Objects, Storage as _};
use radicle::cob::store::access::ReadOnly;
use radicle::cob::store::Store;
use radicle::cob::{ObjectId, Op};
use radicle::git::Oid;
use radicle::identity::Did;
use radicle::node::AliasStore;
use radicle::storage::git::Repository;

use radicle_artifact::display::{CommitTitle, TagName};
use radicle_artifact::trust::{is_author_or_delegate, Scope, Trust};
use radicle_artifact::{
    cache_db_path, Action, Artifact, Cid, Filters, Release, ReleaseId, Releases, TYPENAME,
};

use crate::api;
use crate::api::error::Error;
use crate::api::json::Author;
use crate::api::query::{ReleaseScope, ReleasesQuery, MAX_PER_PAGE};
use crate::api::Context;
use crate::axum_extra::{Path, Query};

/// Default number of releases returned per page.
const DEFAULT_PER_PAGE: usize = 30;

/// The redactions among the changes that were left out of a release: those
/// that can't be verified, and every change made on top of one.
///
/// A redaction withdraws an artifact only when its author or a delegate makes
/// it, and none of these is known to belong to the release. So an artifact one
/// of them [`Self::may_withdraw`] is `unverified` and has no locations: no
/// reader may offer a download that a missing change may have withdrawn.
#[derive(Default)]
struct LeftOutRedactions {
    redactions: Vec<(Did, Cid)>,
    /// The authors of changes whose actions couldn't be read. Such a change
    /// may redact any artifact its author can withdraw.
    undecodable: BTreeSet<Did>,
    /// A change that was left out couldn't be loaded, or the references
    /// couldn't be listed, so any artifact may be redacted.
    unknown: bool,
}

impl LeftOutRedactions {
    /// Any artifact may be redacted.
    fn unknown() -> Self {
        Self {
            unknown: true,
            ..Self::default()
        }
    }

    /// Read the redactions that were left out of the release `id`, given the
    /// `refs` to it.
    fn load(repo: &Repository, id: &ObjectId, refs: &Objects) -> Self {
        let mut left_out = Self::default();
        for entry in info::pruned_entries(repo, refs, &TYPENAME, id) {
            let Ok(entry) = repo.load(entry) else {
                return Self::unknown();
            };
            let author = Did::from(*entry.author());
            let Ok(op) = Op::<Action>::try_from(&entry) else {
                left_out.undecodable.insert(author);
                continue;
            };
            for action in op.actions {
                if let Action::Redact { cid, .. } = action {
                    left_out.redactions.push((author, cid));
                }
            }
        }

        left_out
    }

    fn may_withdraw(&self, cid: &Cid, artifact: &Artifact, delegates: &BTreeSet<Did>) -> bool {
        let withdraws = |did: &Did| is_author_or_delegate(did, artifact.author(), delegates);

        self.unknown
            || self.undecodable.iter().any(withdraws)
            || self
                .redactions
                .iter()
                .any(|(did, redacted)| redacted == cid && withdraws(did))
    }
}

/// Serialize a single artifact. Locations are flattened across contributors
/// into `{ user, url }` entries; attestations are the attesting nodes;
/// redactions carry the flagging user and its reason; metadata is only what
/// its author or a delegate wrote. An artifact that a change in `left_out` may
/// withdraw is `unverified` and has no locations.
fn artifact_json(
    cid: &Cid,
    artifact: &Artifact,
    delegates: &BTreeSet<Did>,
    left_out: &LeftOutRedactions,
    aliases: &impl AliasStore,
) -> Value {
    let unverified = left_out.may_withdraw(cid, artifact, delegates);
    let locations = artifact
        .locations()
        .iter()
        .filter(|_| !unverified)
        .flat_map(|(did, urls)| {
            urls.iter()
                .map(move |url| json!({ "user": Author::new(did).as_json(aliases), "url": url }))
        })
        .collect::<Vec<_>>();
    let attestations = artifact
        .attestations()
        .iter()
        .map(|did| Author::new(did).as_json(aliases))
        .collect::<Vec<_>>();
    let redactions = artifact
        .redactions()
        .iter()
        .map(|(did, reason)| json!({ "user": Author::new(did).as_json(aliases), "reason": reason }))
        .collect::<Vec<_>>();

    let mut value = json!({
        "cid": cid.to_string(),
        "name": artifact.name(),
        "author": Author::new(artifact.author()).as_json(aliases),
        "locations": locations,
        "attestations": attestations,
        "redactions": redactions,
        "metadata": artifact.trusted_metadata(delegates),
    });
    if unverified {
        value["unverified"] = true.into();
    }

    value
}

/// Serialize a release. The COB has no title field: it is resolved from the
/// tag message when a tag is linked, otherwise the commit summary. `filters`
/// omits the artifacts hidden under the current view; `None` keeps all of
/// them, as a release fetched by id does. `left_out` are the redactions among
/// the changes that were left out of the release, see [`artifact_json`].
fn release_json(
    id: ReleaseId,
    release: &Release,
    repo: &Repository,
    aliases: &impl AliasStore,
    delegates: &BTreeSet<Did>,
    left_out: &LeftOutRedactions,
    filters: Option<Filters>,
) -> Value {
    let title = release
        .tag()
        .and_then(|tag| repo.title(tag))
        .or_else(|| repo.title(release.oid()));
    let tag_name = release.tag().and_then(|tag| repo.tag_name(tag));

    let artifacts = release
        .artifacts()
        .iter()
        .filter(|(_, artifact)| filters.is_none_or(|f| f.shows_artifact(artifact)))
        .map(|(cid, artifact)| artifact_json(cid, artifact, delegates, left_out, aliases))
        .collect::<Vec<_>>();

    json!({
        "id": id.to_string(),
        "oid": release.oid(),
        "tag": release.tag(),
        "tagName": tag_name,
        "title": title,
        "createdAt": release.timestamp().as_secs(),
        "creator": Author::new(release.creator()).as_json(aliases),
        "artifacts": artifacts,
    })
}

/// The filters a listed release shows its artifacts under. A release page opens
/// on the delegates' artifacts, so a teaser counts those in either scope.
fn listed_filters(filters: Filters<'_>) -> Filters<'_> {
    match filters.scope {
        Scope::All => filters,
        Scope::Trusted | Scope::Untrusted => Filters {
            scope: Scope::Trusted,
            ..filters
        },
    }
}

/// Get repo releases list, newest first.
/// `GET /repos/:rid/releases`
///
/// Scoped to releases created by a delegate, or with `scope=untrusted` to
/// those by non-delegates, so the two scopes never overlap. Each release lists
/// only the artifacts authored by a delegate, in either scope. Artifacts
/// redacted by a trusted party are hidden unless `showRedacted=true`. A release
/// whose artifacts were all redacted is hidden with them; a release with no
/// artifacts is shown.
///
/// The releases come from the release cache, which doesn't say which changes
/// were left out of a release. So the changes to each release on the page are
/// checked against the repository's references, which are listed once. A
/// release with changes left out is `unverified`.
pub async fn list_handler(
    State(ctx): State<Context>,
    Path(rid): Path<String>,
    Query(qs): Query<ReleasesQuery>,
) -> impl IntoResponse {
    let rid = ctx.resolve_repo(&rid)?;
    let releases = api::blocking(move || {
        let (repo, _) = ctx.repo(rid)?;
        let aliases = ctx.profile.aliases();
        let ReleasesQuery {
            page,
            per_page,
            scope,
            all_authors,
            show_redacted,
        } = qs;
        let page = page.unwrap_or(0);
        let per_page = per_page.unwrap_or(DEFAULT_PER_PAGE).min(MAX_PER_PAGE);

        // Read through the SQLite cache; it self-warms on read and is shared
        // with other release reads on this node. `list` is sorted newest
        // first and lazy, so only the rows up to the requested page are read.
        let store = Releases::open_cached(&repo, cache_db_path(ctx.profile.cobs()))?;
        // A web node has no local user, so only delegates are trusted unless
        // widened.
        let filters = Filters {
            trust: Trust::new(store.delegates(), None),
            scope: match (scope, all_authors) {
                (Some(ReleaseScope::Untrusted), _) => Scope::Untrusted,
                (None, Some(true)) => Scope::All,
                _ => Scope::Trusted,
            },
            include_redacted: show_redacted.unwrap_or(false),
        };
        let page = store
            .list()?
            .filter_map(Result::ok)
            .filter(|(_, release)| filters.shows_release(release))
            .skip(page.saturating_mul(per_page))
            .take(per_page)
            .collect::<Vec<_>>();
        let refs = if page.is_empty() {
            Ok(Default::default())
        } else {
            repo.types(&TYPENAME)
        };
        let no_refs = Objects::default();
        let releases = page
            .into_iter()
            .map(|(id, release)| {
                let (left_out, unverified) = match &refs {
                    Ok(refs) => {
                        let refs = refs.get(&id).unwrap_or(&no_refs);
                        let unreachable =
                            info::reachability(&repo, &TYPENAME, &id, refs).unreachable_authors;
                        if unreachable.is_empty() {
                            (LeftOutRedactions::default(), false)
                        } else {
                            (LeftOutRedactions::load(&repo, &id, refs), true)
                        }
                    }
                    Err(_) => (LeftOutRedactions::unknown(), true),
                };

                let mut value = release_json(
                    ReleaseId::from(id),
                    &release,
                    &repo,
                    &aliases,
                    store.delegates(),
                    &left_out,
                    Some(listed_filters(filters)),
                );
                if unverified {
                    value["unverified"] = true.into();
                }

                value
            })
            .collect::<Vec<_>>();

        Ok::<_, Error>(releases)
    })
    .await?;

    Ok::<_, Error>(Json(releases))
}

/// Get a single repo release by id, with all its artifacts.
/// `GET /repos/:rid/releases/:id`
pub async fn get_handler(
    State(ctx): State<Context>,
    Path((rid, release_id)): Path<(String, Oid)>,
) -> impl IntoResponse {
    let rid = ctx.resolve_repo(&rid)?;
    let value = api::blocking(move || {
        let (repo, _) = ctx.repo(rid)?;
        let aliases = ctx.profile.aliases();
        let id = ReleaseId::from(release_id);
        // Read from storage: the release cache doesn't say which changes were
        // left out of a release.
        let object = ObjectId::from(release_id);
        let loaded =
            Store::<Release, _, _>::open(&repo, ReadOnly)?.get_with_reachability(&object)?;
        let store = Releases::open(&repo)?;
        let left_out = if loaded.unreachable_authors.is_empty() {
            LeftOutRedactions::default()
        } else {
            match repo.objects(&TYPENAME, &object) {
                Ok(refs) => LeftOutRedactions::load(&repo, &object, &refs),
                Err(_) => LeftOutRedactions::unknown(),
            }
        };

        super::loaded_json(
            rid,
            loaded.object,
            &loaded.unreachable_authors,
            &aliases,
            |release| {
                release_json(
                    id,
                    release,
                    &repo,
                    &aliases,
                    store.delegates(),
                    &left_out,
                    None,
                )
            },
        )
    })
    .await?;

    Ok::<_, Error>(Json(value))
}

#[cfg(test)]
mod routes {
    use std::net::SocketAddr;
    use std::str::FromStr;

    use axum::extract::connect_info::MockConnectInfo;
    use axum::http::StatusCode;
    use axum::Router;
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use radicle::crypto::{Seed, SigningKey};
    use radicle::git::Oid;
    use radicle::identity::RepoId;
    use radicle::storage::WriteStorage;

    use radicle_artifact::{Cid, Releases};
    use url::Url;

    use crate::api::Context;
    use crate::test::{get, seed, DID, HEAD, PARENT, RID};

    /// A valid CIDv1 string; the release COB stores it verbatim.
    const CID: &str = "bafybeigdyrzt5sfp7udm7hu76uh7y26nf3efuylqabf3oclgtqy55fbzdi";
    /// A second, distinct CIDv1 string, for releases with more than one
    /// artifact.
    const CID_2: &str = "bafkr4ihjtgc6jaulcccny3jhc3ezxfjdgnp4vvt23nf6qqlrhpk764ufbu";
    const LOCATION: &str = "https://example.com/linux-amd64.tar.gz";

    /// The delegate signer seeded by `test::seed` (alias "seed").
    const DELEGATE_SEED: [u8; 32] = [0xff; 32];
    /// A signer that is not a delegate of the seeded repo.
    const NON_DELEGATE_SEED: [u8; 32] = [0xee; 32];

    fn app(ctx: Context) -> Router {
        super::super::router(ctx).layer(MockConnectInfo(SocketAddr::from(([127, 0, 0, 1], 8080))))
    }

    /// Create a release on the seeded repo at `HEAD`, signed by `seed`, with a
    /// single artifact and location. Returns the release id string.
    fn create_release(ctx: &Context, signer_seed: [u8; 32]) -> String {
        let signer = SigningKey::from_seed(Seed::new(signer_seed));
        let rid = RepoId::from_str(RID).unwrap();
        let repo = ctx.profile().storage.repository_mut(rid).unwrap();
        let oid = Oid::from_str(HEAD).unwrap();

        let mut releases = Releases::open(&repo).unwrap();
        let mut release = releases.create(oid, None, &signer).unwrap();
        let cid = Cid::from_str(CID).unwrap();
        release
            .register_artifact(cid, "linux-amd64".to_string(), &signer)
            .unwrap();
        release
            .add_location(cid, Url::parse(LOCATION).unwrap(), &signer)
            .unwrap();

        release.id().oid().to_string()
    }

    #[tokio::test]
    async fn test_repos_releases_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let app = app(seed(tmp.path()));
        let response = get(&app, format!("/repos/{RID}/releases")).await;

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.json().await, json!([]));
    }

    #[tokio::test]
    async fn test_repos_releases_list() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = seed(tmp.path());
        let id = create_release(&ctx, DELEGATE_SEED);
        let app = app(ctx);

        let response = get(&app, format!("/repos/{RID}/releases")).await;
        assert_eq!(response.status(), StatusCode::OK);

        // `createdAt` is stamped at COB-creation time, so drop it before
        // comparing against the fixed shape.
        let mut body = response.json().await;
        assert!(body[0]["createdAt"].as_u64().unwrap() > 0);
        body[0]["createdAt"].take();

        assert_eq!(
            body,
            json!([{
                "id": id,
                "oid": HEAD,
                "tag": null,
                "tagName": null,
                "title": "Add another folder",
                "createdAt": null,
                "creator": { "id": DID, "alias": "seed" },
                "artifacts": [{
                    "cid": CID,
                    "name": "linux-amd64",
                    "author": { "id": DID, "alias": "seed" },
                    "locations": [
                        { "user": { "id": DID, "alias": "seed" }, "url": LOCATION }
                    ],
                    "attestations": [],
                    "redactions": [],
                    "metadata": {},
                }],
            }])
        );
    }

    #[tokio::test]
    async fn test_repos_release_by_id() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = seed(tmp.path());
        let id = create_release(&ctx, DELEGATE_SEED);
        let app = app(ctx);

        let response = get(&app, format!("/repos/{RID}/releases/{id}")).await;
        assert_eq!(response.status(), StatusCode::OK);

        let body = response.json().await;
        assert_eq!(body["id"], json!(id));
        assert_eq!(body["oid"], json!(HEAD));
        assert_eq!(body["title"], json!("Add another folder"));
        assert_eq!(body["artifacts"][0]["cid"], json!(CID));
    }

    /// A release of the seeded repo by its delegate, with the artifact `CID`
    /// by the delegate and `CID_2` by `STRANGER`, each with a location, and the
    /// means to add changes to it that the node leaves out.
    struct LeftOut {
        ctx: Context,
        id: String,
    }

    const STRANGER: [u8; 32] = NON_DELEGATE_SEED;
    /// Someone whose reference is the only one to know the changes that are
    /// left out.
    const CARRIER: [u8; 32] = [0xdd; 32];

    fn signer(seed: [u8; 32]) -> SigningKey {
        SigningKey::from_seed(Seed::new(seed))
    }

    fn did(seed: [u8; 32]) -> String {
        use radicle::crypto::Signer as _;

        radicle::identity::Did::from(signer(seed).public_key()).to_string()
    }

    impl LeftOut {
        fn new(dir: &std::path::Path) -> Self {
            let ctx = seed(dir);
            let id = create_release(&ctx, DELEGATE_SEED);
            {
                let repo = ctx
                    .profile()
                    .storage
                    .repository_mut(RepoId::from_str(RID).unwrap())
                    .unwrap();
                let stranger = signer(STRANGER);
                let cid = Cid::from_str(CID_2).unwrap();
                let mut releases = Releases::open(&repo).unwrap();
                let mut release = releases.get_mut(&id.parse().unwrap()).unwrap();
                release
                    .register_artifact(cid, "eve-build".to_string(), &stranger)
                    .unwrap();
                release
                    .add_location(cid, Url::parse(LOCATION).unwrap(), &stranger)
                    .unwrap();
            }

            Self { ctx, id }
        }

        /// Store a change by `author` on top of `parent`, or of the release
        /// when `None`, without publishing it.
        fn change(
            &self,
            author: [u8; 32],
            parent: Option<Oid>,
            action: impl radicle::cob::store::CobAction + serde::Serialize,
        ) -> Oid {
            use radicle::storage::ReadStorage as _;
            use radicle::test::cob::store_tree_only_entry;

            let repo = self
                .ctx
                .profile()
                .storage
                .repository(RepoId::from_str(RID).unwrap())
                .unwrap();
            let parent = parent.unwrap_or_else(|| Oid::from_str(&self.id).unwrap());

            store_tree_only_entry(
                &repo,
                &signer(author),
                &radicle_artifact::TYPENAME,
                vec![parent],
                &[action],
                vec![],
            )
        }

        /// Point the reference of `owner` to the release at `entry`.
        fn publish(&self, owner: [u8; 32], entry: Oid) {
            use radicle::storage::ReadStorage as _;

            let repo = self
                .ctx
                .profile()
                .storage
                .repository(RepoId::from_str(RID).unwrap())
                .unwrap();
            radicle::test::cob::publish(
                &repo,
                &signer(owner),
                &radicle_artifact::TYPENAME,
                &self.id.parse().unwrap(),
                entry,
            );
        }

        fn redact(cid: &str) -> radicle_artifact::Action {
            radicle_artifact::Action::Redact {
                cid: Cid::from_str(cid).unwrap(),
                reason: "Compromised".to_owned(),
            }
        }

        fn attest(cid: &str) -> radicle_artifact::Action {
            radicle_artifact::Action::Attest {
                cid: Cid::from_str(cid).unwrap(),
            }
        }

        /// The release by id, and as the release list has it.
        async fn responses(&self) -> [serde_json::Value; 2] {
            let app = app(self.ctx.clone());
            let id = &self.id;
            let single = get(&app, format!("/repos/{RID}/releases/{id}")).await;
            assert_eq!(single.status(), StatusCode::OK);
            let list = get(&app, format!("/repos/{RID}/releases?allAuthors=true")).await;
            assert_eq!(list.status(), StatusCode::OK);
            let mut list = list.json().await;
            assert_eq!(list.as_array().unwrap().len(), 1);

            [single.json().await, list[0].take()]
        }
    }

    /// Assert that exactly the artifacts in `unverified` are, and that only
    /// the others have locations.
    fn assert_unverified(release: &serde_json::Value, unverified: &[&str]) {
        let artifacts = release["artifacts"].as_array().unwrap();
        assert_eq!(artifacts.len(), 2);
        for artifact in artifacts {
            let cid = artifact["cid"].as_str().unwrap();
            if unverified.contains(&cid) {
                assert_eq!(artifact["unverified"], json!(true), "{cid}");
                assert_eq!(artifact["locations"], json!([]), "{cid}");
            } else {
                assert_eq!(artifact.get("unverified"), None, "{cid}");
                assert_eq!(artifact["locations"][0]["url"], json!(LOCATION), "{cid}");
            }
            assert_eq!(artifact["redactions"], json!([]), "{cid}");
        }
    }

    #[tokio::test]
    async fn test_repos_release_redaction_on_top_of_unverified_change() {
        let tmp = tempfile::tempdir().unwrap();
        let release = LeftOut::new(tmp.path());
        // The delegate's own reference has their redaction, but it builds on a
        // change by someone whose reference doesn't have it. So both changes
        // are left out, and only the stranger is reported.
        let below = release.change(CARRIER, None, LeftOut::attest(CID));
        let redaction = release.change(DELEGATE_SEED, Some(below), LeftOut::redact(CID));
        release.publish(DELEGATE_SEED, redaction);

        let [single, listed] = release.responses().await;
        assert_eq!(
            single["unreachableAuthors"],
            json!([{ "id": did(CARRIER) }])
        );
        assert_unverified(&single, &[CID]);
        assert_unverified(&listed, &[CID]);
        assert_eq!(listed.get("unreachableAuthors"), None);
        assert_eq!(listed["unverified"], json!(true));
        assert_eq!(single.get("unverified"), None);

        // Without the changes that are left out, the release would be hidden
        // from the default list as fully redacted. It is listed, as the
        // release by id is shown.
        let app = app(release.ctx.clone());
        let body = get(&app, format!("/repos/{RID}/releases"))
            .await
            .json()
            .await;
        let artifacts = body[0]["artifacts"].as_array().unwrap();
        assert_eq!(artifacts.len(), 1);
        assert_eq!(artifacts[0]["cid"], json!(CID));
        assert_eq!(artifacts[0]["unverified"], json!(true));
        assert_eq!(artifacts[0]["locations"], json!([]));
    }

    #[tokio::test]
    async fn test_repos_release_unverified_changes_that_withdraw_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let release = LeftOut::new(tmp.path());
        // The redaction of someone who is neither the author of the artifact
        // nor a delegate wouldn't withdraw it.
        let redaction = release.change(STRANGER, None, LeftOut::redact(CID));
        // A change of the delegate that is only known from someone else's
        // reference may come from another release. It redacts nothing.
        let replayed = release.change(DELEGATE_SEED, Some(redaction), LeftOut::attest(CID_2));
        release.publish(CARRIER, replayed);

        let [single, listed] = release.responses().await;
        let unreachable = single["unreachableAuthors"].as_array().unwrap();
        assert_eq!(unreachable.len(), 2);
        assert!(unreachable.contains(&json!({ "id": DID, "alias": "seed" })));
        assert!(unreachable.contains(&json!({ "id": did(STRANGER) })));
        assert_unverified(&single, &[]);
        assert_unverified(&listed, &[]);
    }

    #[tokio::test]
    async fn test_repos_release_unverified_redaction_by_delegate() {
        let tmp = tempfile::tempdir().unwrap();
        let release = LeftOut::new(tmp.path());
        // A delegate may withdraw any artifact, but this change only redacts
        // one of them.
        let redaction = release.change(DELEGATE_SEED, None, LeftOut::redact(CID_2));
        release.publish(CARRIER, redaction);

        let [single, listed] = release.responses().await;
        assert_eq!(
            single["unreachableAuthors"],
            json!([{ "id": DID, "alias": "seed" }])
        );
        assert_unverified(&single, &[CID_2]);
        assert_unverified(&listed, &[CID_2]);
    }

    #[tokio::test]
    async fn test_repos_release_unverified_redaction_by_artifact_author() {
        let tmp = tempfile::tempdir().unwrap();
        let release = LeftOut::new(tmp.path());
        // The stranger may withdraw their own artifact, but not the delegate's.
        let own = release.change(STRANGER, None, LeftOut::redact(CID_2));
        let other = release.change(STRANGER, Some(own), LeftOut::redact(CID));
        release.publish(CARRIER, other);

        let [single, listed] = release.responses().await;
        assert_eq!(
            single["unreachableAuthors"],
            json!([{ "id": did(STRANGER) }])
        );
        assert_unverified(&single, &[CID_2]);
        assert_unverified(&listed, &[CID_2]);
    }

    #[tokio::test]
    async fn test_repos_release_unverified_change_that_cant_be_read() {
        let tmp = tempfile::tempdir().unwrap();
        let release = LeftOut::new(tmp.path());
        // A stranger's change that isn't one to a release may redact their own
        // artifact, but no one else's.
        let junk = release.change(
            STRANGER,
            None,
            radicle::cob::issue::Action::Label {
                labels: Default::default(),
            },
        );
        release.publish(CARRIER, junk);

        let [single, listed] = release.responses().await;
        assert_unverified(&single, &[CID_2]);
        assert_unverified(&listed, &[CID_2]);

        // Such a change by a delegate may redact any artifact.
        let unreadable = release.change(
            DELEGATE_SEED,
            None,
            radicle::cob::issue::Action::Label {
                labels: Default::default(),
            },
        );
        release.publish(CARRIER, unreadable);

        let [single, listed] = release.responses().await;
        assert_unverified(&single, &[CID, CID_2]);
        assert_unverified(&listed, &[CID, CID_2]);
    }

    #[tokio::test]
    async fn test_repos_release_unverifiable() {
        use radicle::storage::ReadStorage as _;
        use radicle::test::cob::{publish, store_tree_only_entry};
        use radicle_artifact::{Action, TYPENAME};

        let tmp = tempfile::tempdir().unwrap();
        let ctx = seed(tmp.path());
        let id = {
            let repo = ctx
                .profile()
                .storage
                .repository(RepoId::from_str(RID).unwrap())
                .unwrap();
            let create = [Action::Create {
                oid: Oid::from_str(HEAD).unwrap(),
                tag: None,
            }];
            // A release that is only known from someone else's reference.
            let root =
                store_tree_only_entry(&repo, &signer(STRANGER), &TYPENAME, vec![], &create, vec![]);
            publish(&repo, &signer(CARRIER), &TYPENAME, &root.into(), root);

            root
        };
        let app = app(ctx);

        let response = get(&app, format!("/repos/{RID}/releases/{id}")).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            response.json().await,
            json!({
                "error": "changes can't be verified",
                "code": 404,
                "rid": RID,
                "unreachableAuthors": [{ "id": did(STRANGER) }],
            })
        );

        let response = get(&app, format!("/repos/{RID}/releases?allAuthors=true")).await;
        assert_eq!(response.json().await, json!([]));
    }

    #[tokio::test]
    async fn test_repos_release_not_found() {
        let tmp = tempfile::tempdir().unwrap();
        let app = app(seed(tmp.path()));
        let response = get(
            &app,
            format!("/repos/{RID}/releases/ffffffffffffffffffffffffffffffffffffffff"),
        )
        .await;

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn test_repos_releases_scopes_are_disjoint() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = seed(tmp.path());
        let delegate_id = create_release(&ctx, DELEGATE_SEED);
        let other_id = create_release(&ctx, NON_DELEGATE_SEED);
        let app = app(ctx);
        let ids = |body: serde_json::Value| {
            body.as_array()
                .unwrap()
                .iter()
                .map(|release| release["id"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };

        // Default view is scoped to delegate creators.
        let response = get(&app, format!("/repos/{RID}/releases")).await;
        assert_eq!(ids(response.json().await), [delegate_id.as_str()]);

        // `scope=untrusted` shows only non-delegate creators.
        let response = get(&app, format!("/repos/{RID}/releases?scope=untrusted")).await;
        assert_eq!(ids(response.json().await), [other_id.as_str()]);

        // Older clients send `allAuthors=true` for every creator.
        let response = get(&app, format!("/repos/{RID}/releases?allAuthors=true")).await;
        let mut all = ids(response.json().await);
        all.sort();
        let mut expected = vec![delegate_id.as_str(), other_id.as_str()];
        expected.sort();
        assert_eq!(all, expected);
    }

    #[tokio::test]
    async fn test_repos_releases_list_hides_non_delegate_artifact() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = seed(tmp.path());

        // The delegate creates a release with two artifacts: its own, and
        // one registered by a non-delegate.
        {
            let signer = SigningKey::from_seed(Seed::new(DELEGATE_SEED));
            let other_signer = SigningKey::from_seed(Seed::new(NON_DELEGATE_SEED));
            let rid = RepoId::from_str(RID).unwrap();
            let repo = ctx.profile().storage.repository_mut(rid).unwrap();
            let oid = Oid::from_str(HEAD).unwrap();
            let mut releases = Releases::open(&repo).unwrap();
            let mut release = releases.create(oid, None, &signer).unwrap();

            let cid = Cid::from_str(CID).unwrap();
            release
                .register_artifact(cid, "linux-amd64".to_string(), &signer)
                .unwrap();

            let other_cid = Cid::from_str(CID_2).unwrap();
            release
                .register_artifact(other_cid, "eve-build".to_string(), &other_signer)
                .unwrap();
        }
        let app = app(ctx);

        // The release itself stays visible: its creator is a delegate. Only
        // the non-delegate's artifact is dropped from the list view.
        let response = get(&app, format!("/repos/{RID}/releases")).await;
        let body = response.json().await;
        let artifacts = body[0]["artifacts"].as_array().unwrap();
        assert_eq!(artifacts.len(), 1);
        assert_eq!(artifacts[0]["cid"], json!(CID));

        // A delegate created it, so it is not among the others' releases.
        let response = get(&app, format!("/repos/{RID}/releases?scope=untrusted")).await;
        assert_eq!(response.json().await, json!([]));
    }

    #[tokio::test]
    async fn test_repos_releases_list_only_delegate_artifacts() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = seed(tmp.path());

        // A delegate release with only a non-delegate artifact, and a
        // non-delegate release with an artifact by each.
        {
            let signer = SigningKey::from_seed(Seed::new(DELEGATE_SEED));
            let other_signer = SigningKey::from_seed(Seed::new(NON_DELEGATE_SEED));
            let rid = RepoId::from_str(RID).unwrap();
            let repo = ctx.profile().storage.repository_mut(rid).unwrap();
            let mut releases = Releases::open(&repo).unwrap();
            let cid = Cid::from_str(CID).unwrap();
            let other_cid = Cid::from_str(CID_2).unwrap();

            let mut release = releases
                .create(Oid::from_str(HEAD).unwrap(), None, &signer)
                .unwrap();
            release
                .register_artifact(other_cid, "eve-build".to_string(), &other_signer)
                .unwrap();

            let mut release = releases
                .create(Oid::from_str(PARENT).unwrap(), None, &other_signer)
                .unwrap();
            release
                .register_artifact(cid, "linux-amd64".to_string(), &signer)
                .unwrap();
            release
                .register_artifact(other_cid, "eve-build".to_string(), &other_signer)
                .unwrap();
        }
        let app = app(ctx);

        // The scope never widens to the non-delegate's artifact.
        let response = get(&app, format!("/repos/{RID}/releases")).await;
        let body = response.json().await;
        assert_eq!(body[0]["oid"], json!(HEAD));
        assert_eq!(body[0]["artifacts"], json!([]));

        // Among the others' releases too, only the delegate's artifact counts.
        let response = get(&app, format!("/repos/{RID}/releases?scope=untrusted")).await;
        let body = response.json().await;
        assert_eq!(body[0]["oid"], json!(PARENT));
        let artifacts = body[0]["artifacts"].as_array().unwrap();
        assert_eq!(artifacts.len(), 1);
        assert_eq!(artifacts[0]["cid"], json!(CID));
    }

    #[tokio::test]
    async fn test_repos_releases_hides_redacted_artifact() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = seed(tmp.path());

        // The delegate creates a release, then redacts its own artifact.
        {
            let signer = SigningKey::from_seed(Seed::new(DELEGATE_SEED));
            let rid = RepoId::from_str(RID).unwrap();
            let repo = ctx.profile().storage.repository_mut(rid).unwrap();
            let oid = Oid::from_str(HEAD).unwrap();
            let mut releases = Releases::open(&repo).unwrap();
            let mut release = releases.create(oid, None, &signer).unwrap();
            let cid = Cid::from_str(CID).unwrap();
            release
                .register_artifact(cid, "linux-amd64".to_string(), &signer)
                .unwrap();
            release
                .redact(cid, "bad build".to_string(), &signer)
                .unwrap();
        }
        let app = app(ctx);

        // With its only artifact redacted by a trusted party, the release has
        // nothing left to show and is hidden too.
        let response = get(&app, format!("/repos/{RID}/releases")).await;
        assert_eq!(response.json().await, json!([]));

        // `showRedacted=true` surfaces it, carrying the redaction reason.
        let response = get(&app, format!("/repos/{RID}/releases?showRedacted=true")).await;
        let body = response.json().await;
        assert_eq!(body[0]["artifacts"][0]["cid"], json!(CID));
        assert_eq!(
            body[0]["artifacts"][0]["redactions"][0]["reason"],
            json!("bad build")
        );
    }

    #[tokio::test]
    async fn test_repos_releases_shows_empty_release() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = seed(tmp.path());
        {
            let signer = SigningKey::from_seed(Seed::new(DELEGATE_SEED));
            let rid = RepoId::from_str(RID).unwrap();
            let repo = ctx.profile().storage.repository_mut(rid).unwrap();
            let mut releases = Releases::open(&repo).unwrap();
            releases
                .create(Oid::from_str(HEAD).unwrap(), None, &signer)
                .unwrap();
        }
        let app = app(ctx);

        // A release with no artifacts has nothing redacted, so the default
        // view shows it.
        let response = get(&app, format!("/repos/{RID}/releases")).await;
        let body = response.json().await;
        assert_eq!(body.as_array().unwrap().len(), 1);
        assert_eq!(body[0]["artifacts"], json!([]));
    }

    #[tokio::test]
    async fn test_repos_releases_alias_resolution() {
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = seed(tmp.path());
        ctx.set_repo_aliases(std::collections::HashMap::from_iter([(
            "hello".to_string(),
            RepoId::from_str(RID).unwrap(),
        )]));
        let id = create_release(&ctx, DELEGATE_SEED);
        let app = app(ctx);

        // Both release routes accept a configured alias in place of the RID.
        let response = get(&app, "/repos/hello/releases").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.json().await[0]["id"], json!(id));

        let response = get(&app, format!("/repos/hello/releases/{id}")).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.json().await["id"], json!(id));

        // An unknown alias is not found.
        let response = get(&app, "/repos/nope/releases").await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn test_repos_releases_per_page_is_clamped() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = seed(tmp.path());
        create_release(&ctx, DELEGATE_SEED);
        let app = app(ctx);

        // A caller requesting more than MAX_PER_PAGE must not be able to
        // widen the page beyond the cap.
        let response = get(&app, format!("/repos/{RID}/releases?perPage=1000")).await;
        assert_eq!(response.status(), StatusCode::OK);
        let len = response.json().await.as_array().unwrap().len();
        assert!(len <= crate::api::query::MAX_PER_PAGE);
    }
}
