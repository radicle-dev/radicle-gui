use std::path::Path;

use radicle::cob::patch::{PatchId, RevisionId};
use radicle::git;

use super::Outcome;
use crate::error::Error;
use crate::merge::{MergeStatus, Unsupported};
use crate::test::branches::{BOB, Fixture, ME, key};
use crate::test::patches::quiet;
use crate::traits::patch::{Patches as _, PatchesMut as _};

const LINES: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\n";

fn rebase(fixture: &Fixture, onto: git::raw::Oid, head: git::raw::Oid) -> Outcome {
    super::rebase(&fixture.repo().backend, onto, head).unwrap()
}

fn overlaps(paths: &[&str]) -> Outcome {
    Outcome::Overlaps {
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
    }
}

fn has(fixture: &Fixture, commit: git::raw::Oid, path: &str) -> bool {
    let repo = fixture.repo();
    let tree = repo.backend.find_commit(commit).unwrap().tree().unwrap();
    tree.get_path(Path::new(path)).is_ok()
}

fn objects(fixture: &Fixture) -> usize {
    let repo = fixture.repo();
    let mut count = 0;
    repo.backend
        .odb()
        .unwrap()
        .foreach(|_| {
            count += 1;
            true
        })
        .unwrap();
    count
}

fn status(fixture: &Fixture, patch: PatchId) -> MergeStatus {
    fixture
        .state
        .patch_merge_status(fixture.rid, *patch, None, true)
        .unwrap()
        .status
}

fn rebase_patch(
    fixture: &Fixture,
    patch: PatchId,
    revision: RevisionId,
    onto: git::raw::Oid,
) -> Result<RevisionId, Error> {
    fixture
        .state
        .rebase_patch(fixture.rid, *patch, revision, onto.into(), quiet())
}

#[test]
fn commits_on_other_paths_are_picked_in_order() {
    let fixture = Fixture::new(&[], 1);
    let onto = fixture.child(fixture.root, "target");
    let first = fixture.child(fixture.root, "first");
    let second = fixture.child(first, "second");

    let Outcome::Clean { head, commits } = rebase(&fixture, onto, second) else {
        panic!("not clean");
    };
    assert_eq!(commits, 2);
    let repo = fixture.repo();
    let upper = repo.backend.find_commit(head).unwrap();
    let lower = upper.parent(0).unwrap();
    assert_eq!(lower.parent_id(0).unwrap(), onto);
    assert_eq!(upper.message().unwrap(), "second");
    assert_eq!(lower.message().unwrap(), "first");
    let original = repo.backend.find_commit(second).unwrap();
    assert_eq!(upper.author().name(), original.author().name());
    assert_eq!(upper.author().when(), original.author().when());
    assert!(has(&fixture, lower.id(), "first"));
    assert!(!has(&fixture, lower.id(), "second"));
    for path in ["README", "target", "first", "second"] {
        assert!(has(&fixture, head, path), "{path} is missing");
    }
}

#[test]
fn a_path_both_changed_overlaps() {
    let fixture = Fixture::new(&[], 1);
    let onto = fixture.commit(&[fixture.root], &[("README", Some("theirs"))], "theirs");
    let head = fixture.commit(
        &[fixture.root],
        &[("README", Some("ours")), ("other", Some("other"))],
        "ours",
    );

    assert_eq!(rebase(&fixture, onto, head), overlaps(&["README"]));
}

#[test]
fn a_path_inside_a_path_of_the_other_overlaps() {
    let fixture = Fixture::new(&[], 1);
    let file = fixture.commit(&[fixture.root], &[("docs", Some("file"))], "file");
    let inside = fixture.commit(&[fixture.root], &[("docs/guide", Some("guide"))], "inside");

    assert_eq!(rebase(&fixture, file, inside), overlaps(&["docs/guide"]));
    assert_eq!(rebase(&fixture, inside, file), overlaps(&["docs"]));
}

#[test]
fn a_file_added_where_the_other_removed_one_overlaps() {
    let fixture = Fixture::new(&[], 1);
    let base = fixture.commit(
        &[fixture.root],
        &[("src/a", Some("a")), ("src/b", Some("b"))],
        "base",
    );
    let removes = fixture.commit(&[base], &[("src/a", None)], "remove");
    let adds = fixture.commit(&[base], &[("src/new", Some("new"))], "add");
    let edits = fixture.commit(&[base], &[("src/b", Some("edited"))], "edit");

    assert_eq!(rebase(&fixture, removes, adds), overlaps(&["src/new"]));
    assert_eq!(rebase(&fixture, adds, removes), overlaps(&["src/a"]));
    assert!(matches!(
        rebase(&fixture, edits, adds),
        Outcome::Clean { commits: 1, .. }
    ));
    assert!(matches!(
        rebase(&fixture, edits, removes),
        Outcome::Clean { commits: 1, .. }
    ));
}

#[test]
fn files_added_and_removed_at_the_root_do_not_overlap() {
    let fixture = Fixture::new(&[], 1);
    let removes = fixture.commit(&[fixture.root], &[("README", None)], "remove");
    let adds = fixture.child(fixture.root, "add");

    assert!(matches!(
        rebase(&fixture, removes, adds),
        Outcome::Clean { commits: 1, .. }
    ));
    assert!(matches!(
        rebase(&fixture, adds, removes),
        Outcome::Clean { commits: 1, .. }
    ));
}

#[test]
fn a_pick_that_merges_content_overlaps() {
    let fixture = Fixture::new(&[], 1);
    let base = fixture.commit(&[fixture.root], &[("lines", Some(LINES))], "base");
    let onto = fixture.commit(
        &[base],
        &[("lines", Some(&LINES.replace("one", "ONE")))],
        "theirs",
    );
    let changed = fixture.commit(
        &[base],
        &[("lines", Some(&LINES.replace("nine", "NINE")))],
        "change",
    );
    let undone = fixture.commit(
        &[changed],
        &[("lines", Some(LINES)), ("other", Some("other"))],
        "undo",
    );

    assert_eq!(rebase(&fixture, onto, undone), overlaps(&["lines"]));
}

#[test]
fn a_pick_that_conflicts_overlaps() {
    let fixture = Fixture::new(&[], 1);
    let onto = fixture.commit(&[fixture.root], &[("README", Some("theirs"))], "theirs");
    let changed = fixture.commit(&[fixture.root], &[("README", Some("ours"))], "change");
    let undone = fixture.commit(
        &[changed],
        &[("README", Some("Hello World!\n")), ("other", Some("other"))],
        "undo",
    );

    assert_eq!(rebase(&fixture, onto, undone), overlaps(&["README"]));
}

#[test]
fn merge_commits_are_not_rebased() {
    let fixture = Fixture::new(&[], 1);
    let onto = fixture.child(fixture.root, "target");
    let left = fixture.child(fixture.root, "left");
    let right = fixture.child(fixture.root, "right");
    let merge = fixture.commit(&[left, right], &[("right", Some("right"))], "merge");
    let head = fixture.child(merge, "after");

    assert_eq!(rebase(&fixture, onto, head), Outcome::MergeCommits);
}

#[test]
fn commits_that_change_nothing_are_left_out() {
    let fixture = Fixture::new(&[], 1);
    let onto = fixture.child(fixture.root, "target");
    let first = fixture.child(fixture.root, "first");
    let empty = fixture.commit(&[first], &[], "empty");
    let last = fixture.child(empty, "last");

    let Outcome::Clean { head, commits } = rebase(&fixture, onto, last) else {
        panic!("not clean");
    };
    assert_eq!(commits, 2);
    let repo = fixture.repo();
    let upper = repo.backend.find_commit(head).unwrap();
    assert_eq!(upper.message().unwrap(), "last");
    assert_eq!(upper.parent(0).unwrap().message().unwrap(), "first");

    let only_empty = fixture.commit(&[fixture.root], &[], "nothing");
    assert_eq!(rebase(&fixture, onto, only_empty), Outcome::Empty);
}

#[test]
fn histories_without_a_commit_in_common_are_unrelated() {
    let fixture = Fixture::new(&[], 1);
    let unrelated = fixture.commit(&[], &[("other", Some("other"))], "unrelated");

    assert_eq!(
        rebase(&fixture, fixture.root, unrelated),
        Outcome::Unrelated
    );
}

#[test]
fn a_dry_run_writes_no_objects() {
    let fixture = Fixture::new(&[], 1);
    let onto = fixture.child(fixture.root, "target");
    let head = fixture.child(fixture.root, "change");
    let before = objects(&fixture);

    let Outcome::Clean { head: dry, commits } =
        super::dry_run(&fixture.repo(), onto, head).unwrap()
    else {
        panic!("not clean");
    };
    assert_eq!(commits, 1);
    assert_eq!(objects(&fixture), before);
    assert!(fixture.repo().backend.find_commit(dry).is_err());

    let Outcome::Clean { head: written, .. } = rebase(&fixture, onto, head) else {
        panic!("not clean");
    };
    assert!(objects(&fixture) > before);
    assert!(fixture.repo().backend.find_commit(written).is_ok());
}

#[test]
fn rebase_adds_a_revision_that_can_be_merged() {
    let fixture = Fixture::new(&[BOB], 1);
    let tip = fixture.child(fixture.root, "tip");
    fixture.set_head(ME, tip);
    fixture.set_head(BOB, tip);
    fixture.set_canonical(tip);
    let first = fixture.child(fixture.root, "first");
    let second = fixture.child(first, "second");
    let (patch, revision) = fixture.patch(BOB, "Change", fixture.root, second);

    assert_eq!(
        fixture
            .state
            .patch_merge_status(fixture.rid, *patch, None, false)
            .unwrap()
            .status,
        MergeStatus::NeedsRebase { onto: tip.into() }
    );
    assert_eq!(
        status(&fixture, patch),
        MergeStatus::RebaseClean {
            onto: tip.into(),
            commits: 2
        }
    );

    let rebased = rebase_patch(&fixture, patch, revision, tip).unwrap();

    assert_ne!(rebased, revision);
    let stored = fixture.get_patch(patch);
    let (newest, found) = stored.revisions().next_back().unwrap();
    assert_eq!(newest, rebased);
    assert_eq!(*found.author().id(), key(ME).into());
    assert_eq!(*found.base(), tip);
    let head = git::raw::Oid::from(found.head());
    let repo = fixture.repo();
    let commit = repo.backend.find_commit(head).unwrap();
    assert_eq!(commit.parent(0).unwrap().parent_id(0).unwrap(), tip);
    let branch = git::refs::patch(&patch).with_namespace((&key(ME)).into());
    assert_eq!(repo.backend.refname_to_id(branch.as_str()).ok(), Some(head));
    assert_eq!(fixture.head(ME), Some(tip));
    assert_eq!(fixture.canonical(), Some(tip));
    assert_eq!(
        status(&fixture, patch),
        MergeStatus::FastForward { onto: tip.into() }
    );

    fixture
        .state
        .merge_patch(fixture.rid, *patch, rebased, tip.into(), quiet())
        .unwrap();
    assert_eq!(fixture.head(ME), Some(head));
    assert_eq!(fixture.canonical(), Some(head));
}

#[test]
fn rebase_fails_as_stale_for_a_revision_that_overlaps() {
    let fixture = Fixture::new(&[BOB], 1);
    let tip = fixture.commit(&[fixture.root], &[("README", Some("theirs"))], "tip");
    fixture.set_head(ME, tip);
    fixture.set_head(BOB, tip);
    fixture.set_canonical(tip);
    let head = fixture.commit(&[fixture.root], &[("README", Some("ours"))], "change");
    let (patch, revision) = fixture.patch(ME, "Change", fixture.root, head);

    assert_eq!(
        status(&fixture, patch),
        MergeStatus::Overlaps {
            paths: vec!["README".to_owned()]
        }
    );

    let error = rebase_patch(&fixture, patch, revision, tip).unwrap_err();
    assert_eq!(error.code(), "MergeError.Stale");
    assert_eq!(fixture.get_patch(patch).revisions().count(), 1);
    let branch = git::refs::patch(&patch).with_namespace((&key(ME)).into());
    assert!(
        fixture
            .repo()
            .backend
            .refname_to_id(branch.as_str())
            .is_err()
    );
}

#[test]
fn rebase_fails_as_stale_for_another_tip_than_the_caller_saw() {
    let fixture = Fixture::new(&[BOB], 1);
    let tip = fixture.child(fixture.root, "tip");
    fixture.set_head(ME, tip);
    fixture.set_head(BOB, tip);
    fixture.set_canonical(tip);
    let head = fixture.child(fixture.root, "change");
    let (patch, revision) = fixture.patch(ME, "Change", fixture.root, head);
    assert!(matches!(
        status(&fixture, patch),
        MergeStatus::RebaseClean { .. }
    ));

    let error = rebase_patch(&fixture, patch, revision, fixture.root).unwrap_err();
    assert_eq!(error.code(), "MergeError.Stale");
    assert_eq!(fixture.get_patch(patch).revisions().count(), 1);
}

#[test]
fn revisions_that_cannot_be_rebased_are_unsupported() {
    let fixture = Fixture::new(&[BOB], 1);
    let tip = fixture.child(fixture.root, "tip");
    fixture.set_head(ME, tip);
    fixture.set_head(BOB, tip);
    fixture.set_canonical(tip);
    let left = fixture.child(fixture.root, "left");
    let right = fixture.child(fixture.root, "right");
    let merge = fixture.commit(&[left, right], &[("right", Some("right"))], "merge");
    let unrelated = fixture.commit(&[], &[("other", Some("other"))], "unrelated");
    let empty = fixture.commit(&[fixture.root], &[], "empty");
    let (merges, _) = fixture.patch(ME, "Merges", fixture.root, merge);
    let (apart, _) = fixture.patch(ME, "Apart", unrelated, unrelated);
    let (nothing, _) = fixture.patch(ME, "Nothing", fixture.root, empty);

    for (patch, reason) in [
        (merges, Unsupported::MergeCommits),
        (apart, Unsupported::Unrelated),
        (nothing, Unsupported::AlreadyInTarget),
    ] {
        assert_eq!(status(&fixture, patch), MergeStatus::Unsupported { reason });
    }
}

#[test]
fn rebase_moves_an_existing_reference_to_the_patch() {
    let fixture = Fixture::new(&[BOB], 1);
    let tip = fixture.child(fixture.root, "tip");
    fixture.set_head(ME, tip);
    fixture.set_head(BOB, tip);
    fixture.set_canonical(tip);
    let first = fixture.child(fixture.root, "first");
    let (patch, revision) = fixture.patch(BOB, "Change", fixture.root, first);
    let name = format!("patches/{patch}");
    fixture.set_branch(ME, &name, first);

    let rebased = rebase_patch(&fixture, patch, revision, tip).unwrap();

    let stored = fixture.get_patch(patch);
    let head = git::raw::Oid::from(stored.revision(&rebased).unwrap().head());
    assert_eq!(fixture.branch(ME, &name), Some(head));
}
