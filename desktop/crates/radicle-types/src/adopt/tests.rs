use radicle::cob::patch::{MergeTarget, State};
use radicle::git;
use radicle::identity::Did;

use super::{AdoptState, AdoptStatus};
use crate::error::Error;
use crate::test::branches::{BOB, DAN, EVE, Fixture, ME, key};
use crate::test::patches::quiet;
use crate::traits::patch::{Patches as _, PatchesMut as _};

fn state(fixture: &Fixture, delegate: u8) -> AdoptState {
    fixture
        .state
        .adopt_status(fixture.rid, "master".to_owned(), key(delegate), true)
        .unwrap()
}

fn status(fixture: &Fixture, delegate: u8) -> AdoptStatus {
    state(fixture, delegate).status
}

fn adopt(fixture: &Fixture, delegate: u8, expected: git::raw::Oid) -> Result<(), Error> {
    fixture.state.adopt_branch(
        fixture.rid,
        "master".to_owned(),
        key(delegate),
        expected.into(),
        None,
        quiet(),
    )
}

fn reset(
    fixture: &Fixture,
    delegate: u8,
    expected: git::raw::Oid,
    mine: git::raw::Oid,
) -> Result<(), Error> {
    fixture.state.adopt_branch(
        fixture.rid,
        "master".to_owned(),
        key(delegate),
        expected.into(),
        Some(mine.into()),
        quiet(),
    )
}

#[test]
fn adopting_a_head_that_gets_a_quorum_settles_the_branch() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let first = fixture.child(fixture.root, "first");
    let second = fixture.child(first, "second");
    fixture.set_head(BOB, second);
    fixture.set_head(EVE, fixture.root);

    let AdoptStatus::Adoptable {
        head,
        commits,
        more,
        settles,
        needed,
    } = status(&fixture, BOB)
    else {
        panic!("not adoptable");
    };
    assert_eq!(head, second);
    assert_eq!(
        commits
            .iter()
            .map(|commit| (commit.id, commit.summary.as_str()))
            .collect::<Vec<_>>(),
        vec![(second.into(), "second"), (first.into(), "first")]
    );
    assert_eq!(more, 0);
    assert_eq!(settles, Some(second.into()));
    assert_eq!(needed, 0);

    adopt(&fixture, BOB, second).unwrap();

    assert_eq!(fixture.head(ME), Some(second));
    assert_eq!(fixture.head(EVE), Some(fixture.root));
    assert_eq!(fixture.canonical(), Some(second));
    assert!(matches!(status(&fixture, BOB), AdoptStatus::Contained));
}

#[test]
fn adopting_below_the_threshold_leaves_the_canonical_reference() {
    let fixture = Fixture::new(&[BOB, EVE], 3);
    let ahead = fixture.child(fixture.root, "ahead");
    fixture.set_head(BOB, ahead);
    fixture.set_head(EVE, fixture.root);

    assert!(matches!(
        status(&fixture, BOB),
        AdoptStatus::Adoptable { head, settles: None, needed: 1, .. } if head == ahead
    ));

    adopt(&fixture, BOB, ahead).unwrap();

    assert_eq!(fixture.head(ME), Some(ahead));
    assert_eq!(fixture.canonical(), Some(fixture.root));
}

#[test]
fn adopting_one_side_gives_it_the_quorum() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let left = fixture.child(fixture.root, "left");
    let right = fixture.child(fixture.root, "right");
    fixture.set_head(BOB, left);
    fixture.set_head(EVE, right);

    assert!(matches!(
        status(&fixture, EVE),
        AdoptStatus::Adoptable { head, settles: Some(settles), needed: 0, .. }
            if head == right && settles == right
    ));

    adopt(&fixture, EVE, right).unwrap();

    assert_eq!(fixture.head(ME), Some(right));
    assert_eq!(fixture.canonical(), Some(right));
    assert!(matches!(
        status(&fixture, BOB),
        AdoptStatus::WouldReset { .. }
    ));
}

#[test]
fn a_side_cannot_be_adopted_while_each_has_a_quorum() {
    let fixture = Fixture::new(&[BOB, EVE], 1);
    let left = fixture.child(fixture.root, "left");
    let right = fixture.child(fixture.root, "right");
    fixture.set_head(BOB, left);
    fixture.set_head(EVE, right);

    assert!(matches!(status(&fixture, BOB), AdoptStatus::Unresolved));
    assert!(matches!(status(&fixture, EVE), AdoptStatus::Unresolved));

    let error = adopt(&fixture, BOB, left).unwrap_err();
    assert_eq!(error.code(), "MergeError.Stale");
    assert_eq!(fixture.head(ME), Some(fixture.root));
    assert_eq!(fixture.canonical(), Some(fixture.root));
}

#[test]
fn a_side_cannot_be_adopted_while_another_keeps_the_quorum() {
    let fay = 4;
    let fixture = Fixture::new(&[BOB, EVE, DAN, fay], 3);
    let left = fixture.child(fixture.root, "left");
    let right = fixture.child(fixture.root, "right");
    fixture.set_head(BOB, left);
    for seed in [EVE, DAN, fay] {
        fixture.set_head(seed, right);
    }

    assert!(matches!(status(&fixture, BOB), AdoptStatus::Unresolved));
    assert!(matches!(
        status(&fixture, EVE),
        AdoptStatus::Adoptable { settles: Some(settles), needed: 0, .. } if settles == right
    ));
}

#[test]
fn a_head_that_lacks_commits_of_the_branch_would_reset_it() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let mine = fixture.child(fixture.root, "mine");
    let theirs = fixture.child(fixture.root, "theirs");
    fixture.set_head(ME, mine);
    fixture.set_head(BOB, theirs);

    assert!(matches!(
        status(&fixture, BOB),
        AdoptStatus::WouldReset { .. }
    ));
    let error = adopt(&fixture, BOB, theirs).unwrap_err();
    assert_eq!(error.code(), "MergeError.Stale");
    assert_eq!(fixture.head(ME), Some(mine));
}

#[test]
fn a_head_that_would_reset_the_branch_lists_the_dropped_commits() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let first = fixture.child(fixture.root, "first");
    let second = fixture.child(first, "second");
    let theirs = fixture.child(fixture.root, "theirs");
    fixture.set_head(ME, second);
    fixture.set_head(BOB, theirs);

    let AdoptStatus::WouldReset {
        head,
        mine,
        dropped,
        more,
    } = status(&fixture, BOB)
    else {
        panic!("would not reset");
    };
    assert_eq!(head, theirs);
    assert_eq!(mine, second);
    assert_eq!(
        dropped
            .iter()
            .map(|commit| (commit.id, commit.summary.as_str()))
            .collect::<Vec<_>>(),
        vec![(second.into(), "second"), (first.into(), "first")]
    );
    assert_eq!(more, 0);
}

#[test]
fn a_reset_drops_the_commits_the_head_lacks() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let mine = fixture.child(fixture.root, "mine");
    let theirs = fixture.child(fixture.root, "theirs");
    fixture.set_head(ME, mine);
    fixture.set_head(BOB, theirs);
    fixture.set_head(EVE, theirs);

    reset(&fixture, BOB, theirs, mine).unwrap();

    assert_eq!(fixture.head(ME), Some(theirs));
    assert_eq!(fixture.canonical(), Some(theirs));
    assert!(matches!(status(&fixture, BOB), AdoptStatus::Contained));
}

#[test]
fn a_reset_from_another_head_of_the_branch_is_stale() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let mine = fixture.child(fixture.root, "mine");
    let later = fixture.child(mine, "later");
    let theirs = fixture.child(fixture.root, "theirs");
    fixture.set_head(ME, later);
    fixture.set_head(BOB, theirs);

    // The caller saw the branch at `mine`, so would not know `later` drops.
    let error = reset(&fixture, BOB, theirs, mine).unwrap_err();
    assert_eq!(error.code(), "MergeError.Stale");
    assert_eq!(fixture.head(ME), Some(later));
}

#[test]
fn a_head_in_the_branch_is_contained() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let ahead = fixture.child(fixture.root, "ahead");
    fixture.set_head(ME, ahead);
    fixture.set_head(BOB, fixture.root);
    fixture.set_head(EVE, ahead);

    assert!(matches!(status(&fixture, BOB), AdoptStatus::Contained));
    assert!(matches!(status(&fixture, EVE), AdoptStatus::Contained));
    let error = adopt(&fixture, BOB, fixture.root).unwrap_err();
    assert_eq!(error.code(), "MergeError.Stale");
    assert_eq!(fixture.head(ME), Some(ahead));
}

#[test]
fn a_key_that_the_rule_does_not_allow_cannot_adopt() {
    let fixture = Fixture::with_rules(
        &[BOB],
        1,
        Some(serde_json::json!({
            "refs/heads/release": { "allow": [Did::from(key(BOB)).to_string()], "threshold": 1 },
        })),
    );
    let ahead = fixture.child(fixture.root, "ahead");
    fixture.set_branch(BOB, "release", ahead);
    fixture.set_branch(BOB, "feature", ahead);

    for branch in ["release", "feature"] {
        let state = fixture
            .state
            .adopt_status(fixture.rid, branch.to_owned(), key(BOB), true)
            .unwrap();
        assert!(matches!(state.status, AdoptStatus::NotDelegate));
        let error = fixture
            .state
            .adopt_branch(
                fixture.rid,
                branch.to_owned(),
                key(BOB),
                ahead.into(),
                None,
                quiet(),
            )
            .unwrap_err();
        assert_eq!(error.code(), "MergeError.Stale");
        assert_eq!(fixture.branch(ME, branch), None);
    }
}

#[test]
fn only_the_branch_of_a_delegate_can_be_adopted() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let ahead = fixture.child(fixture.root, "ahead");
    fixture.set_head(BOB, fixture.root);
    fixture.set_head(DAN, ahead);

    assert!(matches!(status(&fixture, EVE), AdoptStatus::Unresolved));
    assert!(matches!(status(&fixture, DAN), AdoptStatus::Unresolved));
    let error = adopt(&fixture, DAN, ahead).unwrap_err();
    assert_eq!(error.code(), "MergeError.Stale");
    assert_eq!(fixture.head(ME), Some(fixture.root));
}

#[test]
fn adopt_fails_as_stale_for_another_head_than_the_caller_saw() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let seen = fixture.child(fixture.root, "seen");
    let moved = fixture.child(seen, "moved");
    fixture.set_head(BOB, moved);

    let error = adopt(&fixture, BOB, seen).unwrap_err();
    assert_eq!(error.code(), "MergeError.Stale");
    assert_eq!(fixture.head(ME), Some(fixture.root));
    assert_eq!(fixture.canonical(), Some(fixture.root));
}

#[test]
fn adopt_marks_the_patches_that_the_move_brings_in() {
    let fixture = Fixture::with_rules(
        &[BOB, EVE],
        2,
        Some(serde_json::json!({
            "refs/heads/dev": { "allow": "delegates", "threshold": 1 },
        })),
    );
    fixture.set_head(EVE, fixture.root);
    let lower = fixture.child(fixture.root, "lower");
    let upper = fixture.child(lower, "upper");
    let aside = fixture.child(fixture.root, "aside");
    let (below, below_revision) = fixture.patch(EVE, "Lower", fixture.root, lower);
    let (above, above_revision) = fixture.patch(EVE, "Upper", lower, upper);
    let (other, _) = fixture.patch(EVE, "Aside", fixture.root, aside);
    let dev = MergeTarget::Branch("refs/heads/dev".parse().unwrap());
    let (elsewhere, _) = fixture.patch_for(EVE, "Elsewhere", dev, fixture.root, upper);
    fixture.set_head(BOB, upper);
    fixture.set_branch(ME, "dev", upper);
    fixture.merge_as(BOB, above, above_revision, upper);

    let before = state(&fixture, BOB);
    let found = before.patch.unwrap();
    assert_eq!(found.id, above);
    assert_eq!(found.title, "Upper");
    let without = fixture
        .state
        .adopt_status(fixture.rid, "master".to_owned(), key(BOB), false)
        .unwrap();
    assert!(without.patch.is_none());
    assert!(matches!(without.status, AdoptStatus::Adoptable { .. }));

    adopt(&fixture, BOB, upper).unwrap();

    assert_eq!(fixture.head(ME), Some(upper));
    assert_eq!(fixture.canonical(), Some(upper));
    let merges = |patch| {
        fixture
            .get_patch(patch)
            .merges()
            .map(|(actor, merge)| (*actor, merge.revision, git::raw::Oid::from(merge.commit)))
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(
        merges(above),
        [ME, BOB]
            .map(|seed| (key(seed), above_revision, upper))
            .into()
    );
    assert!(matches!(
        fixture.get_patch(above).state(),
        State::Merged { .. }
    ));
    assert_eq!(merges(below), [(key(ME), below_revision, lower)].into());
    assert!(merges(other).is_empty());
    assert!(merges(elsewhere).is_empty());
}

#[test]
fn only_the_first_commits_are_listed() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let mut head = fixture.root;
    for number in 0..super::LISTED + 2 {
        head = fixture.child(head, &format!("commit-{number}"));
    }
    fixture.set_head(BOB, head);

    let AdoptStatus::Adoptable { commits, more, .. } = status(&fixture, BOB) else {
        panic!("not adoptable");
    };
    assert_eq!(commits.len(), super::LISTED);
    assert_eq!(commits[0].id, head);
    assert_eq!(more, 2);
}
