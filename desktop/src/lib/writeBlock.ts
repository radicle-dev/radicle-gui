import type { CobMissing } from "@bindings/cob/CobMissing";

import { getContext, setContext } from "svelte";

import { invoke, InvokeError } from "@app/lib/invoke";

const KEY = Symbol("writeBlock");

type Reason = () => string | undefined;

// An issue or patch view provides why the user can't change it right now, so
// that the composers and buttons inside it are disabled before anything is
// typed or written, rather than failing afterwards.
export function provideWriteBlock(reason: Reason) {
  setContext(KEY, reason);
}

export function writeBlock(): Reason {
  return getContext<Reason | undefined>(KEY) ?? (() => undefined);
}

export function blockedReason(kind: "issue" | "patch"): string {
  return `Your version of this ${kind} builds on changes that can't be verified. Fetch the missing references before changing it.`;
}

// Writes from outside an issue or patch view aren't held back beforehand, so
// heartwood's refusal is explained when it comes.
export function refusedEditMessage(error: unknown): string | undefined {
  if (error instanceof InvokeError && error.code === "CobError.PrunedTip") {
    return "It builds on changes that can't be verified yet. Open it to fetch what's missing.";
  }
  return undefined;
}

// Menus outside an issue or patch view ask for the one object they act on,
// and say where its missing references can be fetched.
export async function listWriteBlock(
  rid: string,
  kind: "issue" | "patch",
  id: string,
): Promise<string | undefined> {
  try {
    const missing = await invoke<CobMissing>("cob_missing_authors", {
      rid,
      kind,
      cobId: id,
    });
    return missing.blocking.length > 0
      ? `Your version of this ${kind} builds on changes that can't be verified. Open it to fetch the missing references.`
      : undefined;
  } catch {
    return undefined;
  }
}
