//! Rebasing the commits of a patch revision onto its target branch, without
//! a working copy, where no content has to be merged.

use std::collections::{BTreeMap, BTreeSet};

use radicle::git;
use radicle::storage::ReadRepository as _;
use radicle::storage::git::Repository;

/// The priority of the in-memory object database of a dry run. The loose
/// and packed backends of libgit2 have priorities 1 and 2, and writes go to
/// the backend with the highest.
const MEMPACK_PRIORITY: i32 = 1000;

/// What rebasing a revision onto a commit gives.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The commits were picked onto the target.
    Clean {
        /// The last of the new commits.
        head: git::raw::Oid,
        /// The number of new commits.
        commits: usize,
    },
    /// The revision and the target changed the same paths, or paths that
    /// can affect each other.
    Overlaps { paths: Vec<String> },
    /// The revision has a commit with more or fewer than one parent.
    MergeCommits,
    /// The revision and the target have no commit in common.
    Unrelated,
    /// No commit of the revision changes the target.
    Empty,
}

/// `rebase`, with the new objects kept in memory. No object is written to
/// `repo`, though libgit2 may update the modification time of one that
/// exists.
pub(crate) fn dry_run(
    repo: &Repository,
    onto: git::raw::Oid,
    head: git::raw::Oid,
) -> Result<Outcome, git::raw::Error> {
    // A handle of its own, so that the in-memory backend does not serve the
    // writes of `repo.backend`.
    let raw = git::raw::Repository::open_bare(repo.path())?;
    let odb = raw.odb()?;
    let _mempack = odb.add_new_mempack_backend(MEMPACK_PRIORITY)?;

    rebase(&raw, onto, head)
}

/// Picks the commits of `head` that `onto` lacks onto `onto`, oldest first,
/// each with its author and message and the user's committer. A commit
/// that changes nothing is left out. Writes commits and trees, and no
/// reference.
///
/// The commits are only picked if the same rebase with any Git
/// implementation would give the same trees: since their common ancestor,
/// `head` and `onto` changed no path in common, neither changed a path
/// inside a path of the other, and neither removed a file from a directory
/// below the root to which the other added one. The last case is the one in
/// which Git may take the directory as renamed and move the added file
/// along. Each new commit must then change its parent as the commit it was
/// picked from changed its own; `Overlaps` names the paths of one that does
/// not.
pub(crate) fn rebase(
    raw: &git::raw::Repository,
    onto: git::raw::Oid,
    head: git::raw::Oid,
) -> Result<Outcome, git::raw::Error> {
    let base = match raw.merge_base(onto, head) {
        Ok(base) => base,
        Err(e) if e.code() == git::raw::ErrorCode::NotFound => return Ok(Outcome::Unrelated),
        Err(e) => return Err(e),
    };
    let mut walk = raw.revwalk()?;
    walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::REVERSE)?;
    walk.push(head)?;
    walk.hide(onto)?;
    let commits = walk
        .map(|oid| raw.find_commit(oid?))
        .collect::<Result<Vec<_>, _>>()?;
    if commits.iter().any(|commit| commit.parent_count() != 1) {
        return Ok(Outcome::MergeCommits);
    }

    let base_tree = raw.find_commit(base)?.tree()?;
    let onto_commit = raw.find_commit(onto)?;
    let ours = changes(raw, &base_tree, &raw.find_commit(head)?.tree()?)?;
    let theirs = changes(raw, &base_tree, &onto_commit.tree()?)?;
    let overlaps = overlaps(&ours, &theirs);
    if !overlaps.is_empty() {
        return Ok(Outcome::Overlaps {
            paths: lossy(overlaps),
        });
    }

    let committer = committer(raw)?;
    let mut tip = onto_commit;
    let mut picked = 0;
    for commit in &commits {
        if commit.tree_id() == commit.parent(0)?.tree_id() {
            continue;
        }
        let mut index = raw.cherrypick_commit(commit, &tip, 0, None)?;
        if index.has_conflicts() {
            let mut paths = BTreeSet::new();
            for conflict in index.conflicts()? {
                let conflict = conflict?;
                let sides = [conflict.ancestor, conflict.our, conflict.their];
                paths.extend(sides.into_iter().flatten().map(|entry| entry.path));
            }
            return Ok(Outcome::Overlaps {
                paths: lossy(paths),
            });
        }
        let tree = raw.find_tree(index.write_tree_to(raw)?)?;
        // The pick may have merged content, even if the revision as a whole
        // changed no path that the target changed.
        let expected = changes(raw, &commit.parent(0)?.tree()?, &commit.tree()?)?;
        let found = changes(raw, &tip.tree()?, &tree)?;
        if expected != found {
            let differing = expected
                .iter()
                .filter(|(path, change)| found.get(*path) != Some(change))
                .chain(
                    found
                        .iter()
                        .filter(|(path, _)| !expected.contains_key(*path)),
                )
                .map(|(path, _)| path.clone())
                .collect();
            return Ok(Outcome::Overlaps {
                paths: lossy(differing),
            });
        }
        let oid = raw.commit(
            None,
            &commit.author(),
            &committer,
            commit.message_raw()?,
            &tree,
            &[&tip],
        )?;
        tip = raw.find_commit(oid)?;
        picked += 1;
    }
    if picked == 0 {
        return Ok(Outcome::Empty);
    }

    Ok(Outcome::Clean {
        head: tip.id(),
        commits: picked,
    })
}

/// The content of a path: its object and file mode.
type Content = (git::raw::Oid, git2::FileMode);

/// How a path differs between two trees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Change {
    /// `None` if the path is new.
    before: Option<Content>,
    /// `None` if the path is gone.
    after: Option<Content>,
}

/// The paths that differ between `old` and `new`. A renamed file is one
/// path that is gone and one that is new.
fn changes(
    raw: &git::raw::Repository,
    old: &git::raw::Tree,
    new: &git::raw::Tree,
) -> Result<BTreeMap<Vec<u8>, Change>, git::raw::Error> {
    let diff = raw.diff_tree_to_tree(Some(old), Some(new), None)?;
    let mut changes = BTreeMap::<Vec<u8>, Change>::new();
    let side = |file: git2::DiffFile| {
        let content = (!file.id().is_zero()).then(|| (file.id(), file.mode()));
        file.path_bytes().map(|path| (path.to_vec(), content))
    };

    for delta in diff.deltas() {
        if let Some((path, before)) = side(delta.old_file()) {
            let change = changes.entry(path).or_insert(Change {
                before: None,
                after: None,
            });
            change.before = before;
        }
        if let Some((path, after)) = side(delta.new_file()) {
            let change = changes.entry(path).or_insert(Change {
                before: None,
                after: None,
            });
            change.after = after;
        }
    }
    Ok(changes)
}

/// The directories that contain `path`, without the root.
fn directories(path: &[u8]) -> impl Iterator<Item = &[u8]> {
    path.iter()
        .enumerate()
        .filter(|(_, byte)| **byte == b'/')
        .map(|(at, _)| &path[..at])
}

/// The directories below the root that contain a path of `changes` for
/// which `keep` holds.
fn directories_of(
    changes: &BTreeMap<Vec<u8>, Change>,
    keep: impl Fn(&Change) -> bool,
) -> BTreeSet<&[u8]> {
    changes
        .iter()
        .filter(|(_, change)| keep(change))
        .flat_map(|(path, _)| directories(path))
        .collect()
}

/// The paths of `ours` that picking its changes onto `theirs` could not
/// take over as they are. See `rebase`.
fn overlaps(
    ours: &BTreeMap<Vec<u8>, Change>,
    theirs: &BTreeMap<Vec<u8>, Change>,
) -> BTreeSet<Vec<u8>> {
    let their_directories = directories_of(theirs, |_| true);
    let removed_from = directories_of(theirs, |change| change.after.is_none());
    let added_to = directories_of(theirs, |change| change.before.is_none());

    ours.iter()
        .filter(|(path, change)| {
            let path = path.as_slice();
            let within = |changed: &BTreeSet<&[u8]>| {
                directories(path).any(|directory| changed.contains(directory))
            };
            theirs.contains_key(path)
                || their_directories.contains(path)
                || directories(path).any(|directory| theirs.contains_key(directory))
                || (change.before.is_none() && within(&removed_from))
                || (change.after.is_none() && within(&added_to))
        })
        .map(|(path, _)| path.clone())
        .collect()
}

fn lossy(paths: BTreeSet<Vec<u8>>) -> Vec<String> {
    paths
        .iter()
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .collect()
}

/// The committer that `git rebase` would use: `user.name` and `user.email`
/// from the user's Git config. A storage repository sets its own, from the
/// node's alias and key, which is only used if the user's config has none.
fn committer(raw: &git::raw::Repository) -> Result<git::raw::Signature<'static>, git::raw::Error> {
    let user = git2::Config::open_default().and_then(|config| {
        Ok((
            config.get_string("user.name")?,
            config.get_string("user.email")?,
        ))
    });
    match user {
        Ok((name, email)) => git::raw::Signature::now(&name, &email),
        Err(_) => raw.signature(),
    }
}
#[cfg(test)]
mod tests;
