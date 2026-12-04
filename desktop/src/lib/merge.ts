import { InvokeError } from "@app/lib/invoke";

// What a failed merge, rebase or adoption shows. `stale` is the message for a
// branch or patch that changed since its status was read.
export function describeMergeError(e: unknown, stale: string): string {
  if (e instanceof InvokeError) {
    switch (e.code) {
      case "MergeError.Stale":
        return stale;
    }
  }
  return e instanceof Error ? e.message : String(e);
}
