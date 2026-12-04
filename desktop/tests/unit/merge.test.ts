import { describe, expect, test, vi } from "vitest";

import { describeMergeError } from "@app/lib/merge";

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
