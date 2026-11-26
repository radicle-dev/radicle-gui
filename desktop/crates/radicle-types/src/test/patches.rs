//! Patches on the repository of [`Fixture`], for tests of what is written to
//! canonical branches.

use radicle::cob::Title;
use radicle::cob::patch::{MergeTarget, Patch, PatchId, RevisionId};
use radicle::git;
use radicle::patch::cache::Patches as _;

use crate::cobs::CobOptions;
use crate::test::branches::{Fixture, branch_name, signer};

pub(crate) fn quiet() -> CobOptions {
    serde_json::from_value(serde_json::json!({ "announce": false })).unwrap()
}

impl Fixture {
    /// Where the branch `name` of the key of `seed` points.
    pub(crate) fn branch(&self, seed: u8, name: &str) -> Option<git::raw::Oid> {
        self.repo()
            .backend
            .refname_to_id(&branch_name(seed, name))
            .ok()
    }

    /// Where `master` of the key of `seed` points.
    pub(crate) fn head(&self, seed: u8) -> Option<git::raw::Oid> {
        self.branch(seed, "master")
    }

    /// Where the canonical reference of `master` points.
    pub(crate) fn canonical(&self) -> Option<git::raw::Oid> {
        self.repo().backend.refname_to_id("refs/heads/master").ok()
    }

    /// A patch by the key of `author` for `master`, with one revision.
    pub(crate) fn patch(
        &self,
        author: u8,
        title: &str,
        base: git::raw::Oid,
        head: git::raw::Oid,
    ) -> (PatchId, RevisionId) {
        self.patch_for(author, title, MergeTarget::Delegates, base, head)
    }

    /// A patch by the key of `author` for `target`, with one revision.
    pub(crate) fn patch_for(
        &self,
        author: u8,
        title: &str,
        target: MergeTarget,
        base: git::raw::Oid,
        head: git::raw::Oid,
    ) -> (PatchId, RevisionId) {
        let repo = self.repo();
        let signer = signer(author);
        let mut patches = self.state.profile.patches_mut(&repo, &signer).unwrap();
        let patch = patches
            .create(Title::new(title).unwrap(), "", target, base, head, &[])
            .unwrap();
        let (revision, _) = patch.revisions().next_back().unwrap();

        (*patch.id(), revision)
    }

    /// A new revision of `patch` by the key of `author`.
    pub(crate) fn revise(
        &self,
        author: u8,
        patch: PatchId,
        base: git::raw::Oid,
        head: git::raw::Oid,
    ) -> RevisionId {
        let repo = self.repo();
        let signer = signer(author);
        let mut patches = self.state.profile.patches_mut(&repo, &signer).unwrap();

        patches
            .get_mut(&patch)
            .unwrap()
            .update("", base, head)
            .unwrap()
    }

    /// Records on `patch` that the key of `seed` merged `revision` at
    /// `commit`. The patch drops the merge unless that key's branch
    /// contains `commit`.
    pub(crate) fn merge_as(
        &self,
        seed: u8,
        patch: PatchId,
        revision: RevisionId,
        commit: git::raw::Oid,
    ) {
        let repo = self.repo();
        let signer = signer(seed);
        let mut patches = self.state.profile.patches_mut(&repo, &signer).unwrap();
        let _ = patches
            .get_mut(&patch)
            .unwrap()
            .merge(revision, commit.into())
            .unwrap();
    }

    pub(crate) fn get_patch(&self, id: PatchId) -> Patch {
        let repo = self.repo();
        self.state
            .profile
            .patches(&repo)
            .unwrap()
            .get(&id)
            .unwrap()
            .unwrap()
    }
}
