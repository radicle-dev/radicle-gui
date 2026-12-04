//! The state of a canonical branch among the delegates that may move it.

use std::collections::{BTreeMap, BTreeSet};

use radicle::git;
use radicle::git::canonical::Canonical;
use radicle::git::canonical::error::{FindObjectsError, QuorumError};
use radicle::identity::{Did, Doc};
use radicle::node::AliasStore;
use radicle::storage::RepositoryError;
use radicle::storage::git::Repository;
use serde::Serialize;
use ts_rs::TS;

use crate::cobs::Author;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error(transparent)]
    Repository(#[from] RepositoryError),
    #[error(transparent)]
    Git(#[from] git::raw::Error),
    #[error(transparent)]
    FindObjects(#[from] FindObjectsError),
    #[error(transparent)]
    Quorum(#[from] QuorumError),
    #[error("the canonical value {oid} of '{branch}' is not a commit")]
    NotACommit { branch: String, oid: git::Oid },
    #[error("'{0}' is not a branch name")]
    InvalidName(String),
}

impl Error {
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NotACommit { .. } => "BranchError.NotACommit",
            Self::InvalidName(_) => "BranchError.InvalidName",
            Self::Repository(_) | Self::Git(_) | Self::FindObjects(_) | Self::Quorum(_) => {
                "UnknownError"
            }
        }
    }
}

/// A canonical branch as this node has it.
#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "repo/")]
pub struct BranchState {
    /// The canonical reference in storage, which holds the value the
    /// delegates last agreed on.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(as = "Option<String>", optional)]
    pub canonical: Option<git::Oid>,
    /// The number of delegates that the branch's rule requires.
    pub threshold: usize,
    pub agreement: Agreement,
    /// The delegates whose head the tip of an agreed or pending branch does
    /// not contain. Empty for a forked branch, whose sides name them.
    pub strayed: Vec<Author>,
    /// The delegates of the rule whose branch is not in storage, or does not
    /// point to a commit.
    pub unknown: Vec<Author>,
}

/// How the heads of the delegates relate to each other.
///
/// The tip of a branch is the head that contains the commit a quorum of the
/// delegates has, and every other head that contains that commit. If such
/// heads diverge, the tip is the commit of the quorum.
#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "status")]
#[ts(export)]
#[ts(export_to = "repo/")]
pub enum Agreement {
    /// A quorum of the delegates has the tip, and the canonical reference
    /// points to it.
    #[serde(rename_all = "camelCase")]
    Agreed {
        #[ts(as = "String")]
        tip: git::Oid,
    },
    /// The canonical reference does not point to the tip: the tip has fewer
    /// delegates than the threshold, or the reference has yet to move.
    #[serde(rename_all = "camelCase")]
    Pending {
        /// The commit that a quorum of the delegates has. `None` if one head
        /// contains all others, and those behind it diverge.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(as = "Option<String>", optional)]
        quorum: Option<git::Oid>,
        #[ts(as = "String")]
        tip: git::Oid,
        /// The delegates ahead of `quorum`. Without a quorum, those ahead of
        /// the latest commit that every head contains.
        ahead: Vec<Ahead>,
        /// The number of delegates the tip lacks to become canonical.
        votes_needed: usize,
    },
    /// The heads diverge, and no commit has a quorum because of it.
    #[serde(rename_all = "camelCase")]
    Forked {
        /// The latest commit that every side contains.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(as = "Option<String>", optional)]
        base: Option<git::Oid>,
        sides: Vec<Side>,
    },
    /// Fewer delegates than the threshold have a branch in storage.
    #[serde(rename_all = "camelCase")]
    NoQuorum { known: usize },
}

/// A delegate whose head is ahead of the commit a quorum has.
#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "repo/")]
pub struct Ahead {
    pub delegate: Author,
    pub commits: usize,
}

/// One line of a forked branch.
#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "repo/")]
pub struct Side {
    #[ts(as = "String")]
    pub tip: git::Oid,
    /// The first line of the tip's commit message.
    pub summary: String,
    /// The delegates whose head is on this side, past the base. Those at
    /// the tip come first.
    pub delegates: Vec<Author>,
    /// The number of commits on this side since the base; `None` if the
    /// sides have no commit in common.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ahead: Option<usize>,
}

/// The state of `branch` in `repo`; `None` if no canonical reference rule
/// matches it, or if neither a delegate nor the node has it.
pub fn state(
    repo: &Repository,
    doc: &Doc,
    branch: &git::fmt::Qualified,
    aliases: &impl AliasStore,
) -> Result<Option<BranchState>, Error> {
    let crefs = doc.canonical_refs().map_err(RepositoryError::from)?;
    let Some((_, rule)) = crefs.rules().matches(branch).next() else {
        return Ok(None);
    };
    let threshold = usize::from(*rule.threshold());
    let raw = &repo.backend;
    let canonical = ref_at(raw, branch.as_str())?;

    let mut heads = BTreeMap::new();
    let mut unknown = Vec::new();
    for did in rule.allowed().iter() {
        let name = branch.with_namespace(did.as_key().into());
        match commit_at(raw, name.as_str())? {
            Some(head) => {
                heads.insert(*did, head);
            }
            None => unknown.push(Author::new(did, aliases)),
        }
    }
    if heads.is_empty() && canonical.is_none() {
        return Ok(None);
    }

    let mut strayed = Vec::new();
    let quorum = Canonical::new(branch.clone(), rule, raw)
        .find_objects()?
        .quorum();
    let distinct = heads.values().copied().collect::<BTreeSet<_>>();
    let agreement = match (quorum, tips(raw, &distinct)?.as_slice()) {
        (_, []) => Agreement::NoQuorum { known: 0 },
        (Ok(quorum), _) if !quorum.object.is_commit() => {
            return Err(Error::NotACommit {
                branch: branch.to_string(),
                oid: quorum.object.id(),
            });
        }
        (Ok(quorum), _) => {
            let quorum = git::raw::Oid::from(quorum.object.id());
            let mut ahead = BTreeSet::new();
            for head in &distinct {
                if contains(raw, *head, quorum)? {
                    ahead.insert(*head);
                }
            }
            let tip = match tips(raw, &ahead)?.as_slice() {
                [tip] => *tip,
                _ => quorum,
            };
            for (did, head) in &heads {
                if !contains(raw, tip, *head)? {
                    strayed.push(Author::new(did, aliases));
                }
            }
            if tip == quorum && canonical == Some(quorum) {
                Agreement::Agreed { tip: tip.into() }
            } else {
                pending(raw, &heads, Some(quorum), tip, threshold, aliases)?
            }
        }
        // `quorum()` fails with `MergeBase` for heads without a commit in
        // common.
        (Err(QuorumError::MergeBase(_)), tips @ [_, _, ..]) => forked(raw, &heads, tips, aliases)?,
        (
            Err(
                QuorumError::NoCandidates { .. }
                | QuorumError::DivergingCommits { .. }
                | QuorumError::DivergingTags { .. }
                | QuorumError::DifferentTypes { .. },
            ),
            tips,
        ) => match tips {
            // One head contains all others, such as a merge commit over the
            // sides of a fork.
            [tip] if heads.len() >= threshold => {
                pending(raw, &heads, None, *tip, threshold, aliases)?
            }
            [_] => Agreement::NoQuorum { known: heads.len() },
            tips => forked(raw, &heads, tips, aliases)?,
        },
        (Err(e), _) => return Err(e.into()),
    };

    Ok(Some(BranchState {
        canonical: canonical.map(Into::into),
        threshold,
        agreement,
        strayed,
        unknown,
    }))
}

/// Whether `descendant` is `ancestor`, or descends from it.
pub(crate) fn contains(
    raw: &git::raw::Repository,
    descendant: git::raw::Oid,
    ancestor: git::raw::Oid,
) -> Result<bool, git::raw::Error> {
    Ok(descendant == ancestor || raw.graph_descendant_of(descendant, ancestor)?)
}

/// The object `name` points to; `None` if there is no such reference.
pub(crate) fn ref_at(
    raw: &git::raw::Repository,
    name: &str,
) -> Result<Option<git::raw::Oid>, git::raw::Error> {
    match raw.refname_to_id(name) {
        Ok(oid) => Ok(Some(oid)),
        Err(e) if e.code() == git::raw::ErrorCode::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// The commit `name` points to; `None` if there is no such reference, or it
/// does not point to a commit.
pub(crate) fn commit_at(
    raw: &git::raw::Repository,
    name: &str,
) -> Result<Option<git::raw::Oid>, git::raw::Error> {
    // A lookup by type fails as not found for an object of another type.
    match raw.refname_to_id(name).and_then(|oid| raw.find_commit(oid)) {
        Ok(commit) => Ok(Some(commit.id())),
        Err(e) if e.code() == git::raw::ErrorCode::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// The commits of `new` that `old` lacks, children before parents.
pub(crate) fn commits_between(
    raw: &git::raw::Repository,
    old: git::raw::Oid,
    new: git::raw::Oid,
) -> Result<Vec<git::raw::Oid>, git::raw::Error> {
    let mut walk = raw.revwalk()?;
    walk.push(new)?;
    walk.hide(old)?;
    walk.collect()
}

/// The latest commit that all of `commits` contain, if there is one.
pub(crate) fn common_base(
    raw: &git::raw::Repository,
    commits: &[git::raw::Oid],
) -> Result<Option<git::raw::Oid>, git::raw::Error> {
    // libgit2 computes no merge base of fewer than two commits.
    if let [commit] = commits {
        return Ok(Some(*commit));
    }
    match raw.merge_base_octopus(commits) {
        Ok(base) => Ok(Some(base)),
        Err(e) if e.code() == git::raw::ErrorCode::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Those of `heads` that no other head descends from.
fn tips(
    raw: &git::raw::Repository,
    heads: &BTreeSet<git::raw::Oid>,
) -> Result<Vec<git::raw::Oid>, git::raw::Error> {
    let mut tips = Vec::new();
    for head in heads {
        let mut behind = false;
        for other in heads {
            if other != head && raw.graph_descendant_of(*other, *head)? {
                behind = true;
                break;
            }
        }
        if !behind {
            tips.push(*head);
        }
    }
    Ok(tips)
}

/// The pending state of a branch whose `tip` contains the heads of all
/// delegates that have not strayed.
fn pending(
    raw: &git::raw::Repository,
    heads: &BTreeMap<Did, git::raw::Oid>,
    quorum: Option<git::raw::Oid>,
    tip: git::raw::Oid,
    threshold: usize,
    aliases: &impl AliasStore,
) -> Result<Agreement, git::raw::Error> {
    let base = match quorum {
        Some(quorum) => Some(quorum),
        None => {
            let distinct = heads.values().copied().collect::<BTreeSet<_>>();
            common_base(raw, &Vec::from_iter(distinct))?
        }
    };
    let mut ahead = Vec::new();
    let mut votes = 0;
    for (did, head) in heads {
        if contains(raw, *head, tip)? {
            votes += 1;
        }
        let Some(base) = base else {
            continue;
        };
        if !contains(raw, tip, *head)? {
            continue;
        }
        let (commits, _) = raw.graph_ahead_behind(*head, base)?;
        if commits > 0 {
            ahead.push(Ahead {
                delegate: Author::new(did, aliases),
                commits,
            });
        }
    }

    Ok(Agreement::Pending {
        quorum: quorum.map(Into::into),
        tip: tip.into(),
        ahead,
        votes_needed: threshold.saturating_sub(votes),
    })
}

fn forked(
    raw: &git::raw::Repository,
    heads: &BTreeMap<Did, git::raw::Oid>,
    tips: &[git::raw::Oid],
    aliases: &impl AliasStore,
) -> Result<Agreement, git::raw::Error> {
    let base = common_base(raw, tips)?;
    let mut sides = Vec::new();
    for tip in tips {
        let mut delegates = Vec::new();
        for (did, head) in heads {
            let past_base = match base {
                Some(base) => !contains(raw, base, *head)?,
                None => true,
            };
            if past_base && contains(raw, *tip, *head)? {
                delegates.push((head != tip, Author::new(did, aliases)));
            }
        }
        delegates.sort_by_key(|(behind, _)| *behind);
        let delegates = delegates.into_iter().map(|(_, author)| author).collect();
        let ahead = base
            .map(|base| raw.graph_ahead_behind(*tip, base))
            .transpose()?
            .map(|(ahead, _)| ahead);
        let commit = raw.find_commit(*tip)?;
        sides.push(Side {
            tip: (*tip).into(),
            summary: String::from_utf8_lossy(commit.summary_bytes().unwrap_or_default())
                .into_owned(),
            delegates,
            ahead,
        });
    }

    Ok(Agreement::Forked {
        base: base.map(Into::into),
        sides,
    })
}

#[cfg(test)]
mod tests;
