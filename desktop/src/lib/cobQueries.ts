import type { ActorInfo } from "@bindings/actor/ActorInfo";
import type { CobHealth } from "@bindings/cob/CobHealth";
import type { CobKind } from "@bindings/cob/CobKind";
import type { CobMissing } from "@bindings/cob/CobMissing";
import type { Action as IssueAction } from "@bindings/cob/issue/Action";
import type { Issue } from "@bindings/cob/issue/Issue";
import type { Operation } from "@bindings/cob/Operation";
import type { Action as PatchAction } from "@bindings/cob/patch/Action";
import type { Patch } from "@bindings/cob/patch/Patch";
import type { Revision } from "@bindings/cob/patch/Revision";
import type { ReleaseCounts } from "@bindings/cob/release/ReleaseCounts";
import type { Thread } from "@bindings/cob/thread/Thread";
import type { Identity } from "@bindings/identity/Identity";
import type { AdoptState } from "@bindings/repo/AdoptState";
import type { BranchState } from "@bindings/repo/BranchState";
import type { Job } from "@bindings/repo/Job";
import type { RepoInfo } from "@bindings/repo/RepoInfo";
import type { RepoSummary } from "@bindings/repo/RepoSummary";
import type { UnloadableRepoSummary } from "@bindings/repo/UnloadableRepoSummary";
import type { Key } from "@radicle-gui/core/keys";
import type { QueryOptions } from "@radicle-gui/ui/lib/query.svelte";

import { isJobsKey, keys } from "@radicle-gui/core/keys";
import { get } from "svelte/store";

import { HEALTH_KEY } from "@app/lib/cobHealth";
import { nodeEvents } from "@app/lib/events";
import { invoke, jobsByCommit } from "@app/lib/invoke";
import { queryClient } from "@app/lib/query";

export interface RepoList {
  repos: RepoSummary[];
  seededNotReplicated: string[];
  /** Repositories in storage whose identity doesn't load. */
  unloadable: UnloadableRepoSummary[];
}

export function repoList(scope: string): QueryOptions<RepoList> {
  return {
    queryKey: keys.repoList(scope),
    queryFn: async () => {
      const [repos, seededNotReplicated, unloadable] = await Promise.all([
        invoke<RepoSummary[]>("list_repos_summary", { show: scope }),
        invoke<string[]>("seeded_not_replicated"),
        // Listing them is extra; the repositories that load still show.
        invoke<UnloadableRepoSummary[]>("unloadable_repos").catch(error => {
          console.error(
            "Listing repositories that can't be loaded failed",
            error,
          );
          return [];
        }),
      ]);
      return { repos, seededNotReplicated, unloadable };
    },
  };
}

export function commitJobs(
  rid: string,
  commit: string,
  nodeEvents: boolean,
): QueryOptions<Job[]> {
  return {
    queryKey: keys.commitJobs(rid, commit),
    queryFn: () => jobsByCommit(rid, commit),
    staleTime: nodeEvents ? Infinity : 30_000,
  };
}

export function localActor(): QueryOptions<ActorInfo | null> {
  return {
    queryKey: keys.actor(),
    queryFn: () => invoke<ActorInfo | null>("actor"),
  };
}

export function releaseCounts(rid: string): QueryOptions<ReleaseCounts> {
  return {
    queryKey: keys.releaseCount(rid),
    queryFn: () => invoke<ReleaseCounts>("release_counts", { rid }),
  };
}

export function repoInfo(rid: string): QueryOptions<RepoInfo> {
  return {
    queryKey: keys.repoInfo(rid),
    queryFn: () => invoke<RepoInfo>("repo_by_id", { rid }),
  };
}

// The state of a canonical branch among its delegates. It sits under the
// repository's code, so a ref update to any branch refetches it.
export function branchState(
  rid: string,
  branch: string,
): QueryOptions<BranchState | null> {
  return {
    queryKey: [...keys.code(rid), "branch", branch],
    queryFn: () => invoke<BranchState | null>("branch_state", { rid, branch }),
  };
}

// What the user can do about a delegate's head of a canonical branch, and
// with `withPatch` the patch that brought it there. It sits under the
// branch's state, so the same ref updates refetch it.
export function adoptState(
  rid: string,
  branch: string,
  delegate: string,
  withPatch: boolean,
): QueryOptions<AdoptState> {
  return {
    queryKey: [
      ...keys.code(rid),
      "branch",
      branch,
      "adopt",
      delegate,
      withPatch ? "with-patch" : "without-patch",
    ],
    queryFn: () =>
      invoke<AdoptState>("adopt_status", {
        rid,
        branch,
        delegate,
        withPatch,
      }),
  };
}

export function identity(rid: string): QueryOptions<Identity> {
  return {
    queryKey: keys.identity(rid),
    queryFn: () => invoke<Identity>("identity_by_repo", { rid }),
  };
}

// `issue` is undefined once the issue is deleted.
export interface IssueDetail {
  issue: Issue | undefined;
  activity: Operation<IssueAction>[];
  threads: Thread[];
  missing: CobMissing;
}

// `checkFailed`: who is missing couldn't be checked.
export type CheckedMissing = CobMissing & { checkFailed?: true };

const nobodyMissing: CobMissing = {
  authors: [],
  toFollow: false,
  blocking: [],
  unverified: false,
  own: false,
};

function missingAuthors(
  rid: string,
  kind: CobKind,
  id: string,
): Promise<CheckedMissing> {
  return invoke<CobMissing>("cob_missing_authors", {
    rid,
    kind,
    cobId: id,
  }).catch(error => {
    console.error("Checking for missing authors failed", error);
    // What a board or release hides decides what is safe to do with it, so
    // one that can't be checked counts as unverified.
    return {
      ...nobodyMissing,
      unverified: kind === "board" || kind === "release",
      checkFailed: true,
    };
  });
}

export function issueDetail(
  rid: string,
  id: string,
): QueryOptions<IssueDetail> {
  return {
    queryKey: keys.issue(rid, id),
    queryFn: async () => {
      const issue =
        (await invoke<Issue | null>("issue_by_id", { rid, id })) ?? undefined;
      // A deleted issue has no operations left to read.
      if (!issue)
        return { issue, activity: [], threads: [], missing: nobodyMissing };
      const [activity, threads, missing] = await Promise.all([
        invoke<Operation<IssueAction>[]>("activity_by_issue", { rid, id }),
        invoke<Thread[] | null>("comment_threads_by_issue_id", { rid, id }),
        missingAuthors(rid, "issue", id),
      ]);
      return { issue, activity, threads: threads ?? [], missing };
    },
  };
}

// `patch` is undefined once the patch is deleted.
export interface PatchDetail {
  patch: Patch | undefined;
  revisions: Revision[];
  activity: Operation<PatchAction>[];
  missing: CobMissing;
}

export function patchDetail(
  rid: string,
  id: string,
): QueryOptions<PatchDetail> {
  return {
    queryKey: keys.patch(rid, id),
    queryFn: async () => {
      const patch =
        (await invoke<Patch | null>("patch_by_id", { rid, id })) ?? undefined;
      // A deleted patch has no operations left to read.
      if (!patch)
        return { patch, revisions: [], activity: [], missing: nobodyMissing };
      const [revisions, activity, missing] = await Promise.all([
        invoke<Revision[] | null>("revisions_by_patch", { rid, id }),
        invoke<Operation<PatchAction>[]>("activity_by_patch", { rid, id }),
        missingAuthors(rid, "patch", id),
      ]);
      return { patch, revisions: revisions ?? [], activity, missing };
    },
  };
}

// Route loaders load through the cache, so that the view they load starts from
// the cache's data and shares it. While the node runs, its events keep the
// cache current, so a cached entry is reused unless it was invalidated.
// Without its events, loaders always refetch.
export function load<T>(options: QueryOptions<T>): Promise<T> {
  return queryClient.fetchQuery({
    ...options,
    staleTime: get(nodeEvents) ? Infinity : 0,
  });
}

let currentRid: string | undefined;

// Entering a repository refetches its data, so that leaving it and coming back
// recovers from any event the cache missed. Job lists are left out: they only
// change through the node's events, and listing them is slow.
export function enterRepo(rid: string | undefined): void {
  if (rid === currentRid) return;
  currentRid = rid;
  if (rid !== undefined) {
    void queryClient.invalidateQueries({
      queryKey: keys.repo(rid),
      predicate: query => !isJobsKey(query.queryKey as Key),
      refetchType: "none",
    });
  }
}

export function cobHealth(rid: string, kind: CobKind): QueryOptions<CobHealth> {
  return {
    queryKey: [
      ...(kind === "patch" ? keys.patches(rid) : keys.issues(rid)),
      HEALTH_KEY,
    ],
    queryFn: () => invoke<CobHealth>("cob_health", { rid, kind }),
  };
}

export function cacheRebuilding(
  rid: string,
  kind: CobKind,
): QueryOptions<boolean> {
  return {
    queryKey: [
      ...(kind === "patch" ? keys.patches(rid) : keys.issues(rid)),
      "rebuilding",
    ],
    queryFn: () => invoke<boolean>("cache_rebuilding", { rid, kind }),
  };
}

// Boards and releases load their missing authors beside their content, under
// a key that their writes and fetches refresh.
export function cobMissing(
  rid: string,
  kind: "board" | "release",
  id: string,
): QueryOptions<CheckedMissing> {
  return {
    queryKey:
      kind === "release"
        ? [...keys.release(rid, id), "missing"]
        : [...keys.boards(rid), id, "missing"],
    queryFn: () => missingAuthors(rid, kind, id),
  };
}
