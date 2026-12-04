//! Adopting the head of another delegate: the local key's canonical branch
//! moves to it, by fast-forward or, if the user agrees to drop the commits
//! the head lacks, by a reset. That settles a fork or a pending branch
//! without a working copy.

use radicle::cob::patch::PatchId;
use radicle::crypto::PublicKey;
use radicle::git;
use radicle::git::canonical::error::QuorumError;
use radicle::git::canonical::{Canonical, Object, Quorum};
use radicle::identity::{Did, Doc};
use radicle::storage::RepositoryError;
use radicle::storage::git::Repository;
use serde::Serialize;
use ts_rs::TS;

use crate::branch;

/// The most commits that an [`AdoptStatus::Adoptable`] lists.
const LISTED: usize = 20;

/// What the local key can do about the head of a delegate's canonical
/// branch.
#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "repo/")]
pub struct AdoptState {
    /// The patch that brought the delegate's branch to its head.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub patch: Option<AdoptPatch>,
    pub status: AdoptStatus,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "repo/")]
pub struct AdoptPatch {
    #[ts(as = "String")]
    pub id: PatchId,
    pub title: String,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "status")]
#[ts(export)]
#[ts(export_to = "repo/")]
pub enum AdoptStatus {
    /// The rule of the branch does not allow the local key.
    NotDelegate,
    /// The local key's branch contains the head already.
    Contained,
    /// The local key's branch has commits that the head lacks. Moving it to
    /// the head drops them from the branch.
    #[serde(rename_all = "camelCase")]
    WouldReset {
        #[ts(as = "String")]
        head: git::Oid,
        /// The head of the local key's branch.
        #[ts(as = "String")]
        mine: git::Oid,
        /// The first commits the move drops, children before parents.
        dropped: Vec<AdoptCommit>,
        /// The number of commits it drops beyond `dropped`.
        more: usize,
    },
    /// Moving to the head would not help: the delegates would diverge at
    /// or past a quorum with the local key on it, or the delegate has no
    /// branch in storage.
    Unresolved,
    /// The local key's branch can move to the head by fast-forward, which
    /// gives the head one more delegate.
    #[serde(rename_all = "camelCase")]
    Adoptable {
        #[ts(as = "String")]
        head: git::Oid,
        /// The first commits the local key's branch takes on, children
        /// before parents.
        commits: Vec<AdoptCommit>,
        /// The number of commits it takes on beyond `commits`.
        more: usize,
        /// The commit that a quorum of the delegates has once the local
        /// key's branch is at the head, if that commit contains the head.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(as = "Option<String>", optional)]
        settles: Option<git::Oid>,
        /// The number of delegates the head lacks after the move.
        needed: usize,
    },
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "repo/")]
pub struct AdoptCommit {
    #[ts(as = "String")]
    pub id: git::Oid,
    /// The first line of the commit message.
    pub summary: String,
}

/// An adopt status with what it was computed from.
pub(crate) struct Assessment {
    pub(crate) status: AdoptStatus,
    /// The head of the local key's branch.
    pub(crate) mine: Option<git::raw::Oid>,
    /// The head of the delegate's branch.
    pub(crate) head: Option<git::raw::Oid>,
    /// The commit that a quorum of the delegates has.
    pub(crate) quorum: Option<git::raw::Oid>,
    /// The commits the local key's branch takes on, children before
    /// parents. Empty unless the status is `Adoptable` or `WouldReset`.
    pub(crate) commits: Vec<git::raw::Oid>,
}

/// What `me` can do about the head of `delegate` on `branch`.
pub(crate) fn assess(
    repo: &Repository,
    doc: &Doc,
    branch: &git::fmt::Qualified,
    delegate: &PublicKey,
    me: &PublicKey,
) -> Result<Assessment, branch::Error> {
    let raw = &repo.backend;
    let mut assessed = Assessment {
        status: AdoptStatus::NotDelegate,
        mine: None,
        head: None,
        quorum: None,
        commits: Vec::new(),
    };
    let crefs = doc.canonical_refs().map_err(RepositoryError::from)?;
    let Some((_, rule)) = crefs.rules().matches(branch).next() else {
        return Ok(assessed);
    };
    let canonical = || Canonical::new(branch.clone(), rule, raw).find_objects();

    assessed.head = branch::commit_at(raw, branch.with_namespace(delegate.into()).as_str())?;
    assessed.mine = branch::commit_at(raw, branch.with_namespace(me.into()).as_str())?;
    assessed.quorum = commit_quorum(canonical()?.quorum())?;

    let allowed = rule.allowed();
    if !allowed.contains(&Did::from(*me)) {
        return Ok(assessed);
    }
    assessed.status = AdoptStatus::Unresolved;
    let Some(head) = assessed.head else {
        return Ok(assessed);
    };
    if !allowed.contains(&Did::from(*delegate)) {
        return Ok(assessed);
    }
    if let Some(mine) = assessed.mine {
        if branch::contains(raw, mine, head)? {
            assessed.status = AdoptStatus::Contained;
            return Ok(assessed);
        }
        if !branch::contains(raw, head, mine)? {
            assessed.commits = branch::commits_between(raw, mine, head)?;
            let dropped = branch::commits_between(raw, head, mine)?;
            let listed = listed(raw, &dropped)?;
            assessed.status = AdoptStatus::WouldReset {
                head: head.into(),
                mine: mine.into(),
                more: dropped.len() - listed.len(),
                dropped: listed,
            };
            return Ok(assessed);
        }
    }

    // Heartwood decides what a quorum has once the local key is on the
    // head. No quorum still gives the head one more delegate, while a
    // quorum elsewhere, or several, leaves the move without effect.
    let mut adopted = canonical()?;
    adopted.found_objects([(Did::from(*me), Object::Commit { id: head.into() })]);
    let settles = match adopted.quorum() {
        Ok(Quorum {
            object: Object::Commit { id },
            ..
        }) => {
            let quorum = git::raw::Oid::from(id);
            if branch::contains(raw, quorum, head)? {
                Some(quorum)
            } else if branch::contains(raw, head, quorum)? {
                None
            } else {
                return Ok(assessed);
            }
        }
        Err(QuorumError::NoCandidates { .. }) => None,
        Ok(_)
        | Err(
            QuorumError::DivergingCommits { .. }
            | QuorumError::DivergingTags { .. }
            | QuorumError::DifferentTypes { .. }
            | QuorumError::MergeBase(_),
        ) => return Ok(assessed),
        Err(e) => return Err(e.into()),
    };
    let mut votes = 1;
    for did in allowed.iter().filter(|did| *did != &Did::from(*me)) {
        let name = branch.with_namespace(did.as_key().into());
        if let Some(other) = branch::commit_at(raw, name.as_str())?
            && branch::contains(raw, other, head)?
        {
            votes += 1;
        }
    }
    let needed = usize::from(*rule.threshold()).saturating_sub(votes);

    let mut floor = assessed.mine.or(assessed.quorum);
    if floor.is_none() {
        let mut heads = Vec::new();
        for did in allowed.iter() {
            let name = branch.with_namespace(did.as_key().into());
            heads.extend(branch::commit_at(raw, name.as_str())?);
        }
        heads.sort();
        heads.dedup();
        floor = branch::common_base(raw, &heads)?.filter(|base| *base != head);
    }
    assessed.commits = match floor {
        Some(floor) => branch::commits_between(raw, floor, head)?,
        None => vec![head],
    };
    let commits = listed(raw, &assessed.commits)?;
    assessed.status = AdoptStatus::Adoptable {
        head: head.into(),
        more: assessed.commits.len() - commits.len(),
        commits,
        settles: settles.map(Into::into),
        needed,
    };

    Ok(assessed)
}

/// The first [`LISTED`] of `commits`, with their summaries.
fn listed(
    raw: &git::raw::Repository,
    commits: &[git::raw::Oid],
) -> Result<Vec<AdoptCommit>, git::raw::Error> {
    commits
        .iter()
        .take(LISTED)
        .map(|id| {
            let commit = raw.find_commit(*id)?;
            Ok(AdoptCommit {
                id: (*id).into(),
                summary: String::from_utf8_lossy(commit.summary_bytes().unwrap_or_default())
                    .into_owned(),
            })
        })
        .collect()
}

/// The commit of a quorum; `None` if the delegates have none, or agree on a
/// tag.
fn commit_quorum(
    quorum: Result<Quorum<'_>, QuorumError>,
) -> Result<Option<git::raw::Oid>, QuorumError> {
    match quorum {
        Ok(Quorum {
            object: Object::Commit { id },
            ..
        }) => Ok(Some(id.into())),
        Ok(_)
        | Err(
            QuorumError::NoCandidates { .. }
            | QuorumError::DivergingCommits { .. }
            | QuorumError::DivergingTags { .. }
            | QuorumError::DifferentTypes { .. }
            | QuorumError::MergeBase(_),
        ) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The commits among which a patch that brought a delegate's branch to
/// `head` has its revision head: those past `quorum`, or `head` alone
/// without one. Children come before parents.
pub(crate) fn patch_range(
    raw: &git::raw::Repository,
    quorum: Option<git::raw::Oid>,
    head: git::raw::Oid,
) -> Result<Vec<git::raw::Oid>, git::raw::Error> {
    match quorum {
        Some(quorum) if quorum != head => branch::commits_between(raw, quorum, head),
        _ => Ok(vec![head]),
    }
}

#[cfg(test)]
mod tests;
