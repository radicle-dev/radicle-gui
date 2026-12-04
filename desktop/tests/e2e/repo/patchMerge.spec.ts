import * as Fs from "node:fs/promises";
import * as Path from "node:path";

import {
  clone,
  createCollaborators,
  createProject,
} from "@tests/support/collaboration.js";
import {
  expect,
  reload,
  test,
  useBackend,
  waitForCommand,
} from "@tests/support/fixtures.js";

const mergeTitle = "Merge this revision into main";

test("a delegate can merge a patch", async ({ page, peer }) => {
  const { rid, repoFolder, patchId } = await createProject(peer);
  await page.goto(`/repos/${rid}/patches/${patchId}`);

  await page.getByTitle(mergeTitle).click();
  // Until the CI status loads, merging asks for a confirmation first.
  await expect(page.getByText("No CI jobs")).toBeVisible();
  await waitForCommand(page, "merge_patch", () =>
    page.getByRole("button", { name: "Merge", exact: true }).click(),
  );
  await expect(page.getByTitle(mergeTitle)).toBeHidden();

  const { stdout: head } = await peer.git(["rev-parse", "feature/shout"], {
    cwd: repoFolder,
  });
  const { stdout: canonical } = await peer.git(
    ["ls-remote", "rad", "refs/heads/main"],
    { cwd: repoFolder },
  );
  expect(canonical).toContain(head.trim());

  await reload(page);
  await expect(
    page.getByRole("button", { name: "Shout the third line" }),
  ).toBeVisible();
  await expect(page.getByTitle(mergeTitle)).toBeHidden();
});

test("a delegate can rebase a patch that is behind its target", async ({
  page,
  peer,
}) => {
  const { rid, repoFolder, patchId } = await createProject(peer);
  await peer.git(["switch", "main"], { cwd: repoFolder });
  await Fs.writeFile(Path.join(repoFolder, "other.txt"), "other\n");
  await peer.git(["add", "."], { cwd: repoFolder });
  await peer.git(["commit", "-m", "Add another file"], { cwd: repoFolder });
  await peer.git(["push", "rad", "main"], { cwd: repoFolder });
  await page.goto(`/repos/${rid}/patches/${patchId}`);

  await expect(page.getByTitle(mergeTitle)).toHaveText("Merge");
  await page.getByTitle(mergeTitle).click();
  await expect(page.getByText("needs a rebase first")).toBeVisible();
  await waitForCommand(page, "rebase_patch", () =>
    page.getByRole("button", { name: "Rebase", exact: true }).click(),
  );

  await page.getByTitle(mergeTitle).click();
  await expect(
    page.getByRole("button", { name: "Merge", exact: true }),
  ).toBeVisible();
  await expect(page.getByText("needs a rebase first")).toBeHidden();
  await reload(page);
  await expect(page.getByTitle(mergeTitle)).toBeVisible();
});

test("a contributor can't merge or rebase a patch", async ({
  page,
  peerManager,
}) => {
  const { bob, eve } = await createCollaborators(peerManager);
  const { rid, patchId } = await createProject(bob);
  await clone(eve, rid);
  await eve.startHttpd();
  await useBackend(page, eve);

  await waitForCommand(page, "patch_merge_status", async () => {
    await page.goto(`/repos/${rid}/patches/${patchId}`);
  });
  await expect(
    page.getByRole("button", { name: "Shout the third line" }),
  ).toBeVisible();
  await expect(page.getByTitle(mergeTitle)).toBeHidden();
});
