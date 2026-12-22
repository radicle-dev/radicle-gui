import type { CacheEvent } from "@bindings/cob/CacheEvent";

export const HEALTH_KEY = "health";

// Waits until we know no cache rebuild is running: the check reads the
// cache, which is incomplete until the rebuild is done.
export function healthCheckEnabled(
  cacheState: CacheEvent | undefined,
  rebuilding: boolean | undefined,
): boolean {
  return cacheState === undefined && rebuilding === false;
}
