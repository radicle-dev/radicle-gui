use std::collections::BTreeSet;

use radicle::crypto::PublicKey;
use radicle::git;

use super::{Agreement, BranchState, Side};
use crate::test::branches::{BOB, DAN, EVE, Fixture, ME, key, keys, seeds};
use radicle::storage::ReadRepository as _;

use crate::traits::Profile as _;
use crate::traits::repo::Repo as _;

fn state(fixture: &Fixture) -> BranchState {
    let repo = fixture.repo();
    super::state(
        &repo,
        &repo.identity_doc().unwrap(),
        &git::fmt::qualified!("refs/heads/master"),
        &fixture.state.profile().aliases(),
    )
    .unwrap()
    .unwrap()
}

fn side(sides: &[Side], tip: git::raw::Oid) -> &Side {
    sides
        .iter()
        .find(|side| git::raw::Oid::from(side.tip) == tip)
        .unwrap()
}

fn order(side: &Side) -> Vec<PublicKey> {
    side.delegates.iter().map(|author| **author.did()).collect()
}

#[test]
fn agreed_where_all_delegates_are() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    fixture.set_head(BOB, fixture.root);
    fixture.set_head(EVE, fixture.root);

    let state = state(&fixture);
    assert!(matches!(state.agreement, Agreement::Agreed { tip } if tip == fixture.root));
    assert_eq!(state.canonical, Some(fixture.root.into()));
    assert_eq!(state.threshold, 2);
    assert!(state.strayed.is_empty());
    assert!(state.unknown.is_empty());
}

#[test]
fn agreed_names_the_delegates_without_a_branch() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    fixture.set_head(BOB, fixture.root);

    let state = state(&fixture);
    assert!(matches!(state.agreement, Agreement::Agreed { tip } if tip == fixture.root));
    assert_eq!(keys(&state.unknown), seeds(&[EVE]));
}

#[test]
fn a_head_that_is_no_commit_is_unknown() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    fixture.set_head(BOB, fixture.root);
    let repo = fixture.repo();
    let raw = &repo.backend;
    let tag = raw
        .tag_annotation_create(
            "v1",
            &raw.find_object(fixture.root, None).unwrap(),
            &raw.signature().unwrap(),
            "v1",
        )
        .unwrap();
    fixture.set_head(EVE, tag);

    let state = state(&fixture);
    assert!(matches!(state.agreement, Agreement::Agreed { tip } if tip == fixture.root));
    assert_eq!(keys(&state.unknown), seeds(&[EVE]));
}

#[test]
fn only_canonical_branches_have_a_state() {
    let fixture = Fixture::new(&[BOB], 1);
    let branch = |name: &str| {
        fixture
            .state
            .branch_state(fixture.rid, name.to_owned())
            .unwrap()
    };
    fixture
        .repo()
        .backend
        .reference("refs/heads/feature", fixture.root, true, "test")
        .unwrap();

    assert!(branch("master").is_some());
    assert!(branch("feature").is_none());
    assert!(branch("no..branch").is_none());
}

#[test]
fn pending_names_the_delegates_ahead() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let first = fixture.child(fixture.root, "first");
    let second = fixture.child(first, "second");
    fixture.set_head(BOB, second);
    fixture.set_head(EVE, fixture.root);

    let state = state(&fixture);
    let Agreement::Pending {
        quorum,
        tip,
        ahead,
        votes_needed,
    } = state.agreement
    else {
        panic!("not pending: {:?}", state.agreement);
    };
    assert_eq!(quorum, Some(fixture.root.into()));
    assert_eq!(tip, second);
    assert_eq!(votes_needed, 1);
    assert_eq!(
        ahead
            .iter()
            .map(|ahead| (**ahead.delegate.did(), ahead.commits))
            .collect::<Vec<_>>(),
        vec![(key(BOB), 2)]
    );
    assert!(state.strayed.is_empty());
}

#[test]
fn pending_until_the_canonical_reference_moves() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let first = fixture.child(fixture.root, "first");
    fixture.set_head(ME, first);
    fixture.set_head(BOB, first);
    fixture.set_head(EVE, fixture.root);

    let Agreement::Pending {
        quorum,
        tip,
        ahead,
        votes_needed,
    } = state(&fixture).agreement
    else {
        panic!("not pending");
    };
    assert_eq!(quorum, Some(first.into()));
    assert_eq!(tip, first);
    assert_eq!(votes_needed, 0);
    assert!(ahead.is_empty());

    fixture.set_canonical(first);
    let state = state(&fixture);
    assert!(matches!(state.agreement, Agreement::Agreed { tip } if tip == first));
    assert!(state.strayed.is_empty());
}

#[test]
fn a_delegate_off_the_tip_has_strayed() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let first = fixture.child(fixture.root, "first");
    let stray = fixture.child(fixture.root, "stray");
    fixture.set_head(ME, first);
    fixture.set_head(BOB, first);
    fixture.set_head(EVE, stray);

    let pending = state(&fixture);
    assert!(matches!(
        pending.agreement,
        Agreement::Pending { quorum: Some(quorum), tip, votes_needed: 0, .. }
            if quorum == first && tip == first
    ));
    assert_eq!(keys(&pending.strayed), seeds(&[EVE]));

    fixture.set_canonical(first);
    let agreed = state(&fixture);
    assert!(matches!(agreed.agreement, Agreement::Agreed { tip } if tip == first));
    assert_eq!(keys(&agreed.strayed), seeds(&[EVE]));
}

#[test]
fn the_tip_is_the_quorum_where_the_heads_past_it_diverge() {
    let fixture = Fixture::new(&[BOB, EVE, DAN], 2);
    let left = fixture.child(fixture.root, "left");
    let right = fixture.child(fixture.root, "right");
    fixture.set_head(BOB, fixture.root);
    fixture.set_head(EVE, left);
    fixture.set_head(DAN, right);

    let state = state(&fixture);
    assert!(matches!(state.agreement, Agreement::Agreed { tip } if tip == fixture.root));
    assert_eq!(keys(&state.strayed), seeds(&[EVE, DAN]));
}

#[test]
fn forked_lists_each_side_since_the_base() {
    let fixture = Fixture::new(&[BOB, EVE, DAN], 3);
    let left = fixture.child(fixture.root, "left");
    let further = fixture.child(left, "further");
    let right = fixture.child(fixture.root, "right");
    fixture.set_head(ME, left);
    fixture.set_head(EVE, further);
    fixture.set_head(BOB, right);
    fixture.set_head(DAN, right);

    let state = state(&fixture);
    let Agreement::Forked { base, sides } = &state.agreement else {
        panic!("not forked: {:?}", state.agreement);
    };
    assert_eq!(*base, Some(fixture.root.into()));
    assert_eq!(sides.len(), 2);
    let ours = side(sides, further);
    assert_eq!(order(ours), vec![key(EVE), key(ME)]);
    assert_eq!(ours.ahead, Some(2));
    assert_eq!(ours.summary, "further");
    let theirs = side(sides, right);
    assert_eq!(
        order(theirs).into_iter().collect::<BTreeSet<_>>(),
        seeds(&[BOB, DAN])
    );
    assert_eq!(theirs.ahead, Some(1));
    assert!(state.strayed.is_empty());
    assert_eq!(state.canonical, Some(fixture.root.into()));
}

#[test]
fn forked_where_each_side_has_a_quorum() {
    let fixture = Fixture::new(&[BOB], 1);
    let left = fixture.child(fixture.root, "left");
    let right = fixture.child(fixture.root, "right");
    fixture.set_head(ME, left);
    fixture.set_head(BOB, right);

    let Agreement::Forked { base, sides } = state(&fixture).agreement else {
        panic!("not forked");
    };
    assert_eq!(base, Some(fixture.root.into()));
    assert_eq!(order(side(&sides, left)), vec![key(ME)]);
    assert_eq!(order(side(&sides, right)), vec![key(BOB)]);
}

#[test]
fn forked_without_a_commit_in_common() {
    for threshold in [1, 2] {
        let fixture = Fixture::new(&[BOB], threshold);
        let unrelated = fixture.commit(&[], &[("other", Some("other"))], "unrelated");
        fixture.set_head(BOB, unrelated);

        let Agreement::Forked { base, sides } = state(&fixture).agreement else {
            panic!("not forked at threshold {threshold}");
        };
        assert_eq!(base, None);
        assert_eq!(sides.len(), 2);
        assert_eq!(order(side(&sides, unrelated)), vec![key(BOB)]);
        assert_eq!(side(&sides, unrelated).ahead, None);
        assert_eq!(side(&sides, fixture.root).ahead, None);
    }
}

#[test]
fn a_merge_of_the_sides_of_a_fork_is_pending_without_a_quorum() {
    for threshold in [2, 3] {
        let fixture = Fixture::new(&[BOB, EVE], threshold);
        let left = fixture.child(fixture.root, "left");
        let right = fixture.child(fixture.root, "right");
        let merge = fixture.commit(&[left, right], &[("right", Some("right"))], "merge");
        fixture.set_head(ME, left);
        fixture.set_head(BOB, right);
        fixture.set_head(EVE, merge);

        let state = state(&fixture);
        let Agreement::Pending {
            quorum,
            tip,
            ahead,
            votes_needed,
        } = state.agreement
        else {
            panic!(
                "not pending at threshold {threshold}: {:?}",
                state.agreement
            );
        };
        assert_eq!(quorum, None);
        assert_eq!(tip, merge);
        assert_eq!(votes_needed, threshold - 1);
        assert_eq!(
            ahead
                .iter()
                .map(|ahead| (**ahead.delegate.did(), ahead.commits))
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([(key(ME), 1), (key(BOB), 1), (key(EVE), 3)])
        );
        assert!(state.strayed.is_empty());
    }
}

#[test]
fn no_quorum_with_too_few_branches() {
    let fixture = Fixture::new(&[BOB, EVE], 2);

    let state = state(&fixture);
    assert!(matches!(state.agreement, Agreement::NoQuorum { known: 1 }));
    assert_eq!(keys(&state.unknown), seeds(&[BOB, EVE]));
    assert_eq!(state.canonical, Some(fixture.root.into()));
}

#[test]
fn no_quorum_without_any_branch() {
    let fixture = Fixture::new(&[BOB, EVE], 2);
    let name = git::fmt::qualified!("refs/heads/master").with_namespace((&key(ME)).into());
    fixture
        .repo()
        .backend
        .find_reference(name.as_str())
        .unwrap()
        .delete()
        .unwrap();

    let state = state(&fixture);
    assert!(matches!(state.agreement, Agreement::NoQuorum { known: 0 }));
    assert_eq!(keys(&state.unknown), seeds(&[ME, BOB, EVE]));
}
