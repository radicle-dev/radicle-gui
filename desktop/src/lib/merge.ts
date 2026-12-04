import type { DelegateMerge } from "@bindings/cob/patch/DelegateMerge";
import type { Merges } from "@bindings/cob/patch/Merges";
import type { MergeState } from "@bindings/cob/patch/MergeState";

import { invoke, InvokeError } from "@app/lib/invoke";

// The merge status of `revision`. `rebase` runs the costlier dry run of a
// rebase for a revision that needs one.
export function loadMergeState(
  rid: string,
  patchId: string,
  revision: string,
  rebase = false,
): Promise<MergeState> {
  return invoke<MergeState>("patch_merge_status", {
    rid,
    id: patchId,
    revision,
    rebase,
  });
}

// What a failed merge, rebase or adoption shows. `stale` is the message for a
// branch or patch that changed since its status was read.
export function describeMergeError(e: unknown, stale: string): string {
  if (e instanceof InvokeError) {
    switch (e.code) {
      case "MergeError.Stale":
        return stale;
      case "MergeError.NotOwnRevision":
        return "Adopting would drop commits that aren't in the patch.";
    }
  }
  return e instanceof Error ? e.message : String(e);
}

// The delegates that merged another revision than `revisionId`, grouped by
// revision in the order they come. The local key's merge is left out.
export function mergedElsewhere(
  merges: Merges | undefined,
  revisionId: string,
): { id: string; delegates: DelegateMerge[] }[] {
  const others = (merges?.delegates ?? []).filter(
    d => !d.me && d.revision !== undefined && d.revision !== revisionId,
  );
  const ids = others
    .map(d => d.revision!)
    .filter((id, index, all) => all.indexOf(id) === index);
  return ids.map(id => ({
    id,
    delegates: others.filter(d => d.revision === id),
  }));
}
