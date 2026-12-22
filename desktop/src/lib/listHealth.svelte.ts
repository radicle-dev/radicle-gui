import type { CacheEvent } from "@bindings/cob/CacheEvent";

import { createQuery } from "@radicle-gui/ui/lib/query.svelte";

import { healthCheckEnabled } from "@app/lib/cobHealth";
import { cacheRebuilding, cobHealth } from "@app/lib/cobQueries";
import { queryClient } from "@app/lib/query";

// The state of an issue or patch list's cache, and which of its objects have
// changes that can't be verified. `cacheState` is the progress of a rebuild
// this page started; `onRebuilt` reloads the list after one.
export function createListHealth(
  rid: () => string,
  kind: "issue" | "patch",
  cacheState: () => CacheEvent | undefined,
  onRebuilt: () => void,
) {
  // A rebuild keeps running when the page reloads, and its progress events
  // went to the old page, so ask the backend until it's done.
  const rebuildingQuery = createQuery(queryClient, () => ({
    ...cacheRebuilding(rid(), kind),
    refetchInterval: (query: { state: { data?: boolean } }) =>
      query.state.data ? 1000 : false,
  }));
  let wasRebuilding = false;
  $effect(() => {
    const rebuilding = rebuildingQuery.current.data === true;
    if (wasRebuilding && !rebuilding && cacheState() === undefined) {
      onRebuilt();
      void queryClient.invalidateQueries({
        queryKey: cobHealth(rid(), kind).queryKey,
      });
    }
    wasRebuilding = rebuilding;
  });
  const healthQuery = createQuery(queryClient, () => ({
    ...cobHealth(rid(), kind),
    enabled: healthCheckEnabled(cacheState(), rebuildingQuery.current.data),
  }));

  return {
    get cacheState(): CacheEvent | undefined {
      return (
        cacheState() ??
        (rebuildingQuery.current.data
          ? { event: "started", data: { rid: rid() } }
          : undefined)
      );
    },
    get health() {
      return healthQuery.current.data;
    },
    // Shown, but some of its changes are hidden.
    isPartial(id: string): boolean {
      return healthQuery.current.data?.partial.includes(id) ?? false;
    },
  };
}
