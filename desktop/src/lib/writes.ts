import type { Key } from "@radicle-gui/core/keys";

import { keys } from "@radicle-gui/core/keys";
import { affectedKeys, cobTypes } from "@radicle-gui/core/refUpdates";

const { issue: ISSUE, patch: PATCH } = cobTypes;
const COB_TYPES: Record<string, string> = cobTypes;

interface WriteArgs {
  rid?: unknown;
  cobId?: unknown;
  kind?: unknown;
  new?: { id?: unknown };
  args?: { rid?: unknown };
}

// Each actor write changes the local actor; creating one also adds a
// repository.
const actorWrites = [
  "update_actor_profile",
  "approve_enrollment",
  "approve_actor_revision",
  "withdraw_actor_revision",
  "reject_actor_revision",
  "remove_actor_key",
  "leave_actor",
  "cancel_leave",
  "retire_actor",
];

const releaseWrites = [
  "create_or_open_release",
  "delete_release",
  "attest_artifact",
  "redact_artifact",
  "register_artifact",
  "add_artifact_location",
  "remove_artifact_location",
  "set_artifact_metadata",
  "remove_artifact_metadata",
];

// Write commands whose effect on the cache is mapped below. Other writes change
// data the cache doesn't hold.
export const mappedWrites = [
  "create_issue",
  "edit_issue",
  "delete_issue",
  "create_issue_comment",
  "edit_patch",
  "delete_patch",
  "merge_patch",
  "adopt_branch",
  "adopt_merge",
  "rebase_patch",
  "create_patch_comment",
  "create_patch_review",
  "rebuild_issue_cache",
  "rebuild_patch_cache",
  "seed",
  "unseed",
  "clean",
  "fetch_unloadable_repo",
  "reclone_unloadable_repo",
  "fetch_cob_authors",
  "fetch_cob_health",
  "clear_notifications",
  "create_actor",
  ...actorWrites,
  ...releaseWrites,
];

// The keys a command's write affects, so that the user's own changes show
// whether or not the node announces them: it doesn't with announcing off or
// while it is stopped. Views that apply pinned state still wait
// for their own refetch.
export function writtenKeys(
  cmd: string,
  args: unknown,
  result: unknown,
): Key[] {
  const {
    rid,
    cobId,
    kind,
    new: created,
    args: nested,
  } = (args ?? {}) as WriteArgs;
  const cob = (type: string, id: unknown) =>
    typeof rid === "string" && typeof id === "string"
      ? affectedKeys({ rid, refs: [`refs/cobs/${type}/${id}`] })
      : [];

  switch (cmd) {
    case "create_issue":
      return cob(ISSUE, (result as { id?: unknown } | undefined)?.id);
    // Not the whole repository: that would also reload its jobs.
    case "fetch_cob_health":
      return typeof rid === "string"
        ? [kind === "patch" ? keys.patches(rid) : keys.issues(rid)]
        : [];
    case "fetch_cob_authors":
      return cob(COB_TYPES[String(kind)] ?? ISSUE, cobId);
    case "edit_issue":
    case "delete_issue":
      return cob(ISSUE, cobId);
    case "create_issue_comment":
      return cob(ISSUE, created?.id);
    case "edit_patch":
    case "delete_patch":
      return cob(PATCH, cobId);
    // A merge moves the user's target branch, and marks every patch as merged
    // whose revision the move brought in. So does adopting a delegate's head.
    case "merge_patch":
    case "adopt_branch":
    case "adopt_merge":
      return typeof rid === "string"
        ? [
            keys.patchDetails(rid),
            keys.patches(rid),
            keys.repoInfo(rid),
            keys.code(rid),
          ]
        : [];
    // A rebase adds a revision, and moves the user's branch for the patch.
    case "rebase_patch":
      return typeof rid === "string"
        ? [...cob(PATCH, cobId), keys.code(rid)]
        : [];
    case "create_patch_comment":
      return cob(PATCH, created?.id);
    // A review names its revision, not its patch, so every patch of the
    // repository is refetched while shown.
    case "create_patch_review":
      return typeof nested?.rid === "string"
        ? [keys.patchDetails(nested.rid), keys.patches(nested.rid)]
        : [];
    case "rebuild_issue_cache":
      return typeof rid === "string"
        ? [keys.issues(rid), keys.repoInfo(rid)]
        : [];
    case "rebuild_patch_cache":
      return typeof rid === "string"
        ? [keys.patches(rid), keys.repoInfo(rid)]
        : [];
    // The repository info says whether it is seeded, and the repository list
    // shows the seeded ones.
    case "seed":
    case "unseed":
      return typeof rid === "string" ? [keys.repoInfo(rid), keys.repos()] : [];
    // Cleaning removes other peers' refs, which can change anything shown.
    case "clean":
      return typeof rid === "string" ? [keys.repo(rid), keys.repos()] : [];
    // A repository whose identity now loads joins the repository list.
    case "fetch_unloadable_repo":
    case "reclone_unloadable_repo":
      return typeof rid === "string" ? [keys.repo(rid), keys.repos()] : [];
    case "clear_notifications":
      return [keys.notifications()];
    case "create_actor":
      return [keys.repos(), keys.actor()];
    default:
      if (actorWrites.includes(cmd)) return [keys.actor()];
      return releaseWrites.includes(cmd) && typeof rid === "string"
        ? [keys.releases(rid)]
        : [];
  }
}
