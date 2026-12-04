import { keys } from "@radicle-gui/core/keys";
import { describe, expect, test } from "vitest";

import { adoptState, branchState } from "@app/lib/cobQueries";
import { writtenKeys } from "@app/lib/writes";

const rid = "rad:z3gqcJUoA1n9HaHKufZs5FCSGazv5";
const id = "d87dcfe8c2b3200e78b128d9b959cfdf7063fefe";
const otherId = "0f3cd6b4cd3b0f1c8bd7f2f6a9f0b4d4b3f0a111";
const delegate = "z6MkrLMMsiPWUcNPHcRajuMi9mDfYckSoJyPwwnknocNYPm7";

// Whether invalidating `written` refetches the data under `key`.
function covers(
  written: readonly (readonly string[])[],
  key: readonly string[],
) {
  return written.some(prefix =>
    prefix.every((part, index) => key[index] === part),
  );
}

describe("writtenKeys", () => {
  test("an issue edit affects the issue, its list and the counts", () => {
    expect(writtenKeys("edit_issue", { rid, cobId: id }, null)).toEqual([
      keys.issue(rid, id),
      keys.issues(rid),
      keys.repoInfo(rid),
    ]);
  });

  test("a new issue is named by the command's result", () => {
    expect(writtenKeys("create_issue", { rid }, { id })).toEqual([
      keys.issue(rid, id),
      keys.issues(rid),
      keys.repoInfo(rid),
    ]);
  });

  test("a patch comment affects the patch it was made on", () => {
    expect(
      writtenKeys("create_patch_comment", { rid, new: { id } }, null),
    ).toEqual([keys.patch(rid, id), keys.patches(rid), keys.repoInfo(rid)]);
  });

  test("a review refetches the repository's patches, which names none", () => {
    const written = writtenKeys(
      "create_patch_review",
      { args: { rid, revision: id } },
      id,
    );
    expect(written).toEqual([keys.patchDetails(rid), keys.patches(rid)]);
    // A prefix, so it covers whichever patch the review is on.
    expect(keys.patch(rid, id).slice(0, keys.patchDetails(rid).length)).toEqual(
      [...keys.patchDetails(rid)],
    );
  });

  test.each([
    ["merge_patch", { rid, cobId: id, revision: id, onto: id }],
    ["adopt_branch", { rid, branch: "main", delegate, expectedHead: id }],
    [
      "adopt_merge",
      {
        rid,
        cobId: id,
        revision: id,
        delegate,
        expectedHead: id,
        resetFrom: otherId,
      },
    ],
  ])("%s affects every patch, the branches and the counts", (command, args) => {
    const written = writtenKeys(command, args, null);

    expect(covers(written, keys.patch(rid, id))).toBe(true);
    expect(covers(written, keys.patch(rid, otherId))).toBe(true);
    expect(covers(written, keys.patches(rid))).toBe(true);
    expect(covers(written, keys.repoInfo(rid))).toBe(true);
    expect(covers(written, keys.head(rid, undefined, "main"))).toBe(true);
    expect(covers(written, branchState(rid, "main").queryKey)).toBe(true);
    expect(
      covers(written, adoptState(rid, "main", delegate, true).queryKey),
    ).toBe(true);
    expect(covers(written, keys.issues(rid))).toBe(false);
  });

  test("a rebase affects its patch and the branches, and no other patch", () => {
    const written = writtenKeys(
      "rebase_patch",
      { rid, cobId: id, revision: id, onto: id },
      id,
    );

    expect(covers(written, keys.patch(rid, id))).toBe(true);
    expect(covers(written, keys.patches(rid))).toBe(true);
    expect(covers(written, branchState(rid, "main").queryKey)).toBe(true);
    expect(covers(written, keys.patch(rid, otherId))).toBe(false);
  });

  test("a merge, an adoption or a rebase without a repository names nothing", () => {
    for (const command of [
      "merge_patch",
      "adopt_branch",
      "adopt_merge",
      "rebase_patch",
    ]) {
      expect(writtenKeys(command, {}, null)).toEqual([]);
    }
  });

  test("seeding changes the repository info and list, cleaning anything", () => {
    expect(writtenKeys("seed", { rid }, null)).toEqual([
      keys.repoInfo(rid),
      keys.repos(),
    ]);
    expect(writtenKeys("unseed", { rid }, null)).toEqual([
      keys.repoInfo(rid),
      keys.repos(),
    ]);
    expect(writtenKeys("clean", { rid }, null)).toEqual([
      keys.repo(rid),
      keys.repos(),
    ]);
  });

  test("a failed issue creation names no issue", () => {
    expect(writtenKeys("create_issue", { rid }, undefined)).toEqual([]);
  });

  test("reads affect nothing", () => {
    expect(writtenKeys("issue_by_id", { rid, id }, null)).toEqual([]);
  });
});
