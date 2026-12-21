//! Merging a patch revision into its target branch, without a working copy.
//! A revision that is not based on the tip of the branch is rebased first,
//! see [`crate::rebase`].

use radicle::cob::patch::{self, Patch, PatchId, Revision, RevisionId};
use radicle::crypto::PublicKey;
use radicle::git;
use radicle::git::canonical::error::QuorumError;
use radicle::identity::{Did, Doc};
use radicle::node::AliasStore;
use radicle::patch::cache::Patches as _;
use radicle::storage::git::Repository;
use radicle::storage::{RepositoryError, SignRepository as _};
use serde::Serialize;
use ts_rs::TS;

use crate::branch;
use crate::branch::Agreement;
use crate::cobs::Author;
use crate::rebase;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("patch {0} not found")]
    PatchNotFound(PatchId),
    #[error("revision {0} not found")]
    RevisionNotFound(RevisionId),
    /// The patch or its target branch is no longer as the caller saw it.
    #[error("the patch or its target branch changed, try again")]
    Stale,
    /// The patch did not keep the `Merge` action that was written to it.
    #[error("the merge of revision {0} was not recorded")]
    NotRecorded(RevisionId),
    /// Adopting a merge would drop commits that are not those of the
    /// revision the local key merged.
    #[error("your branch has commits besides those of the revision you merged")]
    NotOwnRevision,
}

impl Error {
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::PatchNotFound(_) => "MergeError.PatchNotFound",
            Self::RevisionNotFound(_) => "MergeError.RevisionNotFound",
            Self::Stale => "MergeError.Stale",
            Self::NotRecorded(_) => "MergeError.NotRecorded",
            Self::NotOwnRevision => "MergeError.NotOwnRevision",
        }
    }
}

/// What the local key can do to merge a revision of a patch.
#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "cob/patch/")]
pub struct MergeState {
    #[ts(as = "String")]
    pub revision: RevisionId,
    /// The branch the patch targets, without `refs/heads/`.
    pub target: String,
    /// The patch is merged, and neither the canonical branch nor the local
    /// key's branch contains the merged commit: a merge adds the key's own to
    /// those the patch has.
    pub cosign: bool,
    /// The merges that count towards the target branch; `None` if no rule
    /// matches it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub merges: Option<Merges>,
    /// Whether the local key's branch can move to the head of this revision
    /// in place of its merge of another revision, see [`can_reset`].
    pub resettable: bool,
    pub status: MergeStatus,
}

/// The merges of the DIDs that the rule of a target branch allows.
#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "cob/patch/")]
pub struct Merges {
    /// How many of them have to merge the same revision.
    pub threshold: usize,
    /// One for each DID the rule allows, in the order of the rule.
    pub delegates: Vec<DelegateMerge>,
}

/// A DID that the rule of a target branch allows, and its merge.
#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "cob/patch/")]
pub struct DelegateMerge {
    pub author: Author,
    /// The revision it merged; `None` without a merge.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(as = "Option<String>", optional)]
    pub revision: Option<RevisionId>,
    /// Whether it is the local key.
    pub me: bool,
    /// The head of its target branch, if it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(as = "Option<String>", optional)]
    pub head: Option<git::Oid>,
    /// Whether the local key's branch can move to `head` in place of its
    /// merge, see [`can_reset`].
    pub resettable: bool,
}

/// Whether the local key's branch can move from `mine` to `theirs` dropping
/// only commits of `own`, the revision the key merged, which stay in the
/// patch: `mine` is the head of `own`, and `theirs` contains its base.
pub(crate) fn can_reset(
    raw: &git::raw::Repository,
    own: &Revision,
    mine: git::raw::Oid,
    theirs: git::raw::Oid,
) -> Result<bool, git::raw::Error> {
    Ok(mine == git::raw::Oid::from(own.head())
        && mine != theirs
        && branch::contains(raw, theirs, own.base().into())?)
}

/// The merges of `patch` by the DIDs that the rule of `target` allows.
pub(crate) fn merges(
    repo: &Repository,
    doc: &Doc,
    patch: &Patch,
    target: &git::fmt::Qualified,
    me: &PublicKey,
    aliases: &impl AliasStore,
) -> Result<Option<Merges>, crate::error::Error> {
    let crefs = doc.canonical_refs().map_err(RepositoryError::from)?;
    let Some((_, rule)) = crefs.rules().matches(target).next() else {
        return Ok(None);
    };
    let raw = &repo.backend;
    let merged = |did: &Did| {
        patch
            .merges()
            .find(|(actor, _)| Did::from(**actor) == *did)
            .map(|(_, merge)| merge.revision)
    };
    let head =
        |did: &Did| branch::commit_at(raw, target.with_namespace(did.as_key().into()).as_str());
    let me = Did::from(*me);
    let own = merged(&me).and_then(|revision| patch.revision(&revision));
    let mine = head(&me)?;
    let delegates = rule
        .allowed()
        .iter()
        .map(|did| {
            let head = head(did)?;
            let resettable = match (own, mine, head) {
                (Some(own), Some(mine), Some(theirs)) if *did != me => {
                    can_reset(raw, own, mine, theirs)?
                }
                _ => false,
            };
            Ok::<_, git::raw::Error>(DelegateMerge {
                author: Author::new(did, aliases),
                revision: merged(did),
                me: *did == me,
                head: head.map(Into::into),
                resettable,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(Some(Merges {
        threshold: usize::from(*rule.threshold()),
        delegates,
    }))
}

#[derive(Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "status")]
#[ts(export)]
#[ts(export_to = "cob/patch/")]
pub enum MergeStatus {
    /// The rule of the target branch does not allow the local key.
    NotAllowed,
    /// The delegates of the target branch are forked or lack a quorum, or
    /// the local key's branch has strayed from theirs.
    TargetNotAgreed { reason: NotAgreed },
    /// The patch is merged, and the canonical branch or the local key's
    /// branch contains the merged commit, or the key's branch cannot move to
    /// it.
    #[serde(rename_all = "camelCase")]
    Merged {
        #[ts(as = "String")]
        revision: RevisionId,
    },
    /// The local key merged this revision, and the patch waits for other
    /// delegates.
    #[serde(rename_all = "camelCase")]
    MergedByMe {
        #[ts(as = "String")]
        revision: RevisionId,
    },
    /// The local key's branch contains the revision, and the patch has no
    /// merge by it. Merging records one and moves no branch.
    #[serde(rename_all = "camelCase")]
    AlreadyInBranch {
        #[ts(as = "String")]
        onto: git::Oid,
    },
    /// The local key's branch can move to the revision by fast-forward.
    #[serde(rename_all = "camelCase")]
    FastForward {
        /// The tip of the target branch.
        #[ts(as = "String")]
        onto: git::Oid,
    },
    /// The revision is not based on the tip of the target branch. Whether
    /// it can be rebased was not checked.
    #[serde(rename_all = "camelCase")]
    NeedsRebase {
        /// The tip of the target branch.
        #[ts(as = "String")]
        onto: git::Oid,
    },
    /// The revision is not based on the tip of the target branch, and its
    /// commits can be picked onto the tip without merging any content.
    #[serde(rename_all = "camelCase")]
    RebaseClean {
        /// The tip of the target branch.
        #[ts(as = "String")]
        onto: git::Oid,
        /// The number of commits the rebased revision would have.
        commits: usize,
    },
    /// The revision is not based on the tip of the target branch, and both
    /// changed `paths`, or paths that can affect each other.
    #[serde(rename_all = "camelCase")]
    Overlaps { paths: Vec<String> },
    #[serde(rename_all = "camelCase")]
    Unsupported { reason: Unsupported },
}

/// Why the target branch has no tip to merge onto.
#[derive(Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export)]
#[ts(export_to = "cob/patch/")]
pub enum NotAgreed {
    /// The heads of the delegates diverge.
    Forked,
    /// Fewer delegates than the threshold have the branch in storage.
    NoQuorum { known: usize, threshold: usize },
    /// The local key's branch has commits that the tip lacks.
    Strayed,
}

/// Why the app cannot merge a revision.
#[derive(Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[ts(export_to = "cob/patch/")]
pub enum Unsupported {
    /// The patch is archived.
    Archived,
    /// The head of the revision is not in storage.
    MissingCommits,
    /// The revision is not based on the tip of the target branch and has
    /// merge commits.
    MergeCommits,
    /// The revision and the target branch have no commit in common.
    Unrelated,
    /// The target branch has the changes of the revision, and the local
    /// key's branch cannot move to the revision's head by fast-forward.
    AlreadyInTarget,
}

/// A merge status with what it was computed from.
pub(crate) struct Assessment {
    pub(crate) status: MergeStatus,
    /// The branch the patch targets.
    pub(crate) target: git::fmt::Qualified<'static>,
    /// The head of the local key's target branch.
    pub(crate) mine: Option<git::raw::Oid>,
    /// The commit that a quorum of the delegates has.
    pub(crate) quorum: Option<git::raw::Oid>,
    /// See [`MergeState::cosign`].
    pub(crate) cosign: bool,
}

impl Assessment {
    /// The commit before which the local key's branch holds nothing new: its
    /// own head, or the canonical value for a key without a branch.
    pub(crate) fn old(&self) -> Option<git::raw::Oid> {
        self.mine.or(self.quorum)
    }
}

/// What `me` can do to merge `revision` of `patch`. A revision that is not
/// based on the tip of the target branch is `NeedsRebase` unless `rebase` is
/// set, which runs the costlier [`rebase::dry_run`] to tell whether it can
/// be rebased.
pub(crate) fn assess(
    repo: &Repository,
    doc: &Doc,
    patch: &Patch,
    revision: &Revision,
    me: &PublicKey,
    aliases: &impl AliasStore,
    rebase: bool,
) -> Result<Assessment, crate::error::Error> {
    let raw = &repo.backend;
    let target = patch
        .merge_target_branch(doc)
        .map_err(patch::Error::from)?
        .to_owned();
    let settle = |status| {
        Ok(Assessment {
            status,
            target: target.clone(),
            mine: None,
            quorum: None,
            cosign: false,
        })
    };

    let crefs = doc.canonical_refs().map_err(RepositoryError::from)?;
    let allowed = crefs
        .rules()
        .matches(&target)
        .next()
        .is_some_and(|(_, rule)| rule.allowed().contains(&Did::from(*me)));
    if !allowed {
        return settle(MergeStatus::NotAllowed);
    }
    let contains = |descendant, ancestor| branch::contains(raw, descendant, ancestor);
    let mine = branch::commit_at(raw, target.with_namespace(me.into()).as_str())?;
    // Radicle 0.25.1 counts merges against the threshold of the identity,
    // which can be lower than that of the rule. Until the canonical branch
    // contains the merged commit, a delegate whose branch lacks it can still
    // move to it and record a merge of their own.
    let merged = match patch.state() {
        patch::State::Merged {
            revision: merged,
            commit,
        } => {
            let commit = git::raw::Oid::from(*commit);
            let present = match raw.find_commit(commit) {
                Ok(_) => true,
                Err(e) if e.code() == git::raw::ErrorCode::NotFound => false,
                Err(e) => return Err(e.into()),
            };
            let in_branch = |branch: Option<git::raw::Oid>| match branch {
                Some(branch) if present => contains(branch, commit),
                _ => Ok(false),
            };
            if !present
                || *merged != revision.id()
                || in_branch(mine)?
                || in_branch(branch::commit_at(raw, target.as_str())?)?
            {
                return settle(MergeStatus::Merged { revision: *merged });
            }
            Some(*merged)
        }
        _ => None,
    };
    // A later merge replaces an earlier one of the same key, so a key that
    // merged another revision can merge this one instead, e.g. to add up
    // with the merges of the other delegates.
    if let Some((_, merge)) = patch.merges().find(|(actor, _)| *actor == me)
        && merge.revision == revision.id()
    {
        return settle(MergeStatus::MergedByMe {
            revision: merge.revision,
        });
    }
    if patch.is_archived() {
        return settle(MergeStatus::Unsupported {
            reason: Unsupported::Archived,
        });
    }
    // The rule of the target allows the local key, so the branch has one.
    let Some(state) = branch::state(repo, doc, &target, aliases)? else {
        return settle(MergeStatus::TargetNotAgreed {
            reason: NotAgreed::NoQuorum {
                known: 0,
                threshold: 0,
            },
        });
    };
    let (tip, quorum) = match state.agreement {
        Agreement::Agreed { tip } => (tip, Some(tip)),
        Agreement::Pending { quorum, tip, .. } => (tip, quorum),
        Agreement::Forked { .. } => {
            return settle(MergeStatus::TargetNotAgreed {
                reason: NotAgreed::Forked,
            });
        }
        Agreement::NoQuorum { known } => {
            return settle(MergeStatus::TargetNotAgreed {
                reason: NotAgreed::NoQuorum {
                    known,
                    threshold: state.threshold,
                },
            });
        }
    };
    let tip = git::raw::Oid::from(tip);
    let quorum = quorum.map(git::raw::Oid::from);
    let head = git::raw::Oid::from(revision.head());
    if let Err(e) = raw.find_commit(head) {
        if e.code() == git::raw::ErrorCode::NotFound {
            return settle(MergeStatus::Unsupported {
                reason: Unsupported::MissingCommits,
            });
        }
        return Err(e.into());
    }

    let in_mine = match mine {
        Some(mine) => contains(mine, head)?,
        None => false,
    };
    let strayed = match mine {
        Some(mine) => !contains(tip, mine)?,
        None => false,
    };
    let status = if in_mine {
        MergeStatus::AlreadyInBranch { onto: tip.into() }
    } else if strayed {
        MergeStatus::TargetNotAgreed {
            reason: NotAgreed::Strayed,
        }
    } else {
        // `tip` contains the head of every delegate that has not strayed. If
        // the local key's branch moves, from behind, to a head that `tip`
        // contains or that contains `tip`, one head still contains them all.
        let on_line = contains(head, tip)? || contains(tip, head)?;
        let forward = match mine {
            Some(mine) => contains(head, mine)?,
            None => true,
        };
        if on_line && forward {
            MergeStatus::FastForward { onto: tip.into() }
        } else if on_line {
            MergeStatus::Unsupported {
                reason: Unsupported::AlreadyInTarget,
            }
        } else if !rebase {
            MergeStatus::NeedsRebase { onto: tip.into() }
        } else {
            match rebase::dry_run(repo, tip, head)? {
                rebase::Outcome::Clean { commits, .. } => MergeStatus::RebaseClean {
                    onto: tip.into(),
                    commits,
                },
                rebase::Outcome::Overlaps { paths } => MergeStatus::Overlaps { paths },
                rebase::Outcome::MergeCommits => MergeStatus::Unsupported {
                    reason: Unsupported::MergeCommits,
                },
                rebase::Outcome::Unrelated => MergeStatus::Unsupported {
                    reason: Unsupported::Unrelated,
                },
                rebase::Outcome::Empty => MergeStatus::Unsupported {
                    reason: Unsupported::AlreadyInTarget,
                },
            }
        }
    };

    // A merged patch is not rebased.
    let status = match (merged, status) {
        (
            Some(_),
            status @ (MergeStatus::FastForward { .. } | MergeStatus::TargetNotAgreed { .. }),
        )
        | (None, status) => status,
        (Some(revision), _) => MergeStatus::Merged { revision },
    };

    Ok(Assessment {
        cosign: merged.is_some() && matches!(status, MergeStatus::FastForward { .. }),
        status,
        target,
        mine,
        quorum,
    })
}

/// A revision whose head a move of the target branch brought in.
pub(crate) struct Included {
    pub(crate) patch: PatchId,
    pub(crate) revision: RevisionId,
    pub(crate) head: git::Oid,
}

/// The revision of `patch` that a move over `commits` merged, if any: the
/// one whose head is nearest the new tip, and among those the latest.
/// `commits` has children before parents.
pub(crate) fn included(id: PatchId, patch: &Patch, commits: &[git::raw::Oid]) -> Option<Included> {
    let revisions = patch
        .revisions()
        .rev()
        .map(|(id, revision)| (id, revision.head()))
        .collect::<Vec<_>>();

    commits.iter().find_map(|commit| {
        revisions
            .iter()
            .find(|(_, head)| git::raw::Oid::from(*head) == *commit)
            .map(|(revision, head)| Included {
                patch: id,
                revision: *revision,
                head: *head,
            })
    })
}

/// The local key's reference to a patch as it was before a write: every
/// change the key writes to the patch moves it.
pub(crate) struct PatchRef {
    name: String,
    before: Option<git::raw::Oid>,
}

impl PatchRef {
    pub(crate) fn read(
        repo: &Repository,
        me: &PublicKey,
        id: &PatchId,
    ) -> Result<Self, git::raw::Error> {
        let name = git::refs::storage::cob_with_namespace(me, &patch::TYPENAME, id)
            .as_str()
            .to_owned();
        let before = branch::ref_at(&repo.backend, &name)?;

        Ok(Self { name, before })
    }

    /// Whether the key wrote nothing to the patch since; a failed lookup
    /// counts as a write.
    pub(crate) fn unwritten(&self, repo: &Repository) -> bool {
        matches!(branch::ref_at(&repo.backend, &self.name), Ok(now) if now == self.before)
    }
}

/// A move of a reference of the local key, which can be undone.
pub(crate) struct Moved {
    name: String,
    new: git::raw::Oid,
    old: Option<git::raw::Oid>,
}

impl Moved {
    /// Moves `name` to `new`, only from `old`, or only if there is no such
    /// reference for `None`. `Stale` otherwise.
    pub(crate) fn new(
        repo: &Repository,
        name: &str,
        new: git::raw::Oid,
        old: Option<git::raw::Oid>,
        message: &str,
    ) -> Result<Self, crate::error::Error> {
        let expected = old.unwrap_or(git::raw::Oid::ZERO_SHA1);
        repo.backend
            .reference_matching(name, new, true, expected, message)
            .map_err(|e| match e.code() {
                git::raw::ErrorCode::Modified => crate::error::Error::from(Error::Stale),
                _ => e.into(),
            })?;

        Ok(Self {
            name: name.to_owned(),
            new,
            old,
        })
    }

    /// Puts the reference back to where it was, or removes it if there was
    /// none, and signs the refs again. A reference that no longer points to
    /// where it moved stays as it is. A failure is logged.
    pub(crate) fn undo(&self, repo: &Repository, signer: &impl radicle::crypto::Signer) {
        let Self { name, new, old } = self;
        let restored = match old {
            Some(old) => repo
                .backend
                .reference_matching(name, *old, true, *new, "desktop: undo")
                .map(|_| ()),
            // libgit2 deletes a reference only if it still has the value that
            // was looked up.
            None => repo.backend.find_reference(name).and_then(|mut reference| {
                if reference.target() == Some(*new) {
                    reference.delete()
                } else {
                    Err(git::raw::Error::new(
                        git::raw::ErrorCode::Modified,
                        git::raw::ErrorClass::Reference,
                        "the reference changed",
                    ))
                }
            }),
        };
        if let Err(e) = restored {
            log::error!("Not able to put '{name}' back in {}: {e}", repo.id);
        }
        if let Err(e) = repo.sign_refs(signer) {
            log::error!("Not able to sign the refs of {}: {e}", repo.id);
        }
    }
}

/// Records on a patch that the local key merged one of its revisions, and
/// removes the key's branch for the patch. `NotRecorded` if the patch does
/// not hold the merge afterwards: it drops, without an error, a `Merge`
/// whose commit the author's target branch does not contain. The key's
/// branch for the patch is gone by then, since the value `merge` returns
/// borrows the patch until its cleanup.
pub(crate) fn record_merge<G: radicle::crypto::Signer>(
    patches: &mut radicle::cob::patch::Cache<
        '_,
        Repository,
        radicle::cob::store::access::WriteAs<'_, G>,
        radicle::cob::cache::StoreWriter,
    >,
    repo: &Repository,
    signer: &G,
    merged: &Included,
) -> Result<(), crate::error::Error> {
    let mut patch = patches.get_mut(&merged.patch)?;
    if let Err(e) = patch
        .merge(merged.revision, merged.head)?
        .cleanup(&repo.backend, signer)
    {
        log::warn!(
            "Not able to clean up after merging patch {}: {e}",
            merged.patch
        );
    }
    let recorded = patch
        .merges()
        .any(|(actor, merge)| actor == signer.public_key() && merge.revision == merged.revision);
    if !recorded {
        return Err(Error::NotRecorded(merged.revision).into());
    }

    Ok(())
}

/// Records a merge on every open or draft patch on `target`, apart from
/// `except`, that has a revision head among `commits`: those a move of the
/// local key's branch brought in, children before parents. A failure is
/// logged.
pub(crate) fn record_included<G: radicle::crypto::Signer>(
    patches: &mut radicle::cob::patch::Cache<
        '_,
        Repository,
        radicle::cob::store::access::WriteAs<'_, G>,
        radicle::cob::cache::StoreWriter,
    >,
    repo: &Repository,
    doc: &Doc,
    signer: &G,
    target: &git::fmt::Qualified,
    commits: &[git::raw::Oid],
    except: Option<PatchId>,
) {
    let included = || -> Result<Vec<Included>, crate::error::Error> {
        let included = patches
            .opened()?
            .chain(patches.drafted()?)
            .filter_map(|patch| patch.ok())
            .filter_map(|loaded| Some((loaded.id, loaded.object?)))
            .filter(|(other, _)| Some(*other) != except)
            .filter(|(other, patch)| {
                patch.is_targeted_by(doc, target).unwrap_or_else(|e| {
                    log::warn!("Not able to resolve the target of patch {other}: {e}");
                    false
                })
            })
            .filter_map(|(other, patch)| included(other, &patch, commits))
            .collect();
        Ok(included)
    };
    let included = included().unwrap_or_else(|e| {
        log::warn!("Not able to find the patches that a move of '{target}' brought in: {e}");
        Vec::new()
    });

    for merged in included {
        if let Err(e) = record_merge(patches, repo, signer, &merged) {
            log::warn!(
                "Not able to record the merge of patch {}: {e}",
                merged.patch
            );
        }
    }
}

/// Points the canonical reference `target` at the commit its delegates
/// agree on, unless something else moved it meanwhile twice in a row. A
/// branch without a quorum keeps its value.
pub(crate) fn set_canonical(
    repo: &Repository,
    doc: &Doc,
    target: &git::fmt::Qualified,
) -> Result<(), crate::error::Error> {
    const LOG_MESSAGE: &str = "set-canonical-reference from merge (radicle-desktop)";

    let raw = &repo.backend;
    let crefs = doc.canonical_refs().map_err(RepositoryError::from)?;

    for _ in 0..2 {
        let stored = branch::ref_at(raw, target.as_str())?;
        let Some(canonical) = crefs.rules().canonical(target.clone(), raw) else {
            return Ok(());
        };
        let quorum = canonical
            .find_objects()
            .map_err(branch::Error::from)?
            .quorum();
        let oid = match quorum {
            Ok(quorum) => git::raw::Oid::from(quorum.object.id()),
            Err(
                e @ (QuorumError::NoCandidates { .. }
                | QuorumError::DivergingCommits { .. }
                | QuorumError::DivergingTags { .. }
                | QuorumError::DifferentTypes { .. }),
            ) => {
                log::warn!("The canonical reference '{target}' stays as it is: {e}.");
                return Ok(());
            }
            Err(e) => return Err(branch::Error::from(e).into()),
        };
        if stored == Some(oid) {
            return Ok(());
        }
        let expected = stored.unwrap_or(git::raw::Oid::ZERO_SHA1);
        match raw.reference_matching(target.as_str(), oid, true, expected, LOG_MESSAGE) {
            Ok(_) => return Ok(()),
            Err(e) if e.code() == git::raw::ErrorCode::Modified => continue,
            Err(e) => return Err(e.into()),
        }
    }
    log::warn!("The canonical reference '{target}' changed while it was updated.");

    Ok(())
}

#[cfg(test)]
mod tests;
