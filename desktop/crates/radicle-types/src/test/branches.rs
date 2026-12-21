//! A repository whose default branch several delegates may move, for tests
//! of canonical branches.

use std::collections::BTreeSet;

use radicle::cob::Title;
use radicle::crypto::{PublicKey, Seed, Signer as _, SigningKey};
use radicle::git;
use radicle::identity::doc::PayloadId;
use radicle::identity::{Did, Identity, RepoId};
use radicle::storage::git::Repository;
use radicle::storage::{ReadStorage as _, SignRepository as _, WriteRepository as _, WriteStorage};
use radicle::test::fixtures;

use crate::cobs::Author;
use crate::{AppState, test};

/// The seed of the local key.
pub(crate) const ME: u8 = 0xff;
pub(crate) const BOB: u8 = 1;
pub(crate) const EVE: u8 = 2;
pub(crate) const DAN: u8 = 3;

pub(crate) fn signer(seed: u8) -> SigningKey {
    SigningKey::from_seed(Seed::new([seed; 32]))
}

pub(crate) fn key(seed: u8) -> PublicKey {
    *signer(seed).public_key()
}

/// The keys of `authors`.
pub(crate) fn keys(authors: &[Author]) -> BTreeSet<PublicKey> {
    authors.iter().map(|author| **author.did()).collect()
}

/// The keys of the given seeds.
pub(crate) fn seeds(seeds: &[u8]) -> BTreeSet<PublicKey> {
    seeds.iter().copied().map(key).collect()
}

/// The name of the branch `name` of the key of `seed`.
pub(crate) fn branch_name(seed: u8, name: &str) -> String {
    format!("refs/namespaces/{}/refs/heads/{name}", key(seed))
}

pub(crate) struct Fixture {
    _tmp: tempfile::TempDir,
    pub(crate) state: AppState,
    pub(crate) rid: RepoId,
    /// The commit `master` starts at, for the local key and in the
    /// canonical reference. No other delegate has a branch.
    pub(crate) root: git::raw::Oid,
}

impl Fixture {
    /// A repository of the local key and `others`, whose identity has
    /// `threshold`, which the rule of `master` takes over.
    pub(crate) fn new(others: &[u8], threshold: usize) -> Self {
        Self::with_rules(others, threshold, None)
    }

    /// As `new`, with canonical reference rules for other branches.
    pub(crate) fn with_rules(
        others: &[u8],
        threshold: usize,
        rules: Option<serde_json::Value>,
    ) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let profile = test::profile(&tmp.path().join("home"), [ME; 32]);
        let me = signer(ME);
        let (rid, _, _, root) =
            fixtures::project(tmp.path().join("working"), &profile.storage, &me).unwrap();

        {
            let repo = profile.storage.repository_mut(rid).unwrap();
            let mut identity = Identity::load_mut(&repo, &me).unwrap();
            let mut doc = identity.doc().clone().edit();
            for other in others {
                doc.delegate(Did::from(key(*other)));
            }
            doc.threshold = threshold;
            if let Some(rules) = rules {
                doc.payload.insert(
                    PayloadId::canonical_refs().clone(),
                    serde_json::json!({ "rules": rules }).into(),
                );
            }
            let doc = doc.verified().unwrap();
            if doc != *identity.doc() {
                identity
                    .update(Title::new("Add delegates").unwrap(), "", &doc)
                    .unwrap();
                repo.sign_refs(&me).unwrap();
                repo.set_identity_head().unwrap();
            }
        }

        Self {
            _tmp: tmp,
            state: AppState { profile },
            rid,
            root,
        }
    }

    pub(crate) fn repo(&self) -> Repository {
        self.state.profile.storage.repository(self.rid).unwrap()
    }

    /// A commit on `parents` that changes the tree of the first: a path
    /// with content is written, one without is removed. Without parents
    /// the tree starts empty.
    pub(crate) fn commit(
        &self,
        parents: &[git::raw::Oid],
        changes: &[(&str, Option<&str>)],
        message: &str,
    ) -> git::raw::Oid {
        let repo = self.repo();
        let raw = &repo.backend;
        let parents = parents
            .iter()
            .map(|parent| raw.find_commit(*parent).unwrap())
            .collect::<Vec<_>>();
        let baseline = match parents.first() {
            Some(parent) => parent.tree().unwrap(),
            None => raw
                .find_tree(raw.treebuilder(None).unwrap().write().unwrap())
                .unwrap(),
        };
        let mut update = git2::build::TreeUpdateBuilder::new();
        for (path, content) in changes {
            match content {
                Some(content) => update.upsert(
                    path,
                    raw.blob(content.as_bytes()).unwrap(),
                    git2::FileMode::Blob,
                ),
                None => update.remove(path),
            }
            .unwrap();
        }
        let tree = raw
            .find_tree(update.create_updated(raw, &baseline).unwrap())
            .unwrap();
        let author = git2::Signature::new(
            "anonymous",
            "anonymous@radicle.example.com",
            &git2::Time::new(fixtures::RADICLE_EPOCH, 0),
        )
        .unwrap();

        raw.commit(
            None,
            &author,
            &author,
            message,
            &tree,
            &parents.iter().collect::<Vec<_>>(),
        )
        .unwrap()
    }

    /// A commit on `parent` that adds a file named after `message`.
    pub(crate) fn child(&self, parent: git::raw::Oid, message: &str) -> git::raw::Oid {
        self.commit(&[parent], &[(message, Some(message))], message)
    }

    /// Points the branch `name` of the key of `seed` at `oid`.
    pub(crate) fn set_branch(&self, seed: u8, name: &str, oid: git::raw::Oid) {
        self.repo()
            .backend
            .reference(&branch_name(seed, name), oid, true, "test")
            .unwrap();
    }

    /// Points `master` of the key of `seed` at `oid`.
    pub(crate) fn set_head(&self, seed: u8, oid: git::raw::Oid) {
        self.set_branch(seed, "master", oid);
    }

    /// Points the canonical reference of `master` at `oid`.
    pub(crate) fn set_canonical(&self, oid: git::raw::Oid) {
        self.repo()
            .backend
            .reference("refs/heads/master", oid, true, "test")
            .unwrap();
    }
}
