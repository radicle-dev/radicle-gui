import type { CacheEvent } from "@bindings/cob/CacheEvent";

import { describe, expect, test } from "vitest";

import { healthCheckEnabled } from "@app/lib/cobHealth";

const rid = "rad:z4V1sjrXqjvFdnCUbxPFqd5p4DtH5";

describe("healthCheckEnabled", () => {
  const started: CacheEvent = { event: "started", data: { rid } };
  const finished: CacheEvent = { event: "finished", data: { rid } };

  test("runs once no rebuild is known to be running", () => {
    expect(healthCheckEnabled(undefined, false)).toBe(true);
  });

  test("waits until the backend says whether a rebuild is running", () => {
    expect(healthCheckEnabled(undefined, undefined)).toBe(false);
  });

  test("waits for a rebuild started on an earlier page", () => {
    expect(healthCheckEnabled(undefined, true)).toBe(false);
  });

  test("waits for a rebuild started on this page, until it's cleared", () => {
    expect(healthCheckEnabled(started, false)).toBe(false);
    expect(healthCheckEnabled(finished, false)).toBe(false);
  });
});
