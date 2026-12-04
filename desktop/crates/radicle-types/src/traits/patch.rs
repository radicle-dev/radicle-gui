use std::collections::BTreeSet;

use radicle::cob::Title;
use radicle::cob::patch::{PatchId, RevisionId};
use radicle::crypto::PublicKey;
use radicle::node::Handle;
use radicle::patch::cache::Patches as _;
use radicle::storage::{ReadRepository as _, ReadStorage, SignRepository as _};
use radicle::{Node, cob, git, identity};

use crate::adopt;
use crate::adopt::{AdoptPatch, AdoptState, AdoptStatus};
use crate::branch;
use crate::cobs;
use crate::domain::patch::models;
use crate::error::Error;
use crate::merge;
use crate::merge::{MergeState, MergeStatus, NotAgreed};
use crate::rebase;
use crate::traits::Profile;

pub trait Patches: Profile {
    fn get_patch(
        &self,
        rid: identity::RepoId,
        id: git::Oid,
    ) -> Result<Option<models::patch::Patch>, Error> {
        let profile = self.profile();
        let repo = profile.storage.repository(rid)?;
        let patches = profile.patches(&repo)?;
        let patch = patches.get(&id.into())?;
        let aliases = &profile.aliases();
        let doc = repo.identity_doc()?;
        let patches =
            patch.map(|patch| models::patch::Patch::new(id.into(), &patch, &doc, aliases));

        Ok::<_, Error>(patches)
    }

    fn revisions_by_patch(
        &self,
        rid: identity::RepoId,
        id: git::Oid,
    ) -> Result<Option<Vec<models::patch::Revision>>, Error> {
        let profile = self.profile();
        let repo = profile.storage.repository(rid)?;
        let patches = profile.patches(&repo)?;
        let revisions = patches.get(&id.into())?.map(|patch| {
            let aliases = &profile.aliases();

            patch
                .revisions()
                .map(|(_, r)| models::patch::Revision::new(r.clone(), aliases))
                .collect::<Vec<_>>()
        });

        Ok::<_, Error>(revisions)
    }

    /// What the local key can do to merge `revision` of the patch `id`, or
    /// its newest revision without one. The newest revision is the last in
    /// the patch's timeline, whoever wrote it. A revision that is not based
    /// on the tip of the target branch is `NeedsRebase`; with `rebase` set, a
    /// dry run of the rebase tells whether the app can rebase it, which costs
    /// a cherry-pick per commit. Writes no reference and no object.
    /// `PatchNotFound`, `RevisionNotFound`.
    fn patch_merge_status(
        &self,
        rid: identity::RepoId,
        id: git::Oid,
        revision: Option<RevisionId>,
        rebase: bool,
    ) -> Result<MergeState, Error> {
        let profile = self.profile();
        let repo = profile.storage.repository(rid)?;
        let patches = profile.patches(&repo)?;
        let id = PatchId::from(id);
        let patch = patches.get(&id)?.ok_or(merge::Error::PatchNotFound(id))?;
        let (revision, found) = match revision {
            Some(revision) => (
                revision,
                patch
                    .revision(&revision)
                    .ok_or(merge::Error::RevisionNotFound(revision))?,
            ),
            None => patch
                .revisions()
                .next_back()
                .ok_or(merge::Error::PatchNotFound(id))?,
        };
        let doc = repo.identity_doc()?;
        let assessed = merge::assess(
            &repo,
            &doc,
            &patch,
            found,
            &profile.public_key,
            &profile.aliases(),
            rebase,
        )?;
        let merges = merge::merges(
            &repo,
            &doc,
            &patch,
            &assessed.target,
            &profile.public_key,
            &profile.aliases(),
        )?;
        // The local key can merge this revision in place of another that
        // it merged, by moving its branch to the head of this one.
        let raw = &repo.backend;
        let own = patch
            .merges()
            .find(|(actor, _)| **actor == profile.public_key)
            .filter(|(_, merge)| merge.revision != revision)
            .and_then(|(_, merge)| patch.revision(&merge.revision));
        let mine = branch::commit_at(
            raw,
            assessed
                .target
                .with_namespace((&profile.public_key).into())
                .as_str(),
        )?;
        let resettable = match (own, mine) {
            (Some(own), Some(mine)) => merge::can_reset(raw, own, mine, found.head().into())?,
            _ => false,
        };
        let target = assessed.target.as_str();

        Ok(MergeState {
            revision,
            target: target
                .strip_prefix("refs/heads/")
                .unwrap_or(target)
                .to_owned(),
            cosign: assessed.cosign,
            resettable,
            merges,
            status: assessed.status,
        })
    }

    /// What the local key can do about the head of `delegate` on the
    /// canonical branch `branch`, a name under `refs/heads`, and the patch on
    /// that branch whose revision head is nearest that head, among the
    /// commits past those a quorum has, if `with_patch`: finding it reads
    /// every patch. Writes nothing.
    fn adopt_status(
        &self,
        rid: identity::RepoId,
        branch: String,
        delegate: PublicKey,
        with_patch: bool,
    ) -> Result<AdoptState, Error> {
        let profile = self.profile();
        let repo = profile.storage.repository(rid)?;
        let doc = repo.identity_doc()?;
        let target = branch_name(branch)?;
        let assessed = adopt::assess(&repo, &doc, &target, &delegate, &profile.public_key)?;
        let Some(head) = assessed.head.filter(|_| with_patch) else {
            return Ok(AdoptState {
                patch: None,
                status: assessed.status,
            });
        };
        let commits = adopt::patch_range(&repo.backend, assessed.quorum, head)?;
        let patches = profile.patches(&repo)?;
        let patch = patches
            .opened()?
            .chain(patches.drafted()?)
            .chain(patches.merged()?)
            .filter_map(|patch| patch.ok())
            .filter(|(_, patch)| patch.is_targeted_by(&doc, &target).unwrap_or(false))
            .filter_map(|(id, patch)| {
                let included = merge::included(id, &patch, &commits)?;
                let head = git::raw::Oid::from(included.head);
                let nearness = commits.iter().position(|commit| *commit == head)?;
                Some((nearness, id, patch))
            })
            .min_by_key(|(nearness, _, _)| *nearness)
            .map(|(_, id, patch)| AdoptPatch {
                id,
                title: patch.title().to_owned(),
            });

        Ok(AdoptState {
            patch,
            status: assessed.status,
        })
    }
}

/// The branch `refs/heads/<name>`; `InvalidName` if `name` is no reference
/// name.
fn branch_name(name: String) -> Result<git::fmt::Qualified<'static>, Error> {
    let name = git::fmt::RefString::try_from(name.as_str())
        .map_err(|_| branch::Error::InvalidName(name.clone()))?;

    Ok(git::refs::branch(&name).to_owned())
}

pub trait PatchesMut: Profile {
    fn rebuild_patch_cache(
        &self,
        rid: identity::RepoId,
        on_event: impl Fn(cobs::CacheEvent) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let profile = self.profile();
        let repo = profile.storage.repository(rid)?;
        let signer = profile.signer()?;
        let mut patches = profile.patches_mut(&repo, &signer)?;
        on_event(cobs::CacheEvent::Started { rid })?;
        patches.write_all(|result, progress| {
            match result {
                Ok((id, _)) => {
                    if on_event(cobs::CacheEvent::Progress {
                        rid,
                        oid: **id,
                        current: progress.current(),
                        total: progress.total(),
                    })
                    .is_err()
                    {
                        log::error!("Failed to send progress");
                    }
                }
                Err(err) => log::warn!("Failed to retrieve patch: {err}"),
            };
            std::ops::ControlFlow::Continue(())
        })?;
        on_event(cobs::CacheEvent::Finished { rid })?;

        Ok(())
    }

    /// Publish a review of a revision, together with its code comments.
    fn create_patch_review(
        &self,
        args: models::patch::CreateReviewArgs,
        opts: cobs::CobOptions,
    ) -> Result<cob::patch::ReviewId, Error> {
        let profile = self.profile();
        let mut node = Node::new(profile.home().socket_from_env());
        let repo = profile.storage.repository(args.rid)?;
        let signer = profile.signer()?;
        let mut patches = profile.patches_mut(&repo, &signer)?;
        let patch_id = match patches.find_by_revision(&args.revision)? {
            Some(found) => found.id,
            None => return Err(cob::patch::Error::RevisionNotFound(args.revision).into()),
        };
        let mut patch = patches.get_mut(&patch_id)?;
        // The protocol keeps one review per author per revision: a second
        // `Review` action is written to the object and then dropped on apply,
        // leaving a review id that resolves to nothing. Publishing through it
        // would either fail on the first comment or, for a review with none,
        // report success while storing nothing at all.
        if patch
            .revision(&args.revision)
            .is_some_and(|rev| rev.review_by(&profile.public_key).is_some())
        {
            return Err(Error::ReviewExists);
        }
        let review_id = patch.review(
            args.revision,
            args.verdict.map(Into::into),
            args.summary,
            args.labels,
        )?;

        // The review is written by now, so it is announced even if a comment
        // fails: a retry can't add the missing comments, as it would hit the
        // check above.
        let comments = args.comments.into_iter().try_for_each(|comment| {
            patch
                .review_comment(
                    review_id,
                    comment.body,
                    comment.location.map(Into::into),
                    None,
                    vec![],
                )
                .map(|_| ())
        });

        if opts.announce()
            && let Err(e) = node.announce_refs_for(args.rid, [profile.public_key])
        {
            log::error!("Not able to announce changes: {}", e)
        }

        comments?;
        Ok(review_id)
    }

    fn edit_patch(
        &self,
        rid: identity::RepoId,
        cob_id: git::Oid,
        action: models::patch::Action,
        opts: cobs::CobOptions,
    ) -> Result<models::patch::Patch, Error> {
        let profile = self.profile();
        let mut node = Node::new(profile.home().socket_from_env());
        let repo = profile.storage.repository(rid)?;
        let signer = profile.signer()?;
        let aliases = profile.aliases();
        let mut patches = profile.patches_mut(&repo, &signer)?;
        let mut patch = patches.get_mut(&cob_id.into())?;

        match action {
            models::patch::Action::RevisionEdit {
                revision,
                description,
                embeds,
            } => {
                patch.edit_revision(
                    revision,
                    description,
                    embeds.into_iter().map(Into::into).collect::<Vec<_>>(),
                )?;
            }
            models::patch::Action::RevisionCommentRedact { revision, comment } => {
                patch.comment_redact(revision, comment)?;
            }
            models::patch::Action::ReviewCommentRedact { review, comment } => {
                patch.redact_review_comment(review, comment)?;
            }
            models::patch::Action::ReviewCommentReact {
                review,
                comment,
                reaction,
                active,
            } => {
                patch.react_review_comment(review, comment, reaction, active)?;
            }
            models::patch::Action::ReviewCommentResolve { review, comment } => {
                patch.resolve_review_comment(review, comment)?;
            }
            models::patch::Action::ReviewCommentUnresolve { review, comment } => {
                patch.unresolve_review_comment(review, comment)?;
            }
            models::patch::Action::Edit { title, target: _ } => {
                // Honouring the client's target would retarget a patch
                // opened against a non-default branch; `rad patch edit`
                // carries it forward too.
                let target = patch.target().clone();
                patch.edit(Title::try_from(title)?, target)?;
            }
            models::patch::Action::ReviewEdit {
                review,
                summary,
                verdict,
                labels,
                embeds,
            } => {
                patch.review_edit(
                    review,
                    verdict.map(|v| v.into()),
                    summary.unwrap_or_default(),
                    labels,
                    embeds
                        .unwrap_or_default()
                        .into_iter()
                        .map(Into::into)
                        .collect::<Vec<_>>(),
                )?;
            }
            models::patch::Action::ReviewReact {
                review,
                reaction,
                active,
            } => {
                patch.review_react(review, reaction, active)?;
            }
            models::patch::Action::Review {
                revision,
                summary,
                verdict,
                labels,
            } => {
                patch.review(revision, verdict.map(|v| v.into()), summary, labels)?;
            }
            models::patch::Action::ReviewRedact { review } => {
                patch.redact_review(review)?;
            }
            models::patch::Action::ReviewComment {
                review,
                body,
                location,
                reply_to,
                embeds,
            } => {
                patch.review_comment(
                    review,
                    body,
                    location.map(|l| l.into()),
                    reply_to,
                    embeds.into_iter().map(Into::into).collect::<Vec<_>>(),
                )?;
            }
            models::patch::Action::ReviewCommentEdit {
                review,
                comment,
                body,
                embeds,
            } => {
                patch.edit_review_comment(
                    review,
                    comment,
                    body,
                    embeds.into_iter().map(Into::into).collect::<Vec<_>>(),
                )?;
            }
            models::patch::Action::Lifecycle { state } => {
                patch.lifecycle(state)?;
            }
            models::patch::Action::Assign { assignees } => {
                patch.assign(assignees.iter().map(|a| *a.did()).collect::<BTreeSet<_>>())?;
            }
            models::patch::Action::Label { labels } => {
                patch.label(labels)?;
            }
            models::patch::Action::RevisionReact {
                revision,
                reaction,
                location,
                active,
            } => {
                patch.react(revision, reaction, location.map(|l| l.into()), active)?;
            }
            models::patch::Action::RevisionComment {
                revision,
                location,
                body,
                reply_to,
                embeds,
            } => {
                patch.comment(
                    revision,
                    body,
                    reply_to,
                    location.map(|l| l.into()),
                    embeds.into_iter().map(Into::into).collect::<Vec<_>>(),
                )?;
            }
            models::patch::Action::RevisionCommentEdit {
                revision,
                comment,
                body,
                embeds,
            } => {
                patch.comment_edit(
                    revision,
                    comment,
                    body,
                    embeds.into_iter().map(Into::into).collect::<Vec<_>>(),
                )?;
            }
            models::patch::Action::RevisionCommentReact {
                revision,
                comment,
                reaction,
                active,
            } => {
                patch.comment_react(revision, comment, reaction, active)?;
            }
            models::patch::Action::RevisionRedact { revision } => {
                patch.redact(revision)?;
            }
            models::patch::Action::Merge { .. } => {
                unimplemented!("We don't support merging of patches through the desktop")
            }
            models::patch::Action::Revision { .. } => {
                unimplemented!("We don't support creating new revisions through the desktop")
            }
        }

        if opts.announce()
            && let Err(e) = node.announce_refs_for(rid, [profile.public_key])
        {
            log::error!("Not able to announce changes: {}", e)
        }

        let doc = repo.identity_doc()?;

        Ok::<_, Error>(models::patch::Patch::new(
            *patch.id(),
            &patch,
            &doc,
            &aliases,
        ))
    }

    /// Merges `revision` of the patch `cob_id` into its target branch: the
    /// local key's branch moves to the revision's head by fast-forward,
    /// unless it contains the head already, and the patch records the
    /// merge. Every other open patch on that branch whose revision head
    /// the move brings in records a merge too, as a push through
    /// `git-remote-rad` does. `onto` is the tip of the target branch that
    /// the caller saw. `Stale` if the tip is another by now, or the
    /// revision can no longer be merged this way; nothing is written
    /// then. A branch that moved goes back if the merge could not be
    /// written to the patch, unless something else moved it meanwhile.
    fn merge_patch(
        &self,
        rid: identity::RepoId,
        cob_id: git::Oid,
        revision: RevisionId,
        onto: git::Oid,
        opts: cobs::CobOptions,
    ) -> Result<(), Error> {
        let profile = self.profile();
        let repo = profile.storage.repository(rid)?;
        let signer = profile.signer()?;
        let me = profile.public_key;
        let doc = repo.identity_doc()?;
        let mut patches = profile.patches_mut(&repo, &signer)?;
        let id = PatchId::from(cob_id);
        let patch = patches.get(&id)?.ok_or(merge::Error::PatchNotFound(id))?;
        let found = patch
            .revision(&revision)
            .ok_or(merge::Error::RevisionNotFound(revision))?;
        let head = found.head();
        let assessed = merge::assess(&repo, &doc, &patch, found, &me, &profile.aliases(), false)?;
        let moves = match assessed.status {
            MergeStatus::FastForward { onto: tip, .. } if tip == onto => true,
            MergeStatus::AlreadyInBranch { onto: tip } if tip == onto => false,
            _ => return Err(merge::Error::Stale.into()),
        };
        let branch = assessed.target.with_namespace((&me).into());

        // The patch applies a `Merge` only if the author's own branch
        // contains the commit, so the branch moves first. It moves only
        // from the head that was assessed.
        let moved = if moves {
            Some(merge::Moved::new(
                &repo,
                branch.as_str(),
                head.into(),
                assessed.mine,
                "desktop: merge patch",
            )?)
        } else {
            None
        };

        let merged = merge::Included {
            patch: id,
            revision,
            head,
        };
        let written = merge::PatchRef::read(&repo, &me, &id)?;
        if let Err(e) = merge::record_merge(&mut patches, &repo, &signer, &merged) {
            // A `Merge` that was written holds only while the branch
            // contains its commit, so the branch stays then.
            if let Some(moved) = &moved
                && written.unwritten(&repo)
            {
                moved.undo(&repo, &signer);
            }
            return Err(e);
        }

        // The move may have brought in the heads of other patches. A failure
        // to record one of them leaves the merge above in place.
        if moved.is_some()
            && let Some(old) = assessed.old()
        {
            match branch::commits_between(&repo.backend, old, head.into()) {
                Ok(commits) => merge::record_included(
                    &mut patches,
                    &repo,
                    &doc,
                    &signer,
                    &assessed.target,
                    &commits,
                    Some(id),
                ),
                Err(e) => {
                    log::warn!("Not able to list the commits that merging {id} brought in: {e}")
                }
            }
        }

        let canonical = merge::set_canonical(&repo, &doc, &assessed.target);

        opts.announce_refs(&profile, rid);

        canonical
    }

    /// Moves the local key's canonical branch `branch`, a name under
    /// `refs/heads`, to the head of `delegate` by fast-forward. Every open
    /// patch on that branch whose revision head the move brings in records
    /// a merge, as a push through `git-remote-rad` does. `expected_head`
    /// is the head of the delegate that the caller saw. With `reset_from`,
    /// the head of the local key's branch that the caller saw, a head that
    /// would reset the branch is adopted too, dropping the commits the head
    /// lacks. `Stale` if the delegate's head is another by now, the head is
    /// no longer `Adoptable` (or `WouldReset` from `reset_from`), or the
    /// local key's branch moved meanwhile; nothing is written then.
    fn adopt_branch(
        &self,
        rid: identity::RepoId,
        branch: String,
        delegate: PublicKey,
        expected_head: git::Oid,
        reset_from: Option<git::Oid>,
        opts: cobs::CobOptions,
    ) -> Result<(), Error> {
        let profile = self.profile();
        let repo = profile.storage.repository(rid)?;
        let signer = profile.signer()?;
        let me = profile.public_key;
        let doc = repo.identity_doc()?;
        let target = branch_name(branch)?;
        let assessed = adopt::assess(&repo, &doc, &target, &delegate, &me)?;
        let head = match assessed.status {
            AdoptStatus::Adoptable { head, .. } if head == expected_head => head,
            AdoptStatus::WouldReset { head, mine, .. }
                if head == expected_head && reset_from == Some(mine) =>
            {
                head
            }
            _ => return Err(merge::Error::Stale.into()),
        };
        let name = target.with_namespace((&me).into());

        let moved = merge::Moved::new(
            &repo,
            name.as_str(),
            head.into(),
            assessed.mine,
            "desktop: adopt branch",
        )?;
        // Without a patch to record a merge on, nothing else signs the move.
        if let Err(e) = repo.sign_refs(&signer) {
            moved.undo(&repo, &signer);
            return Err(e.into());
        }

        let mut patches = profile.patches_mut(&repo, &signer)?;
        merge::record_included(
            &mut patches,
            &repo,
            &doc,
            &signer,
            &target,
            &assessed.commits,
            None,
        );

        let canonical = merge::set_canonical(&repo, &doc, &target);

        opts.announce_refs(&profile, rid);

        canonical
    }

    /// Merges `revision` in place of the local key's merge of another
    /// revision: the local key's target branch moves to `expected_head`,
    /// dropping the commits that it lacks, and the patch records the local
    /// key's merge of `revision`. With a `delegate`, this adopts their merge
    /// of `revision`, and `expected_head` is the head of theirs that the
    /// caller saw; without one, it is the head of `revision`. `reset_from` is
    /// the head of the local key's branch that the caller saw, which has to
    /// be that of the revision it merged, so that the commits dropped stay in
    /// the patch. `Stale` if the delegate didn't merge `revision`, the head
    /// lacks it, either branch moved meanwhile, or the revision can't be
    /// merged once the branch moved; nothing is written then. `NotOwnRevision` if
    /// the local key has no merge, its branch is not at the head of the
    /// revision it merged, or the delegate's head lacks that revision's base.
    /// The branch stays moved if the merge was written.
    #[allow(clippy::too_many_arguments)]
    fn adopt_merge(
        &self,
        rid: identity::RepoId,
        cob_id: git::Oid,
        revision: RevisionId,
        delegate: Option<PublicKey>,
        expected_head: git::Oid,
        reset_from: git::Oid,
        opts: cobs::CobOptions,
    ) -> Result<(), Error> {
        let profile = self.profile();
        let repo = profile.storage.repository(rid)?;
        let me = profile.public_key;
        let doc = repo.identity_doc()?;
        let id = PatchId::from(cob_id);
        let patch = profile
            .patches(&repo)?
            .get(&id)?
            .ok_or(merge::Error::PatchNotFound(id))?;
        let found = patch
            .revision(&revision)
            .ok_or(merge::Error::RevisionNotFound(revision))?;
        let theirs = delegate.is_none_or(|delegate| {
            patch
                .merges()
                .any(|(actor, merge)| *actor == delegate && merge.revision == revision)
        });
        // Without a delegate, the branch moves to the head of the revision.
        let contains = match delegate {
            Some(_) => branch::contains(&repo.backend, expected_head.into(), found.head().into())?,
            None => expected_head == found.head(),
        };
        if !theirs || !contains {
            return Err(merge::Error::Stale.into());
        }
        let raw = &repo.backend;
        let own = patch
            .merges()
            .find(|(actor, _)| **actor == me)
            .and_then(|(_, merge)| patch.revision(&merge.revision));
        let resets = match own {
            Some(own) => merge::can_reset(raw, own, reset_from.into(), expected_head.into())?,
            None => false,
        };
        if !resets {
            return Err(merge::Error::NotOwnRevision.into());
        }
        let aliases = profile.aliases();
        let assessed = merge::assess(&repo, &doc, &patch, found, &me, &aliases, false)?;
        // Moving the branch to a head that contains the revision makes these
        // `AlreadyInBranch`; any other status stays as it is.
        match assessed.status {
            MergeStatus::AlreadyInBranch { .. }
            | MergeStatus::NeedsRebase { .. }
            | MergeStatus::TargetNotAgreed {
                reason: NotAgreed::Forked | NotAgreed::Strayed,
            } => {}
            _ => return Err(merge::Error::Stale.into()),
        }
        let target = assessed.target;
        if let Some(delegate) = delegate
            && branch::commit_at(raw, target.with_namespace((&delegate).into()).as_str())?
                != Some(expected_head.into())
        {
            return Err(merge::Error::Stale.into());
        }
        // The branch may move back, as well as sideways: the commits it drops
        // are those of the revision the local key merged.
        let signer = profile.signer()?;
        let name = target.with_namespace((&me).into());
        let moved = merge::Moved::new(
            &repo,
            name.as_str(),
            expected_head.into(),
            Some(reset_from.into()),
            "desktop: adopt merge",
        )?;
        // Another delegate can still be on another side.
        let onto = match merge::assess(&repo, &doc, &patch, found, &me, &aliases, false)?.status {
            MergeStatus::AlreadyInBranch { onto } => onto,
            _ => {
                moved.undo(&repo, &signer);
                return Err(merge::Error::Stale.into());
            }
        };
        let written = merge::PatchRef::read(&repo, &me, &id)?;
        if let Err(e) = self.merge_patch(rid, cob_id, revision, onto, opts) {
            // A `Merge` that was written holds only while the branch
            // contains its commit, so the branch stays then.
            if written.unwritten(&repo) {
                moved.undo(&repo, &signer);
            }
            return Err(e);
        }
        Ok(())
    }

    /// The new revision of the patch `cob_id` that holds the commits of
    /// `revision`, picked onto the tip of the patch's target branch. The
    /// local key's `refs/heads/patches/<cob_id>` points at its head, so that
    /// peers can fetch the commits. `onto` is the tip that the caller saw.
    /// `Stale` if the tip is another by now, or the status of the revision
    /// is no longer `RebaseClean`, or the reference moved meanwhile; no
    /// reference is written then. The reference goes back if the revision
    /// could not be written to the patch, unless something else moved it
    /// meanwhile. The new commits are not signed.
    fn rebase_patch(
        &self,
        rid: identity::RepoId,
        cob_id: git::Oid,
        revision: RevisionId,
        onto: git::Oid,
        opts: cobs::CobOptions,
    ) -> Result<RevisionId, Error> {
        let profile = self.profile();
        let repo = profile.storage.repository(rid)?;
        let signer = profile.signer()?;
        let me = profile.public_key;
        let doc = repo.identity_doc()?;
        let mut patches = profile.patches_mut(&repo, &signer)?;
        let id = PatchId::from(cob_id);
        let patch = patches.get(&id)?.ok_or(merge::Error::PatchNotFound(id))?;
        let found = patch
            .revision(&revision)
            .ok_or(merge::Error::RevisionNotFound(revision))?;
        let head = found.head();
        let assessed = merge::assess(&repo, &doc, &patch, found, &me, &profile.aliases(), true)?;
        match assessed.status {
            MergeStatus::RebaseClean { onto: tip, .. } if tip == onto => {}
            _ => return Err(merge::Error::Stale.into()),
        }
        let rebase::Outcome::Clean { head: rebased, .. } =
            rebase::rebase(&repo.backend, onto.into(), head.into())?
        else {
            return Err(merge::Error::Stale.into());
        };

        let name = git::refs::patch(&id).with_namespace((&me).into());
        let before = branch::ref_at(&repo.backend, name.as_str())?;
        let moved = merge::Moved::new(
            &repo,
            name.as_str(),
            rebased,
            before,
            "desktop: rebase patch",
        )?;

        let written = merge::PatchRef::read(&repo, &me, &id)?;
        let mut update = || -> Result<RevisionId, Error> {
            let mut patch = patches.get_mut(&id)?;
            Ok(patch.update(format!("Rebase onto {onto}"), onto, rebased)?)
        };
        let revision = match update() {
            Ok(revision) => revision,
            Err(e) => {
                // A revision that was written needs the reference, so that
                // peers can fetch its commits.
                if written.unwritten(&repo) {
                    moved.undo(&repo, &signer);
                }
                return Err(e);
            }
        };

        opts.announce_refs(&profile, rid);

        Ok(revision)
    }

    /// Remove a patch COB. Equivalent to `rad patch delete`.
    ///
    /// Only the COB ref under our own namespace is dropped. On a patch we did
    /// not author we hold no such ref, so this returns `Ok` having deleted
    /// nothing — while still evicting the cache entry, hiding the patch until
    /// the next rebuild. Callers must restrict this to our own patches.
    fn delete_patch(
        &self,
        rid: identity::RepoId,
        cob_id: git::Oid,
        opts: cobs::CobOptions,
    ) -> Result<(), Error> {
        let profile = self.profile();
        let mut node = Node::new(profile.home().socket_from_env());
        let repo = profile.storage.repository(rid)?;
        let signer = profile.signer()?;

        // Remove via the cache-backed store so the patch is dropped from both
        // the git refs and the COB cache that listings read from; otherwise the
        // deleted patch keeps showing up in the patch list.
        let mut patches = profile.patches_mut(&repo, &signer)?;
        patches.remove(&cob_id.into())?;
        drop(patches);

        if opts.announce()
            && let Err(e) = node.announce_refs_for(rid, [profile.public_key])
        {
            log::error!("Not able to announce changes: {}", e)
        }

        Ok(())
    }
}
