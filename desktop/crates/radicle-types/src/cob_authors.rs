use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{LazyLock, Mutex};

use radicle::cob;
use radicle::crypto::PublicKey;
use radicle::git;
use radicle::identity::RepoId;
use radicle::storage::ReadStorage;
use radicle::storage::git::Storage;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::cobs::Author;
use crate::error::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "cob/")]
pub enum CobKind {
    Issue,
    Patch,
    Board,
    Release,
}

impl CobKind {
    pub fn typename(self) -> &'static cob::TypeName {
        match self {
            Self::Issue => &cob::issue::TYPENAME,
            Self::Patch => &cob::patch::TYPENAME,
            Self::Board => &radicle_board::TYPENAME,
            Self::Release => &radicle_artifact::TYPENAME,
        }
    }
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "cob/")]
pub struct CobMissing {
    /// Everyone but us whose changes can't be verified.
    pub authors: Vec<Author>,
    /// The repository only fetches from followed peers and delegates, and
    /// some of `authors` aren't followed, so fetching leaves them out until
    /// they are.
    pub to_follow: bool,
    /// Our own published version builds on changes by these authors that
    /// can't be verified. Heartwood refuses to update the object until they
    /// can be, since building on what remains would rewind our ref.
    pub blocking: Vec<Author>,
    /// Some changes can't be verified, including any by authors left out of
    /// `authors`.
    pub unverified: bool,
    /// Some of our own changes can't be verified.
    pub own: bool,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "cob/")]
pub struct CobAuthorsFetch {
    /// Authors still missing after the fetch.
    pub missing: Vec<Author>,
    /// Whether any seed answered a fetch.
    pub reached: bool,
}

/// The authors whose missing refs make heartwood refuse to update the object
/// for `local`, because our published tip builds on their changes.
pub fn blocking(
    storage: &Storage,
    rid: RepoId,
    kind: CobKind,
    id: git::Oid,
    local: &PublicKey,
) -> Result<BTreeSet<PublicKey>, Error> {
    use radicle::cob::object::Storage as _;

    let repo = storage.repository(rid)?;
    let typename = kind.typename();
    let object = cob::ObjectId::from(id);
    let refs = match repo.objects(typename, &object) {
        Ok(refs) => refs,
        Err(err) => {
            log::warn!("Can't list the refs of {rid}/{id}: {err}");
            return Ok(BTreeSet::new());
        }
    };
    Ok(cob::object::info::blocking_authors(
        &repo, &refs, typename, &object, local,
    ))
}

/// The head of each author's signed refs, or `None` where there is none. A
/// restore can only find something new once one of these moves.
pub fn sigrefs_heads(
    storage: &Storage,
    rid: RepoId,
    authors: impl IntoIterator<Item = PublicKey>,
) -> Result<BTreeMap<PublicKey, Option<git::Oid>>, Error> {
    let repo = storage.repository(rid)?;
    Ok(authors
        .into_iter()
        .map(|author| {
            let head = repo
                .backend
                .refname_to_id(&format!("refs/namespaces/{author}/refs/rad/sigrefs"))
                .ok()
                .map(git::Oid::from);
            (author, head)
        })
        .collect())
}

/// What [`restore`] found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Restored {
    /// Those who have a ref for the object now, restored or already there.
    pub present: Vec<PublicKey>,
    /// Those whose ref was brought back.
    pub restored: Vec<PublicKey>,
}

/// Restore the missing refs of `authors` for the object from their signed
/// refs history, as `rad cob restore` does. Each restore can read the
/// author's whole history.
pub fn restore(
    storage: &Storage,
    rid: RepoId,
    kind: CobKind,
    id: git::Oid,
    authors: &[PublicKey],
) -> Result<Restored, Error> {
    let repo = storage.repository(rid)?;
    let typename = kind.typename();
    let object = cob::ObjectId::from(id);
    let mut found = Restored::default();
    for author in authors {
        let name = format!("refs/namespaces/{author}/refs/cobs/{typename}/{id}");
        if repo.backend.refname_to_id(&name).is_ok() {
            found.present.push(*author);
            continue;
        }
        match cob::object::Storage::restore(&repo, author, typename, &object) {
            Ok(Some(_)) => {
                found.present.push(*author);
                found.restored.push(*author);
            }
            Ok(None) => {}
            Err(err) => log::warn!("Can't restore {rid}/{id} for {author}: {err}"),
        }
    }
    Ok(found)
}

/// The authors of changes to the object that can't be verified. The COB cache
/// records them for issues and patches; other objects are checked in storage,
/// and fail if that can't be done, as what they hide decides what is safe.
pub fn unreachable(
    profile: &radicle::Profile,
    rid: RepoId,
    kind: CobKind,
    id: git::Oid,
) -> Result<BTreeSet<PublicKey>, Error> {
    use radicle::issue::cache::Issues as _;
    use radicle::patch::cache::Patches as _;

    let repo = profile.storage.repository(rid)?;
    let cached = match kind {
        CobKind::Issue => profile
            .issues(&repo)?
            .get_with_reachability(&id.into())
            .map(|loaded| loaded.unreachable_authors)
            .map_err(|err| err.to_string()),
        CobKind::Patch => profile
            .patches(&repo)?
            .get_with_reachability(&id.into())
            .map(|loaded| loaded.unreachable_authors)
            .map_err(|err| err.to_string()),
        CobKind::Board | CobKind::Release => {
            return cob::object::info::unreachable_authors(&repo, kind.typename(), &id.into())
                .map_err(|err| Error::Unverifiable(err.to_string()));
        }
    };
    Ok(cached.unwrap_or_else(|err| {
        log::warn!("Can't tell whose changes {rid}/{id} is missing: {err}");
        Default::default()
    }))
}

pub fn authors(
    profile: &radicle::Profile,
    keys: BTreeSet<PublicKey>,
    ignore: impl Fn(&PublicKey) -> bool,
) -> Vec<Author> {
    let aliases = profile.aliases();
    keys.into_iter()
        .filter(|key| !ignore(key))
        .map(|key| Author::new(&key.into(), &aliases))
        .collect()
}

/// An issue or patch none of whose changes can be verified, so it can't be
/// shown or listed.
#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "cob/")]
pub struct HiddenCob {
    pub id: String,
    pub missing: Vec<Author>,
}

/// Issues or patches of a repository with changes that can't be verified.
#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "cob/")]
pub struct CobHealth {
    pub hidden: Vec<HiddenCob>,
    /// Shown, but some of their changes are hidden, so they may be out of date.
    pub partial: Vec<String>,
    /// The repository only fetches from followed peers and delegates, and
    /// some authors of hidden objects aren't followed.
    pub to_follow: bool,
}

/// Every object of `kind` that the COB cache records with changes that can't
/// be verified, with who is missing and whether nothing of it is left.
pub fn cached(
    profile: &radicle::Profile,
    rid: RepoId,
    kind: CobKind,
    ignore: impl Fn(&PublicKey) -> bool,
) -> Result<Vec<(git::Oid, Vec<Author>, bool)>, Error> {
    // Only issues and patches are listed with what can't be verified.
    let (table, column) = match kind {
        CobKind::Issue => ("issues", "issue"),
        CobKind::Patch => ("patches", "patch"),
        CobKind::Board | CobKind::Release => return Ok(Vec::new()),
    };
    // Reads the column directly: going through heartwood's cache would parse
    // every issue or patch of the repository.
    let db =
        crate::outbound::sqlite::Sqlite::reader(profile.cobs().join(cob::cache::COBS_DB_FILE))?;
    let mut stmt = db.db.prepare(format!(
        "SELECT id, unreachable_authors, {column} IS NULL AS gone
         FROM {table}
         WHERE repo = ?1 AND unreachable_authors != '[]'"
    ))?;
    stmt.bind((1, &rid))?;

    let aliases = profile.aliases();
    let mut found = Vec::new();
    for row in stmt.into_iter() {
        let row = row?;
        let id = row.read::<&str, _>("id");
        let (Ok(id), Ok(authors)) = (
            id.parse::<git::Oid>(),
            serde_json::from_str::<BTreeSet<PublicKey>>(row.read::<&str, _>("unreachable_authors")),
        ) else {
            log::warn!("Can't read the cached {column} {id} of {rid}");
            continue;
        };
        let authors: Vec<_> = authors
            .into_iter()
            .filter(|key| !ignore(key))
            .map(|key| Author::new(&key.into(), &aliases))
            .collect();
        if !authors.is_empty() {
            found.push((id, authors, row.read::<i64, _>("gone") != 0));
        }
    }
    Ok(found)
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "cob/")]
pub struct CobHealthFetch {
    pub health: CobHealth,
    /// Whether any seed answered a fetch.
    pub reached: bool,
}

// Cache rebuilds outlive the page that started them, so a reloaded page asks
// here instead of waiting for progress events that went to the old one.
// Counted, as two rebuilds of the same objects can overlap.
static REBUILDING: LazyLock<Mutex<HashMap<(RepoId, CobKind), usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub struct Rebuilding(RepoId, CobKind);

impl Rebuilding {
    pub fn start(rid: RepoId, kind: CobKind) -> Self {
        if let Ok(mut running) = REBUILDING.lock() {
            *running.entry((rid, kind)).or_default() += 1;
        }
        Self(rid, kind)
    }
}

impl Drop for Rebuilding {
    fn drop(&mut self) {
        if let Ok(mut running) = REBUILDING.lock()
            && let std::collections::hash_map::Entry::Occupied(mut entry) =
                running.entry((self.0, self.1))
        {
            *entry.get_mut() -= 1;
            if *entry.get() == 0 {
                entry.remove();
            }
        }
    }
}

pub fn rebuilding(rid: RepoId, kind: CobKind) -> bool {
    REBUILDING
        .lock()
        .map(|running| running.contains_key(&(rid, kind)))
        .unwrap_or(false)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod test {
    use radicle::cob::cache::NoCache;
    use radicle::cob::issue::{Action, Issues, TYPENAME};
    use radicle::cob::store::access::WriteAs;
    use radicle::cob::{ObjectId, Title};
    use radicle::crypto::{Seed, Signer as _, SigningKey};
    use radicle::identity::RepoId;
    use radicle::storage::ReadStorage as _;
    use radicle::storage::git::Repository;
    use radicle::test::{cob, fixtures};

    use super::{CobKind, cached};

    const SEED: [u8; 32] = [0xff; 32];

    fn comment(body: &str) -> Action {
        Action::Comment {
            body: body.to_owned(),
            reply_to: None,
            embeds: vec![],
        }
    }

    /// A change written by an older client, which only signs its tree.
    fn legacy(
        repo: &Repository,
        signer: &SigningKey,
        parents: Vec<radicle::git::Oid>,
    ) -> radicle::git::Oid {
        cob::store_tree_only_entry(
            repo,
            signer,
            &TYPENAME,
            parents,
            &[comment("Legacy")],
            vec![],
        )
    }

    fn setup(tmp: &std::path::Path) -> (radicle::Profile, RepoId, SigningKey) {
        let profile = crate::test::profile(&tmp.join("home"), SEED);
        let signer = SigningKey::from_seed(Seed::new(SEED));
        let (rid, _, _, _) =
            fixtures::project(tmp.join("project"), &profile.storage, &signer).unwrap();
        (profile, rid, signer)
    }

    /// Rebuild the issue cache, as the node does after a fetch.
    fn refresh(profile: &radicle::Profile, rid: RepoId) {
        let repo = profile.storage.repository(rid).unwrap();
        let signer = profile.signer().unwrap();
        profile
            .issues_mut(&repo, &signer)
            .unwrap()
            .write_all(|_, _| std::ops::ControlFlow::Continue(()))
            .unwrap();
    }

    fn missing(
        profile: &radicle::Profile,
        rid: RepoId,
    ) -> Vec<(radicle::git::Oid, Vec<String>, bool)> {
        refresh(profile, rid);
        cached(profile, rid, CobKind::Issue, |key| key == profile.id())
            .unwrap()
            .into_iter()
            .map(|(id, authors, gone)| {
                (
                    id,
                    authors.into_iter().map(|a| a.did().to_string()).collect(),
                    gone,
                )
            })
            .collect()
    }

    #[test]
    fn finds_issues_with_changes_only_others_publish() {
        let tmp = tempfile::tempdir().unwrap();
        let (profile, rid, signer) = setup(tmp.path());
        let repo = profile.storage.repository(rid).unwrap();
        let bob = SigningKey::from_seed(Seed::new([0xee; 32]));
        let mallory = SigningKey::from_seed(Seed::new([0xdd; 32]));
        let bob_did = radicle::identity::Did::from(*bob.public_key()).to_string();

        let mut issues = Issues::open(&repo, WriteAs::new(&signer)).unwrap();
        // An issue nobody else touched, which the check leaves out.
        issues
            .create(Title::new("Clean").unwrap(), "", &[], &[], [], &mut NoCache)
            .unwrap();
        let partial = **issues
            .create(
                Title::new("Partial").unwrap(),
                "",
                &[],
                &[],
                [],
                &mut NoCache,
            )
            .unwrap()
            .id();

        // Bob's comment on our issue, which only Mallory publishes.
        let reply = legacy(&repo, &bob, vec![partial]);
        cob::publish(&repo, &mallory, &TYPENAME, &ObjectId::from(partial), reply);

        // An issue Bob opened, which only Mallory publishes.
        let root = legacy(&repo, &bob, vec![]);
        cob::publish(&repo, &mallory, &TYPENAME, &ObjectId::from(root), root);

        let mut found = missing(&profile, rid);
        found.sort();
        let mut expected = vec![
            (partial, vec![bob_did.clone()], false),
            (root, vec![bob_did], true),
        ];
        expected.sort();
        assert_eq!(found, expected);

        // Once Bob's own refs arrive, both verify.
        cob::publish(&repo, &bob, &TYPENAME, &ObjectId::from(partial), reply);
        cob::publish(&repo, &bob, &TYPENAME, &ObjectId::from(root), root);
        assert_eq!(missing(&profile, rid), vec![]);
    }

    #[test]
    fn leaves_out_our_own_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let (profile, rid, signer) = setup(tmp.path());
        let repo = profile.storage.repository(rid).unwrap();
        let mallory = SigningKey::from_seed(Seed::new([0xdd; 32]));

        // Fetching can't bring us our own refs, so we don't ask for them.
        let root = legacy(&repo, &signer, vec![]);
        cob::publish(&repo, &mallory, &TYPENAME, &ObjectId::from(root), root);

        assert_eq!(missing(&profile, rid), vec![]);
    }

    #[test]
    fn asks_to_follow_missing_authors_where_only_followed_are_fetched() {
        use radicle::node::policy::Scope;

        use crate::traits::repo::Repo as _;

        let tmp = tempfile::tempdir().unwrap();
        let (profile, rid, signer) = setup(tmp.path());
        let repo = profile.storage.repository(rid).unwrap();
        let bob = SigningKey::from_seed(Seed::new([0xee; 32]));
        let mallory = SigningKey::from_seed(Seed::new([0xdd; 32]));

        let mut issues = Issues::open(&repo, WriteAs::new(&signer)).unwrap();
        let issue = **issues
            .create(Title::new("Issue").unwrap(), "", &[], &[], [], &mut NoCache)
            .unwrap()
            .id();
        let reply = legacy(&repo, &bob, vec![issue]);
        cob::publish(&repo, &mallory, &TYPENAME, &ObjectId::from(issue), reply);

        let state = crate::AppState {
            profile: profile.clone(),
        };
        let missing = || {
            refresh(&profile, rid);
            let missing = state
                .cob_missing_authors(rid, CobKind::Issue, issue)
                .unwrap();
            (missing.authors.len(), missing.to_follow)
        };
        let seed = |scope| {
            profile.policies_mut().unwrap().seed(&rid, scope).unwrap();
        };

        seed(Scope::Followed);
        assert_eq!(missing(), (1, true));
        profile
            .policies_mut()
            .unwrap()
            .follow(bob.public_key(), None)
            .unwrap();
        // Followed, Bob is still missing until his refs are fetched.
        assert_eq!(missing(), (1, false));

        seed(Scope::All);
        assert_eq!(missing(), (1, false));
    }

    #[test]
    fn blocks_updates_while_our_tip_builds_on_unverifiable_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let (profile, rid, signer) = setup(tmp.path());
        let repo = profile.storage.repository(rid).unwrap();
        let bob = SigningKey::from_seed(Seed::new([0xee; 32]));
        let mallory = SigningKey::from_seed(Seed::new([0xdd; 32]));

        let mut issues = Issues::open(&repo, WriteAs::new(&signer)).unwrap();
        let issue = **issues
            .create(Title::new("Issue").unwrap(), "", &[], &[], [], &mut NoCache)
            .unwrap()
            .id();
        let reply = legacy(&repo, &bob, vec![issue]);
        cob::publish(&repo, &mallory, &TYPENAME, &ObjectId::from(issue), reply);
        let blocked = || {
            !super::blocking(&profile.storage, rid, CobKind::Issue, issue, profile.id())
                .unwrap()
                .is_empty()
        };
        // Bob's change is unreachable, but our tip doesn't build on it.
        assert!(!blocked());

        let ours = legacy(&repo, &signer, vec![reply]);
        cob::publish(&repo, &signer, &TYPENAME, &ObjectId::from(issue), ours);
        assert!(blocked());
        let comment = || {
            let mut issues = Issues::open(&repo, WriteAs::new(&signer)).unwrap();
            let mut cache = NoCache;
            let mut cob = issues.get_mut(&issue.into(), &mut cache).unwrap();
            cob.comment("Reply", issue, []).is_ok()
        };
        // Heartwood refuses the write the check predicts it refuses.
        assert!(!comment());

        cob::publish(&repo, &bob, &TYPENAME, &ObjectId::from(issue), reply);
        assert!(!blocked());
        assert!(comment());
    }

    #[test]
    fn restores_refs_the_signed_history_still_names() {
        use radicle::storage::SignRepository as _;

        let tmp = tempfile::tempdir().unwrap();
        let (profile, rid, signer) = setup(tmp.path());
        let repo = profile.storage.repository(rid).unwrap();
        let bob = SigningKey::from_seed(Seed::new([0xee; 32]));
        let mallory = SigningKey::from_seed(Seed::new([0xdd; 32]));

        let mut issues = Issues::open(&repo, WriteAs::new(&signer)).unwrap();
        let issue = **issues
            .create(Title::new("Issue").unwrap(), "", &[], &[], [], &mut NoCache)
            .unwrap()
            .id();
        let object = ObjectId::from(issue);
        let reply = legacy(&repo, &bob, vec![issue]);
        cob::publish(&repo, &bob, &TYPENAME, &object, reply);
        repo.sign_refs(&bob).unwrap();
        // Mallory publishes Bob's reply too, so it stays part of the issue.
        cob::publish(&repo, &mallory, &TYPENAME, &object, reply);
        // Bob's ref goes missing locally, while his signed refs still name it.
        radicle::cob::object::Storage::remove(&repo, bob.public_key(), &TYPENAME, &object).unwrap();

        assert_eq!(
            super::restore(&profile.storage, rid, CobKind::Issue, issue, &[]).unwrap(),
            super::Restored::default()
        );
        assert_eq!(
            super::restore(
                &profile.storage,
                rid,
                CobKind::Issue,
                issue,
                &[*bob.public_key()]
            )
            .unwrap(),
            super::Restored {
                present: vec![*bob.public_key()],
                restored: vec![*bob.public_key()],
            }
        );
        assert!(missing(&profile, rid).is_empty());
    }
}
