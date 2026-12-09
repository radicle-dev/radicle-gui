import type { Job } from "@bindings/repo/Job";

import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { batchJobs } from "@app/lib/jobsBatch";

const job = (commit: string): Job => ({ jobId: commit, commit, runs: [] });

describe("batchJobs", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  test("looks up the commits of one task once per repository", async () => {
    const lookup = vi.fn((_rid: string, commits: string[]) =>
      Promise.resolve(commits.map(commit => [job(commit)])),
    );
    const jobsByCommit = batchJobs(lookup);

    const found = Promise.all([
      jobsByCommit("a", "1"),
      jobsByCommit("a", "2"),
      jobsByCommit("a", "1"),
      jobsByCommit("b", "3"),
    ]);
    await vi.runAllTimersAsync();

    expect(lookup.mock.calls).toEqual([
      ["a", ["1", "2"]],
      ["b", ["3"]],
    ]);
    expect(await found).toEqual([
      [job("1")],
      [job("2")],
      [job("1")],
      [job("3")],
    ]);

    void jobsByCommit("a", "4");
    await vi.runAllTimersAsync();
    expect(lookup).toHaveBeenLastCalledWith("a", ["4"]);
  });

  test.each([
    ["fails", () => Promise.reject(new Error("failed"))],
    [
      "throws",
      () => {
        throw new Error("failed");
      },
    ],
    ["answers for fewer commits", () => Promise.resolve([[job("1")]])],
  ])("a lookup that %s fails every commit of the batch", async (_, lookup) => {
    const jobsByCommit = batchJobs(lookup);

    const found = Promise.allSettled([
      jobsByCommit("a", "1"),
      jobsByCommit("a", "2"),
    ]);
    await vi.runAllTimersAsync();

    expect((await found).map(result => result.status)).toEqual([
      "rejected",
      "rejected",
    ]);
  });
});
