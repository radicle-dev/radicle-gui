# 7. Merging and rebasing patches

Date: 2026-11-26

## Status

Proposed

## Context

In heartwood a merge is two writes. A delegate moves their own target branch
under `refs/namespaces/<nid>` to contain the revision head, then records a
`Merge { revision, commit }` action on the patch, where `commit` is the revision
head. The action is skipped unless `commit` is reachable from the author's own
branch when the action is applied, so the branch must move first. The CLI does
this on `git push rad`: `patch_merge_all` marks an open patch as merged when one
of its revision heads is among the pushed commits `old..new`. Rebasing gives the
commits new ids, so a patch that a delegate rebases locally and pushes to the
target branch stays open. A rebase has to be published as a new revision first.

The app has no working copy, and never knows that it has the latest target
branch (ADR 0006).

## Decision

**Write to storage directly, without a checkout.** Merging and rebasing need
only object operations: ancestry checks, cherry-picks into an in-memory index,
and new commits and refs in the bare storage repository. The actor profile
editor already writes this way. A scratch clone would only help with interactive
conflict resolution, which stays in the CLI. Tracking a checkout was rejected:
the app would change working copies the user owns. Those fall behind after a
merge, which is harmless, since git rejects a push from one unless forced.

**Merge by fast-forward only.** The Merge button merges when the user's branch
can fast-forward to the revision head, and the target's tip contains that head
or is contained in it. With merge commits, two delegates under a threshold above
one would record the same `commit` while their branches diverge: a merged patch
on a forked branch. With fast-forwards, a second delegate moves to that commit.

**Any revision can be merged.** The status is computed for the revision being
viewed, by default the newest one in the timeline. `Patch::latest()` is not
used: it returns the patch author's newest revision and hides a delegate's.

**The order of writes follows the remote helper:**

1. Move the user's own target branch to the revision head, only if the branch
   still points where it was read. A branch that already contains the head does
   not move, so a retry or an older revision never rewinds it.
2. Record a `Merge` action for the revision and delete the user's
   `refs/heads/patches/<id>` with `Merged::cleanup`. Undo 1 if the action was
   not written, unless the branch moved again.
3. Do the same for every other open patch on that target whose revision head
   lies in `old..new`, as `patch_merge_all` does. A failure here is only logged.
4. Update the canonical ref with `rules.canonical()`, again only if it still
   points where it was read. No quorum is expected for a threshold above one.
5. Announce the refs.

Whether a patch is merged, and by whom, is read from `Patch::state()` and
`Patch::merges()`, never counted by the app. Published heartwood 0.25.1 and
current heartwood count merges against different thresholds.

**Rebase only where every engine agrees.** The app offers a rebase only when,
since their common ancestor, the patch and the target branch change disjoint
paths, none inside a path of the other, and neither removes a file from a
directory below the root to which the other adds one, which Git may take as a
renamed directory. No content is merged, so libgit2 and `git rebase` should
produce the same trees. The app checks each new commit: it must change its
parent in paths, modes and blobs as the original commit changed its own. The
commits are cherry-picked in memory and published as a new revision under the
user's `refs/heads/patches/<id>`, which peers need in order to fetch it. Every
other patch, including one with merge commits, is left to the CLI.

## Consequences

- Rebased commits are unsigned and lose the authors' signatures. Reviews stay on
  the earlier revision.
- Patches that overlap the target's changes need the CLI. Later,
  `git merge-tree --write-tree` could cover them where the installed git has it.
- The merge logic duplicates private code in `radicle-remote-helper` and can
  drift from it. It should eventually move into a heartwood library function.
