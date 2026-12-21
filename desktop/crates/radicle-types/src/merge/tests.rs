use std::collections::BTreeSet;

use radicle::cob::patch::{MergeTarget, PatchId, RevisionId, State};
use radicle::crypto::PublicKey;
use radicle::git;
use radicle::identity::Did;

use super::{MergeState, MergeStatus, NotAgreed, Unsupported};
use crate::error::Error;
use crate::test::branches::{BOB, EVE, Fixture, ME, branch_name, key, seeds, signer};
use crate::test::patches::quiet;
use crate::traits::patch::{Patches as _, PatchesMut as _};

fn state(fixture: &Fixture, patch: PatchId) -> MergeState {
    fixture
        .state
        .patch_merge_status(fixture.rid, *patch, None, false)
        .unwrap()
}

fn status(fixture: &Fixture, patch: PatchId) -> MergeStatus {
    state(fixture, patch).status
}

fn merge(
    fixture: &Fixture,
    patch: PatchId,
    revision: RevisionId,
    onto: git::raw::Oid,
) -> Result<(), Error> {
    fixture
        .state
        .merge_patch(fixture.rid, *patch, revision, onto.into(), quiet())
}

/// The keys that merged `patch`.
fn merged_by(fixture: &Fixture, patch: PatchId) -> BTreeSet<PublicKey> {
    fixture
        .get_patch(patch)
        .merges()
        .map(|(actor, _)| *actor)
        .collect()
}

fn fast_forward(onto: git::raw::Oid) -> MergeStatus {
    MergeStatus::FastForward { onto: onto.into() }
}

#[test]
fn merge_moves_the_branch_and_the_canonical_reference() {
    let fixture = Fixture::new(&[BOB], 1);
    fixture.set_head(BOB, fixture.root);
    let head = fixture.child(fixture.root, "change");
    let (patch, revision) = fixture.patch(ME, "Change", fixture.root, head);
    let patch_branch = git::refs::patch(&patch).with_namespace((&key(ME)).into());
    let repo = fixture.repo();
    repo.backend
        .reference(patch_branch.as_str(), head, true, "test")
        .unwrap();

    let before = state(&fixture, patch);
    assert_eq!(before.status, fast_forward(fixture.root));
    assert_eq!(before.revision, revision);
    assert_eq!(before.target, "master");

    merge(&fixture, patch, revision, fixture.root).unwrap();

    assert_eq!(fixture.head(ME), Some(head));
    assert_eq!(fixture.head(BOB), Some(fixture.root));
    assert_eq!(fixture.canonical(), Some(head));
    assert!(matches!(
        fixture.get_patch(patch).state(),
        State::Merged { revision: merged, commit } if *merged == revision && *commit == head
    ));
    assert_eq!(merged_by(&fixture, patch), seeds(&[ME]));
    assert!(repo.backend.refname_to_id(patch_branch.as_str()).is_err());
    assert_eq!(status(&fixture, patch), MergeStatus::Merged { revision });
}

#[test]
fn merge_waits_for_the_threshold() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let first = fixture.child(fixture.root, "first");
    let second = fixture.child(first, "second");
    fixture.set_head(BOB, second);
    fixture.set_head(EVE, fixture.root);
    let head = fixture.child(second, "change");
    let (patch, revision) = fixture.patch(BOB, "Change", second, head);

    assert_eq!(status(&fixture, patch), fast_forward(second));

    merge(&fixture, patch, revision, second).unwrap();

    assert_eq!(fixture.head(ME), Some(head));
    assert!(matches!(
        fixture.get_patch(patch).state(),
        State::Open { .. }
    ));
    assert_eq!(merged_by(&fixture, patch), seeds(&[ME]));
    assert_eq!(
        status(&fixture, patch),
        MergeStatus::MergedByMe { revision }
    );
    assert_eq!(fixture.canonical(), Some(second));

    fixture.set_head(BOB, head);
    fixture.merge_as(BOB, patch, revision, head);
    assert_eq!(status(&fixture, patch), MergeStatus::Merged { revision });
}

#[test]
fn merge_gives_a_key_without_a_branch_one() {
    let fixture = Fixture::new(&[BOB], 1);
    let first = fixture.child(fixture.root, "first");
    fixture.set_head(BOB, first);
    fixture.set_canonical(first);
    let name = git::fmt::qualified!("refs/heads/master").with_namespace((&key(ME)).into());
    let repo = fixture.repo();
    repo.backend
        .find_reference(name.as_str())
        .unwrap()
        .delete()
        .unwrap();
    let head = fixture.child(first, "change");
    let (patch, revision) = fixture.patch(ME, "Change", first, head);

    assert_eq!(status(&fixture, patch), fast_forward(first));

    merge(&fixture, patch, revision, first).unwrap();

    assert_eq!(fixture.head(ME), Some(head));
    assert_eq!(merged_by(&fixture, patch), seeds(&[ME]));
}

#[test]
fn merge_of_a_revision_in_the_branch_moves_nothing() {
    let fixture = Fixture::new(&[BOB], 1);
    fixture.set_head(BOB, fixture.root);
    let older = fixture.child(fixture.root, "older");
    let newer = fixture.child(older, "newer");
    let (patch, first) = fixture.patch(ME, "Change", fixture.root, older);
    let second = fixture.revise(ME, patch, fixture.root, newer);
    fixture.set_head(ME, newer);

    for revision in [first, second] {
        let state = fixture
            .state
            .patch_merge_status(fixture.rid, *patch, Some(revision), false)
            .unwrap();
        assert_eq!(state.revision, revision);
        assert_eq!(
            state.status,
            MergeStatus::AlreadyInBranch { onto: newer.into() }
        );
    }

    merge(&fixture, patch, first, newer).unwrap();

    assert_eq!(fixture.head(ME), Some(newer));
    assert!(matches!(
        fixture.get_patch(patch).state(),
        State::Merged { revision, commit } if *revision == first && *commit == older
    ));
    assert_eq!(fixture.canonical(), Some(newer));
}

#[test]
fn merge_fails_as_stale_once_the_tip_moved() {
    let fixture = Fixture::new(&[BOB], 1);
    fixture.set_head(BOB, fixture.root);
    let head = fixture.child(fixture.root, "change");
    let (patch, revision) = fixture.patch(ME, "Change", fixture.root, head);
    assert_eq!(status(&fixture, patch), fast_forward(fixture.root));

    let moved = fixture.child(fixture.root, "moved");
    fixture.set_head(BOB, moved);

    let error = merge(&fixture, patch, revision, fixture.root).unwrap_err();
    assert_eq!(error.code(), "MergeError.Stale");
    assert_eq!(fixture.head(ME), Some(fixture.root));
    assert_eq!(fixture.canonical(), Some(fixture.root));
    assert!(merged_by(&fixture, patch).is_empty());
}

#[test]
fn merge_fails_as_stale_for_another_tip_than_the_caller_saw() {
    let fixture = Fixture::new(&[BOB], 1);
    let tip = fixture.child(fixture.root, "tip");
    fixture.set_head(BOB, tip);
    let head = fixture.child(tip, "change");
    let (patch, revision) = fixture.patch(ME, "Change", tip, head);
    assert_eq!(status(&fixture, patch), fast_forward(tip));

    let error = merge(&fixture, patch, revision, fixture.root).unwrap_err();
    assert_eq!(error.code(), "MergeError.Stale");
    assert_eq!(fixture.head(ME), Some(fixture.root));
    assert!(merged_by(&fixture, patch).is_empty());
}

#[test]
fn merge_marks_the_patches_that_the_move_brings_in() {
    let fixture = Fixture::new(&[BOB], 1);
    fixture.set_head(BOB, fixture.root);
    let lower = fixture.child(fixture.root, "lower");
    let upper = fixture.child(lower, "upper");
    let aside = fixture.child(fixture.root, "aside");
    let (below, below_revision) = fixture.patch(BOB, "Lower", fixture.root, lower);
    let (stacked, revision) = fixture.patch(ME, "Upper", lower, upper);
    let (other, _) = fixture.patch(BOB, "Aside", fixture.root, aside);

    assert_eq!(status(&fixture, stacked), fast_forward(fixture.root));

    merge(&fixture, stacked, revision, fixture.root).unwrap();

    assert_eq!(fixture.head(ME), Some(upper));
    assert!(matches!(
        fixture.get_patch(below).state(),
        State::Merged { revision, commit } if *revision == below_revision && *commit == lower
    ));
    assert_eq!(merged_by(&fixture, below), seeds(&[ME]));
    assert!(matches!(
        fixture.get_patch(stacked).state(),
        State::Merged { .. }
    ));
    assert!(matches!(
        fixture.get_patch(other).state(),
        State::Open { .. }
    ));
    assert!(merged_by(&fixture, other).is_empty());
}

#[test]
fn merge_marks_the_latest_revision_with_a_head_that_the_move_brings_in() {
    let fixture = Fixture::new(&[BOB], 1);
    fixture.set_head(BOB, fixture.root);
    let lower = fixture.child(fixture.root, "lower");
    let upper = fixture.child(lower, "upper");
    let (below, _) = fixture.patch(BOB, "Lower", fixture.root, lower);
    let again = fixture.revise(BOB, below, fixture.root, lower);
    let (stacked, revision) = fixture.patch(ME, "Upper", lower, upper);

    merge(&fixture, stacked, revision, fixture.root).unwrap();

    assert!(matches!(
        fixture.get_patch(below).state(),
        State::Merged { revision, .. } if *revision == again
    ));
}

#[test]
fn status_is_for_the_newest_revision_whoever_wrote_it() {
    let fixture = Fixture::new(&[BOB], 1);
    fixture.set_head(BOB, fixture.root);
    let head = fixture.child(fixture.root, "change");
    let fixed = fixture.child(head, "fixed");
    let (patch, _) = fixture.patch(ME, "Change", fixture.root, head);
    let by_bob = fixture.revise(BOB, patch, fixture.root, fixed);

    assert_eq!(state(&fixture, patch).revision, by_bob);
}

#[test]
fn a_forked_target_cannot_be_merged_into() {
    let fixture = Fixture::new(&[BOB, EVE], 1);
    let left = fixture.child(fixture.root, "left");
    let right = fixture.child(fixture.root, "right");
    fixture.set_head(BOB, left);
    fixture.set_head(EVE, right);
    let head = fixture.child(left, "change");
    let (patch, revision) = fixture.patch(ME, "Change", left, head);

    assert_eq!(
        status(&fixture, patch),
        MergeStatus::TargetNotAgreed {
            reason: NotAgreed::Forked
        }
    );
    let error = merge(&fixture, patch, revision, left).unwrap_err();
    assert_eq!(error.code(), "MergeError.Stale");
    assert_eq!(fixture.head(ME), Some(fixture.root));
    assert!(merged_by(&fixture, patch).is_empty());
}

#[test]
fn a_target_without_a_quorum_cannot_be_merged_into() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let head = fixture.child(fixture.root, "change");
    let (patch, _) = fixture.patch(ME, "Change", fixture.root, head);

    assert_eq!(
        status(&fixture, patch),
        MergeStatus::TargetNotAgreed {
            reason: NotAgreed::NoQuorum {
                known: 1,
                threshold: 2
            }
        }
    );
}

#[test]
fn a_strayed_key_cannot_merge() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let tip = fixture.child(fixture.root, "tip");
    let stray = fixture.child(fixture.root, "stray");
    fixture.set_head(BOB, tip);
    fixture.set_head(EVE, tip);
    fixture.set_head(ME, stray);
    let head = fixture.child(tip, "change");
    let (patch, revision) = fixture.patch(BOB, "Change", tip, head);

    assert_eq!(
        status(&fixture, patch),
        MergeStatus::TargetNotAgreed {
            reason: NotAgreed::Strayed
        }
    );
    let error = merge(&fixture, patch, revision, tip).unwrap_err();
    assert_eq!(error.code(), "MergeError.Stale");
    assert_eq!(fixture.head(ME), Some(stray));
}

#[test]
fn a_key_that_the_rule_does_not_allow_cannot_merge() {
    let fixture = Fixture::with_rules(
        &[BOB],
        1,
        Some(serde_json::json!({
            "refs/heads/release": { "allow": [Did::from(key(BOB)).to_string()], "threshold": 1 },
        })),
    );
    fixture.set_branch(BOB, "release", fixture.root);
    let head = fixture.child(fixture.root, "change");
    let target = MergeTarget::Branch("refs/heads/release".parse().unwrap());
    let (patch, revision) = fixture.patch_for(ME, "Change", target, fixture.root, head);

    let state = state(&fixture, patch);
    assert_eq!(state.target, "release");
    assert_eq!(state.status, MergeStatus::NotAllowed);
    let error = merge(&fixture, patch, revision, fixture.root).unwrap_err();
    assert_eq!(error.code(), "MergeError.Stale");
    assert_eq!(fixture.branch(ME, "release"), None);
    assert!(merged_by(&fixture, patch).is_empty());
}

#[test]
fn an_archived_patch_is_unsupported() {
    let fixture = Fixture::new(&[BOB], 1);
    fixture.set_head(BOB, fixture.root);
    let head = fixture.child(fixture.root, "change");
    let (patch, _) = fixture.patch(ME, "Change", fixture.root, head);
    {
        let repo = fixture.repo();
        let me = signer(ME);
        let mut patches = fixture.state.profile.patches_mut(&repo, &me).unwrap();
        patches.get_mut(&patch).unwrap().archive().unwrap();
    }

    assert_eq!(
        status(&fixture, patch),
        MergeStatus::Unsupported {
            reason: Unsupported::Archived
        }
    );
}

#[test]
fn a_revision_without_its_commits_is_unsupported() {
    let fixture = Fixture::new(&[BOB], 1);
    fixture.set_head(BOB, fixture.root);
    let head = fixture.child(fixture.root, "change");
    let (patch, _) = fixture.patch(BOB, "Change", fixture.root, head);
    let id = head.to_string();
    let object = fixture
        .repo()
        .backend
        .path()
        .join("objects")
        .join(&id[..2])
        .join(&id[2..]);
    std::fs::remove_file(object).unwrap();

    assert_eq!(
        status(&fixture, patch),
        MergeStatus::Unsupported {
            reason: Unsupported::MissingCommits
        }
    );
}

#[test]
fn unknown_patches_and_revisions_have_error_codes() {
    let fixture = Fixture::new(&[BOB], 1);
    let head = fixture.child(fixture.root, "change");
    let (patch, revision) = fixture.patch(ME, "Change", fixture.root, head);
    let (_, other) = fixture.patch(ME, "Other", fixture.root, head);
    let unknown = PatchId::from(git::Oid::from(head));

    let error = fixture
        .state
        .patch_merge_status(fixture.rid, *unknown, None, false)
        .unwrap_err();
    assert_eq!(error.code(), "MergeError.PatchNotFound");
    let error = fixture
        .state
        .patch_merge_status(fixture.rid, *patch, Some(other), false)
        .unwrap_err();
    assert_eq!(error.code(), "MergeError.RevisionNotFound");
    let error = merge(&fixture, unknown, revision, fixture.root).unwrap_err();
    assert_eq!(error.code(), "MergeError.PatchNotFound");
    let error = merge(&fixture, patch, other, fixture.root).unwrap_err();
    assert_eq!(error.code(), "MergeError.RevisionNotFound");
    assert_eq!(fixture.head(ME), Some(fixture.root));
}

#[test]
fn a_revision_in_the_target_that_the_branch_cannot_move_to_is_unsupported() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let head = fixture.child(fixture.root, "change");
    let mine = fixture.child(fixture.root, "mine");
    let tip = fixture.commit(&[mine, head], &[("change", Some("change"))], "merge");
    fixture.set_head(ME, mine);
    fixture.set_head(BOB, tip);
    fixture.set_head(EVE, tip);
    let (patch, _) = fixture.patch(BOB, "Change", fixture.root, head);

    assert_eq!(
        status(&fixture, patch),
        MergeStatus::Unsupported {
            reason: Unsupported::AlreadyInTarget
        }
    );
}

#[test]
fn a_merged_patch_in_the_canonical_branch_is_merged_for_a_key_that_lacks_the_commit() {
    let fixture = Fixture::new(&[BOB], 1);
    let head = fixture.child(fixture.root, "change");
    let (patch, revision) = fixture.patch(ME, "Change", fixture.root, head);
    fixture.set_head(BOB, head);
    fixture.merge_as(BOB, patch, revision, head);
    fixture.set_canonical(head);
    assert!(matches!(
        fixture.get_patch(patch).state(),
        State::Merged { .. }
    ));

    let state = state(&fixture, patch);
    assert_eq!(state.status, MergeStatus::Merged { revision });
    assert!(!state.cosign);
    assert_eq!(fixture.head(ME), Some(fixture.root));
    assert_eq!(merged_by(&fixture, patch), seeds(&[BOB]));
}

#[test]
fn a_merge_below_the_threshold_of_the_rule_leaves_the_patch_to_merge() {
    let fixture = Fixture::with_rules(
        &[BOB],
        1,
        Some(serde_json::json!({
            "refs/heads/dev": { "allow": "delegates", "threshold": 2 },
        })),
    );
    let repo = fixture.repo();
    repo.backend
        .reference("refs/heads/dev", fixture.root, true, "test")
        .unwrap();
    let head = fixture.child(fixture.root, "change");
    let target = MergeTarget::Branch("refs/heads/dev".parse().unwrap());
    let (patch, revision) = fixture.patch_for(ME, "Change", target, fixture.root, head);
    fixture.set_branch(ME, "dev", fixture.root);
    fixture.set_branch(BOB, "dev", head);
    fixture.merge_as(BOB, patch, revision, head);
    // Merges count towards the target branch's rule, which needs two, so the
    // patch isn't merged yet and ours is a plain merge, not a cosign.
    assert!(!matches!(
        fixture.get_patch(patch).state(),
        State::Merged { .. }
    ));

    let before = state(&fixture, patch);
    assert_eq!(before.target, "dev");
    assert_eq!(before.status, fast_forward(head));
    assert!(!before.cosign);

    merge(&fixture, patch, revision, head).unwrap();

    assert_eq!(fixture.branch(ME, "dev"), Some(head));
    assert_eq!(fixture.head(ME), Some(fixture.root));
    assert_eq!(merged_by(&fixture, patch), seeds(&[ME, BOB]));
    assert_eq!(
        repo.backend.refname_to_id("refs/heads/dev").ok(),
        Some(head)
    );
    assert!(matches!(
        fixture.get_patch(patch).state(),
        State::Merged { .. }
    ));
}

#[test]
fn a_patch_merged_at_another_revision_is_merged() {
    let fixture = Fixture::new(&[BOB], 1);
    let older = fixture.child(fixture.root, "older");
    let newer = fixture.child(older, "newer");
    let (patch, first) = fixture.patch(ME, "Change", fixture.root, older);
    fixture.set_head(BOB, older);
    fixture.merge_as(BOB, patch, first, older);
    fixture.revise(ME, patch, fixture.root, newer);

    let state = state(&fixture, patch);
    assert_eq!(state.status, MergeStatus::Merged { revision: first });
    assert!(!state.cosign);
}

#[test]
fn the_state_lists_the_merges_of_the_allowed_delegates() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    for peer in [ME, BOB, EVE] {
        fixture.set_head(peer, fixture.root);
    }
    let head = fixture.child(fixture.root, "change");
    let (patch, revision) = fixture.patch(ME, "Change", fixture.root, head);
    fixture.set_head(BOB, head);
    fixture.merge_as(BOB, patch, revision, head);

    let merges = state(&fixture, patch).merges.unwrap();
    assert_eq!(merges.threshold, 2);
    let merged = merges
        .delegates
        .iter()
        .map(|d| (*d.author.did(), d.revision))
        .collect::<BTreeSet<_>>();
    assert_eq!(
        merged,
        [
            (Did::from(key(ME)), None),
            (Did::from(key(BOB)), Some(revision)),
            (Did::from(key(EVE)), None),
        ]
        .into()
    );
}

#[test]
fn a_merge_of_another_revision_replaces_the_earlier_one() {
    let fixture = Fixture::new(&[BOB], 2);
    let older = fixture.child(fixture.root, "older");
    let newer = fixture.child(older, "newer");
    for peer in [ME, BOB] {
        fixture.set_head(peer, fixture.root);
    }
    let (patch, first) = fixture.patch(BOB, "Change", fixture.root, older);
    let second = fixture.revise(BOB, patch, fixture.root, newer);
    fixture.set_head(BOB, newer);
    fixture.merge_as(BOB, patch, second, newer);
    merge(&fixture, patch, first, newer).unwrap();
    assert_eq!(fixture.head(ME), Some(older));
    assert!(matches!(
        fixture.get_patch(patch).state(),
        State::Open { .. }
    ));

    let MergeStatus::FastForward { onto } = status(&fixture, patch) else {
        panic!("the newer revision can be merged instead");
    };
    merge(&fixture, patch, second, onto.into()).unwrap();

    assert_eq!(fixture.head(ME), Some(newer));
    assert_eq!(
        fixture.get_patch(patch).state(),
        &State::Merged {
            revision: second,
            commit: newer.into(),
        }
    );
}

#[test]
fn adopting_a_merge_resets_the_branch_to_the_other_delegate() {
    let fixture = Fixture::new(&[BOB], 2);
    let older = fixture.child(fixture.root, "older");
    let newer = fixture.child(older, "newer");
    for peer in [ME, BOB] {
        fixture.set_head(peer, fixture.root);
    }
    let (patch, first) = fixture.patch(BOB, "Change", fixture.root, older);
    let second = fixture.revise(BOB, patch, fixture.root, newer);
    fixture.set_head(BOB, older);
    fixture.merge_as(BOB, patch, first, older);
    merge(&fixture, patch, second, older).unwrap();
    assert_eq!(fixture.head(ME), Some(newer));
    let merges = state(&fixture, patch).merges.unwrap();
    let resettable = merges
        .delegates
        .iter()
        .map(|d| (*d.author.did(), d.resettable))
        .collect::<BTreeSet<_>>();
    assert_eq!(
        resettable,
        [(Did::from(key(ME)), false), (Did::from(key(BOB)), true)].into()
    );

    fixture
        .state
        .adopt_merge(
            fixture.rid,
            *patch,
            first,
            Some(key(BOB)),
            older.into(),
            newer.into(),
            quiet(),
        )
        .unwrap();

    assert_eq!(fixture.head(ME), Some(older));
    assert_eq!(
        fixture.get_patch(patch).state(),
        &State::Merged {
            revision: first,
            commit: older.into(),
        }
    );
    assert_eq!(fixture.canonical(), Some(older));
}

#[test]
fn adopting_a_merge_keeps_commits_besides_the_merged_revision() {
    let fixture = Fixture::new(&[BOB], 2);
    let older = fixture.child(fixture.root, "older");
    let newer = fixture.child(older, "newer");
    for peer in [ME, BOB] {
        fixture.set_head(peer, fixture.root);
    }
    let (patch, first) = fixture.patch(BOB, "Change", fixture.root, older);
    let second = fixture.revise(BOB, patch, fixture.root, newer);
    fixture.set_head(BOB, older);
    fixture.merge_as(BOB, patch, first, older);
    merge(&fixture, patch, second, older).unwrap();
    let other = fixture.child(newer, "other");
    fixture.set_head(ME, other);

    let result = fixture.state.adopt_merge(
        fixture.rid,
        *patch,
        first,
        Some(key(BOB)),
        older.into(),
        other.into(),
        quiet(),
    );

    assert!(matches!(
        result,
        Err(Error::Merge(super::Error::NotOwnRevision))
    ));
    assert_eq!(fixture.head(ME), Some(other));
}

#[test]
fn adopting_a_merge_moves_a_forked_branch_sideways() {
    let fixture = Fixture::new(&[BOB], 2);
    let older = fixture.child(fixture.root, "older");
    let rebased = fixture.child(fixture.root, "rebased");
    for peer in [ME, BOB] {
        fixture.set_head(peer, fixture.root);
    }
    let (patch, first) = fixture.patch(BOB, "Change", fixture.root, older);
    let second = fixture.revise(BOB, patch, fixture.root, rebased);
    fixture.set_head(BOB, older);
    fixture.merge_as(BOB, patch, first, older);
    fixture.set_head(ME, rebased);
    fixture.merge_as(ME, patch, second, rebased);

    fixture
        .state
        .adopt_merge(
            fixture.rid,
            *patch,
            first,
            Some(key(BOB)),
            older.into(),
            rebased.into(),
            quiet(),
        )
        .unwrap();

    assert_eq!(fixture.head(ME), Some(older));
    assert!(matches!(
        fixture.get_patch(patch).state(),
        State::Merged { .. }
    ));
}

#[test]
fn adopting_a_merge_keeps_commits_that_are_not_in_the_patch() {
    let fixture = Fixture::new(&[BOB], 2);
    let older = fixture.child(fixture.root, "older");
    let pushed = fixture.child(fixture.root, "pushed");
    let newer = fixture.child(pushed, "newer");
    for peer in [ME, BOB] {
        fixture.set_head(peer, fixture.root);
    }
    let (patch, first) = fixture.patch(BOB, "Change", fixture.root, older);
    let second = fixture.revise(BOB, patch, pushed, newer);
    fixture.set_head(BOB, older);
    fixture.merge_as(BOB, patch, first, older);
    fixture.set_head(ME, newer);
    fixture.merge_as(ME, patch, second, newer);
    let merges = state(&fixture, patch).merges.unwrap();
    assert!(merges.delegates.iter().all(|d| !d.resettable));

    let result = fixture.state.adopt_merge(
        fixture.rid,
        *patch,
        first,
        Some(key(BOB)),
        older.into(),
        newer.into(),
        quiet(),
    );

    assert!(matches!(
        result,
        Err(Error::Merge(super::Error::NotOwnRevision))
    ));
    assert_eq!(fixture.head(ME), Some(newer));
}

#[test]
fn adopting_a_merge_of_an_archived_patch_moves_no_branch() {
    let fixture = Fixture::new(&[BOB], 2);
    let older = fixture.child(fixture.root, "older");
    let newer = fixture.child(older, "newer");
    for peer in [ME, BOB] {
        fixture.set_head(peer, fixture.root);
    }
    let (patch, first) = fixture.patch(ME, "Change", fixture.root, older);
    let second = fixture.revise(ME, patch, fixture.root, newer);
    fixture.set_head(BOB, older);
    fixture.merge_as(BOB, patch, first, older);
    merge(&fixture, patch, second, older).unwrap();
    {
        let repo = fixture.repo();
        let me = signer(ME);
        let mut patches = fixture.state.profile.patches_mut(&repo, &me).unwrap();
        patches.get_mut(&patch).unwrap().archive().unwrap();
    }

    let result = fixture.state.adopt_merge(
        fixture.rid,
        *patch,
        first,
        Some(key(BOB)),
        older.into(),
        newer.into(),
        quiet(),
    );

    assert!(matches!(result, Err(Error::Merge(super::Error::Stale))));
    assert_eq!(fixture.head(ME), Some(newer));
}

#[test]
fn an_undone_move_puts_the_branch_back() {
    let fixture = Fixture::new(&[], 1);
    let next = fixture.child(fixture.root, "next");
    fixture.set_head(ME, fixture.root);
    let repo = fixture.repo();
    let name = branch_name(ME, "master");

    let moved = super::Moved::new(&repo, &name, next, Some(fixture.root), "test").unwrap();
    assert_eq!(fixture.head(ME), Some(next));
    moved.undo(&repo, &signer(ME));

    assert_eq!(fixture.head(ME), Some(fixture.root));
}

#[test]
fn an_undone_move_removes_a_branch_that_was_not_there() {
    let fixture = Fixture::new(&[], 1);
    let repo = fixture.repo();
    let name = branch_name(ME, "new");

    let moved = super::Moved::new(&repo, &name, fixture.root, None, "test").unwrap();
    assert_eq!(fixture.branch(ME, "new"), Some(fixture.root));
    moved.undo(&repo, &signer(ME));

    assert_eq!(fixture.branch(ME, "new"), None);
}

#[test]
fn an_undo_keeps_a_branch_that_moved_again() {
    let fixture = Fixture::new(&[], 1);
    let next = fixture.child(fixture.root, "next");
    let other = fixture.child(fixture.root, "other");
    let repo = fixture.repo();
    for (name, old) in [("master", Some(fixture.root)), ("new", None)] {
        if let Some(old) = old {
            fixture.set_branch(ME, name, old);
        }
        let full = branch_name(ME, name);
        let moved = super::Moved::new(&repo, &full, next, old, "test").unwrap();
        fixture.set_branch(ME, name, other);
        moved.undo(&repo, &signer(ME));

        assert_eq!(fixture.branch(ME, name), Some(other));
    }
}

#[test]
fn a_move_from_another_head_is_stale() {
    let fixture = Fixture::new(&[], 1);
    let next = fixture.child(fixture.root, "next");
    let other = fixture.child(fixture.root, "other");
    fixture.set_head(ME, other);
    let repo = fixture.repo();
    let name = branch_name(ME, "master");

    for old in [Some(fixture.root), None] {
        let result = super::Moved::new(&repo, &name, next, old, "test");
        assert!(matches!(result, Err(Error::Merge(super::Error::Stale))));
        assert_eq!(fixture.head(ME), Some(other));
    }
}

#[test]
fn a_write_to_the_patch_moves_its_reference() {
    let fixture = Fixture::new(&[BOB], 1);
    let head = fixture.child(fixture.root, "change");
    fixture.set_head(ME, head);
    let (patch, revision) = fixture.patch(BOB, "Change", fixture.root, head);
    let repo = fixture.repo();

    let written = super::PatchRef::read(&repo, &key(ME), &patch).unwrap();
    assert!(written.unwritten(&repo));
    fixture.merge_as(ME, patch, revision, head);

    assert!(!written.unwritten(&repo));
}

/// Two delegates that merged different revisions: BOB `first` at `older`,
/// the local key `second` at `newer`, which builds on `older`.
fn split_merges(fixture: &Fixture) -> (PatchId, RevisionId, git::raw::Oid, git::raw::Oid) {
    let older = fixture.child(fixture.root, "older");
    let newer = fixture.child(older, "newer");
    for peer in [ME, BOB] {
        fixture.set_head(peer, fixture.root);
    }
    let (patch, first) = fixture.patch(BOB, "Change", fixture.root, older);
    let second = fixture.revise(BOB, patch, fixture.root, newer);
    fixture.set_head(BOB, older);
    fixture.merge_as(BOB, patch, first, older);
    merge(fixture, patch, second, older).unwrap();

    (patch, first, older, newer)
}

#[test]
fn adopting_a_merge_that_the_delegate_did_not_make_is_stale() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    fixture.set_head(EVE, fixture.root);
    let (patch, first, older, newer) = split_merges(&fixture);
    fixture.set_head(EVE, older);

    let result = fixture.state.adopt_merge(
        fixture.rid,
        *patch,
        first,
        Some(key(EVE)),
        older.into(),
        newer.into(),
        quiet(),
    );

    assert!(matches!(result, Err(Error::Merge(super::Error::Stale))));
    assert_eq!(fixture.head(ME), Some(newer));
}

#[test]
fn adopting_a_merge_from_another_head_than_the_caller_saw_is_stale() {
    let fixture = Fixture::new(&[BOB], 2);
    let (patch, first, older, newer) = split_merges(&fixture);
    let later = fixture.child(older, "later");
    fixture.set_head(BOB, later);

    let result = fixture.state.adopt_merge(
        fixture.rid,
        *patch,
        first,
        Some(key(BOB)),
        older.into(),
        newer.into(),
        quiet(),
    );

    assert!(matches!(result, Err(Error::Merge(super::Error::Stale))));
    assert_eq!(fixture.head(ME), Some(newer));
}

#[test]
fn adopting_a_merge_without_one_of_ones_own_drops_nothing() {
    let fixture = Fixture::new(&[BOB], 2);
    let older = fixture.child(fixture.root, "older");
    for peer in [ME, BOB] {
        fixture.set_head(peer, fixture.root);
    }
    let (patch, first) = fixture.patch(BOB, "Change", fixture.root, older);
    fixture.set_head(BOB, older);
    fixture.merge_as(BOB, patch, first, older);

    let result = fixture.state.adopt_merge(
        fixture.rid,
        *patch,
        first,
        Some(key(BOB)),
        older.into(),
        fixture.root.into(),
        quiet(),
    );

    assert!(matches!(
        result,
        Err(Error::Merge(super::Error::NotOwnRevision))
    ));
    assert_eq!(fixture.head(ME), Some(fixture.root));
}

#[test]
fn a_rebased_revision_can_be_merged_in_place_of_ones_own_merge() {
    let fixture = Fixture::new(&[BOB], 2);
    let older = fixture.child(fixture.root, "older");
    let rebased = fixture.child(fixture.root, "rebased");
    for peer in [ME, BOB] {
        fixture.set_head(peer, fixture.root);
    }
    let (patch, first) = fixture.patch(BOB, "Change", fixture.root, older);
    merge(&fixture, patch, first, fixture.root).unwrap();
    let second = fixture.revise(BOB, patch, fixture.root, rebased);
    assert!(state(&fixture, patch).resettable);

    fixture
        .state
        .adopt_merge(
            fixture.rid,
            *patch,
            second,
            None,
            rebased.into(),
            older.into(),
            quiet(),
        )
        .unwrap();

    assert_eq!(fixture.head(ME), Some(rebased));
    let mine = fixture
        .get_patch(patch)
        .merges()
        .find(|(actor, _)| **actor == key(ME))
        .map(|(_, merge)| merge.revision);
    assert_eq!(mine, Some(second));
}

#[test]
fn merging_in_place_of_ones_own_merge_needs_the_head_of_the_revision() {
    let fixture = Fixture::new(&[BOB], 2);
    let older = fixture.child(fixture.root, "older");
    let rebased = fixture.child(fixture.root, "rebased");
    let above = fixture.child(rebased, "above");
    for peer in [ME, BOB] {
        fixture.set_head(peer, fixture.root);
    }
    let (patch, first) = fixture.patch(BOB, "Change", fixture.root, older);
    merge(&fixture, patch, first, fixture.root).unwrap();
    let second = fixture.revise(BOB, patch, fixture.root, rebased);

    let result = fixture.state.adopt_merge(
        fixture.rid,
        *patch,
        second,
        None,
        above.into(),
        older.into(),
        quiet(),
    );

    assert!(matches!(result, Err(Error::Merge(super::Error::Stale))));
    assert_eq!(fixture.head(ME), Some(older));
}

#[test]
fn the_revision_one_merged_is_not_resettable() {
    let fixture = Fixture::new(&[BOB], 2);
    let older = fixture.child(fixture.root, "older");
    for peer in [ME, BOB] {
        fixture.set_head(peer, fixture.root);
    }
    let (patch, first) = fixture.patch(BOB, "Change", fixture.root, older);
    merge(&fixture, patch, first, fixture.root).unwrap();

    assert!(!state(&fixture, patch).resettable);
}
