import type { DelegateMerge } from "@bindings/cob/patch/DelegateMerge";

import { describe, expect, test, vi } from "vitest";

import { describeMergeError, mergedElsewhere } from "@app/lib/merge";

import { author } from "./support/cobs";

vi.mock("@app/lib/invoke", () => {
  class InvokeError extends Error {
    code: string;
    constructor(message: string, code: string) {
      super(message);
      this.code = code;
    }
  }
  return { InvokeError, invoke: vi.fn() };
});

const { InvokeError } = await import("@app/lib/invoke");

describe("describeMergeError", () => {
  test("a stale branch or patch shows the message given", () => {
    const e = new InvokeError("stale", "MergeError.Stale");
    expect(describeMergeError(e, "main changed.")).toBe("main changed.");
  });

  test("other errors show their message", () => {
    expect(describeMergeError(new Error("boom"), "")).toBe("boom");
    expect(describeMergeError("text", "")).toBe("text");
  });
});

describe("mergedElsewhere", () => {
  function delegate(name: string, revision?: string, me = false) {
    return { author: author(name), revision, me };
  }

  test("groups other delegates' merges of other revisions", () => {
    const delegates: DelegateMerge[] = [
      delegate("alice", "r2", true),
      delegate("bob", "r1"),
      delegate("eve", "r3"),
      delegate("dave", "r1"),
      delegate("carol", "r2"),
      delegate("frank"),
    ];
    expect(
      mergedElsewhere({ threshold: 2, delegates }, "r2").map(group => ({
        id: group.id,
        names: group.delegates.map(d => d.author.alias),
      })),
    ).toEqual([
      { id: "r1", names: ["bob", "dave"] },
      { id: "r3", names: ["eve"] },
    ]);
  });

  test("is empty without merges", () => {
    expect(mergedElsewhere(undefined, "r1")).toEqual([]);
  });
});
