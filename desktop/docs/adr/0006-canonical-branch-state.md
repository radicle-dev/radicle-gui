# 6. Canonical branch state

Date: 2026-11-26

## Status

Proposed

## Context

A canonical branch such as `refs/heads/master` has no single writer. Each
delegate allowed by the matching canonical-refs rule moves their own branch
under `refs/namespaces/<nid>`, and every node computes the canonical value with
`quorum()` from the heads it has. When the delegates diverge, the node logs a
warning and keeps the last agreed value (`radicle-node`, `worker/fetch.rs`). The
source view then shows a stale branch with no sign that anything is wrong.

A node also cannot know that it has every delegate's latest head. Two delegates
who merge at the same time on stale views fork the branch, and only a later
fetch reveals it. Forks cannot be prevented, so they have to be visible.

## Decision

**Compute a state for each canonical branch.** For a branch, the backend reads
the rule's allowed delegates and threshold, each delegate's head, the stored
canonical value, and the delegates whose refs are missing. Only commits under
`refs/heads` are considered. The tip of a branch is the head that contains the
commit `quorum()` returns and every other head that contains it; where such
heads diverge, the tip is that commit. The result is one of:

1. Agreed: the tip has a quorum, and the stored canonical value is the tip.
2. Pending: the stored canonical value is not the tip. The tip lacks the
   threshold of delegates, or the stored value has yet to move to it.
3. Forked: the heads diverge, and no commit has a quorum because of it. Each
   side lists its tip, its delegates and its commits since the base.
4. NoQuorum: too few delegates' refs are present to decide.

Each state also lists the delegates with missing refs, since an apparent
agreement may only reflect what this node has fetched. Agreed and Pending list
the delegates who strayed: their head is not contained in the tip. A stray
delegate does not block the others, since heartwood moves the canonical value
without them.

**`quorum()` decides the canonical value; ancestry decides the rest.** Where
`quorum()` returns a commit, the branch is Agreed or Pending. Its errors cannot
tell a fork from missing data: with a threshold above one, two diverged
delegates fail with `NoCandidates`, as too few refs do. So on an error the
backend groups the heads by ancestry: two or more heads that no other contains
are Forked. One head that contains all others, such as a merge commit over the
sides of a fork, is Pending without a quorum, although the heads behind it
diverge. Delegate sets are small, so pairwise checks with `graph_descendant_of`
are cheap. The canonical value itself always comes from heartwood, never from a
re-implementation of its rules.

**Show the state in the branch selector.** A branch that is not Agreed, or has
stray delegates, gets a label next to its Canonical label, and hovering it shows
the details. Pending names the delegates ahead and how many more are needed.
Forked draws each side above the base it shares, marks the commit shown, and
links each side to its delegate's branch. NoQuorum says that the state is
unknown.

**The state gates writes.** Merging (ADR 0007) builds on the tip and is disabled
when the target branch is Forked or NoQuorum, or the user's own branch strayed.

**A delegate can adopt another's head.** A fork side, and a delegate ahead on a
pending branch, offer Adopt when the user's branch can fast-forward to that
head. Heartwood's `quorum()`, given that head for the user, says whether this
settles the branch; if it finds diverging quorums, Adopt is not offered.
Adopting moves the user's branch and then writes as a merge does (ADR 0007), or
resets it, after a confirmation listing the commits it drops. A head that a
patch brought in links to the patch instead.

## Consequences

- Forks that heartwood hides become visible, together with the uncertainty of
  the local view.
- Opening the source view costs a few ancestry checks per canonical branch.
- The app computes more than heartwood exposes. Classification beyond the
  canonical value can disagree with a future heartwood API and should move into
  heartwood once one exists.
- A reset leaves the dropped commits in the user's working copy.
