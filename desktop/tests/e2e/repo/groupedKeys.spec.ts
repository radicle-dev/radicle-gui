import type { Page } from "@playwright/test";
import type { PeerManager, RadiclePeer } from "@tests/support/peerManager.js";

import * as Fs from "node:fs/promises";
import * as Path from "node:path";

import { api } from "@tests/support/api.js";
import * as patch from "@tests/support/cobs/patch.js";
import {
  clone,
  createCollaborators,
  createProject,
  waitForCobFrom,
} from "@tests/support/collaboration.js";
import {
  expect,
  reload,
  test,
  useBackend,
  waitForCommand,
} from "@tests/support/fixtures.js";

// Bob's project with eve as a second delegate, and eve's profile on bob's
// node. `stage` adds what a test needs before the app opens.
async function twoKeys(
  peerManager: PeerManager,
  page: Page,
  stage: (
    bob: RadiclePeer,
    eve: RadiclePeer,
    project: Awaited<ReturnType<typeof createProject>>,
  ) => Promise<void> = () => Promise.resolve(),
) {
  const { bob, eve } = await createCollaborators(peerManager);
  const project = await createProject(bob);
  await clone(eve, project.rid);

  await eve.startHttpd();
  const actor = (await api(page, eve, "create_actor", {
    profile: { version: 1, displayName: "Eve Adams" },
    opts: { announce: true },
  })) as { rid: string };
  await bob.rad(["seed", actor.rid]);

  await stage(bob, eve, project);

  await bob.rad(
    [
      "id",
      "update",
      "--title",
      "Add a delegate",
      "--description",
      "The other key.",
      "--delegate",
      `did:key:${eve.nodeId}`,
      "--no-confirm",
    ],
    { cwd: project.repoFolder },
  );

  await bob.startHttpd();
  await useBackend(page, bob);
  await page.addInitScript(() =>
    localStorage.setItem("labs.actorRepos", "true"),
  );

  return { bob, eve, actor, project };
}

// Bob's key shows as eve's profile too, as a second key of hers would.
async function asOnePerson(page: Page, bob: RadiclePeer, profile: string) {
  await page.route(/\/key_profiles$/, async route => {
    const response = await route.fetch();
    const shown = await response.json();

    await route.fulfill({
      response,
      json: {
        ...shown,
        keys: { ...shown.keys, [`did:key:${bob.nodeId}`]: profile },
      },
    });
  });
}

test("a person who acted from two keys is one person on a patch", async ({
  page,
  peerManager,
}) => {
  let patchId = "";
  const { bob, actor, project } = await twoKeys(
    peerManager,
    page,
    async (bob, eve, project) => {
      const folder = Path.join(eve.checkoutPath, "project");
      const react = ["issue", "react", project.issueId, "--emoji", "👍"];

      await eve.rad([...react, "--to", project.issueId], { cwd: folder });
      await eve.rad(
        [
          "issue",
          "react",
          project.issueId,
          "--emoji",
          "🎉",
          "--to",
          project.issueId,
        ],
        { cwd: folder },
      );
      await waitForCobFrom(bob, eve, project.rid, project.issueId);
      await bob.rad([...react, "--to", project.issueId], {
        cwd: project.repoFolder,
      });

      patchId = await patch.create(
        eve,
        ["Whisper the first line"],
        "feature/whisper",
        () =>
          Fs.writeFile(
            Path.join(folder, "notes.txt"),
            "(one)\ntwo\nthree\nfour\nfive\n",
          ),
        ["Whisper the first line"],
        { cwd: folder },
      );
      await eve.rad(["patch", "review", patchId, "--accept", "-m", "Ready"], {
        cwd: folder,
      });
      await waitForCobFrom(bob, eve, project.rid, patchId);
      // The patch may have arrived before its review did.
      await bob.rad(["sync", project.rid, "--fetch"]);
      await bob.rad(["patch", "review", patchId, "--accept", "-m", "Agreed"], {
        cwd: project.repoFolder,
      });
      await bob.rad(["patch", "label", patchId, "--add", "notes"], {
        cwd: project.repoFolder,
      });
    },
  );
  await asOnePerson(page, bob, actor.rid);

  // Both keys reacted, and one of them is this device's.
  await page.goto(`/repos/${project.rid}/issues/${project.issueId}`);
  const both = page.getByRole("button", { name: /^👍/ });
  await expect(both).toHaveText("You");
  await expect(both).toHaveAttribute(
    "title",
    "Remove this device's reaction. The one from eve stays.",
  );

  // Only the other key reacted with this one. It is the user's all the
  // same, and this device neither removes it nor adds one of its own.
  const hint = "You reacted from eve. Remove it there.";
  const elsewhere = page.locator(`.reaction[title^="${hint}"]`);
  await expect(elsewhere).toHaveText("You");
  await expect(elsewhere).toHaveAttribute("title", `${hint}\n\nEve Adams`);

  let edits = 0;
  page.on("request", request => {
    if (new URL(request.url()).pathname === "/edit_issue") edits += 1;
  });
  await page.getByTitle("React").first().click();
  const blocked = page.getByRole("button", { name: "🎉" });
  await expect(blocked).toHaveAttribute("title", hint);
  // Playwright does not click what says it is disabled; a person still can.
  await blocked.click({ force: true });
  expect(edits).toBe(0);

  await reload(page);
  await expect(elsewhere).toBeVisible();

  await page.goto(`/repos/${project.rid}/patches/${patchId}`);
  await expect(page.getByText("added label")).toBeVisible();

  // Both keys reviewed and both are delegates: one reviewer, and each key
  // counted as a delegate key.
  await expect(
    page.getByTitle("2 reviews by 1 reviewer (2 delegate keys)").first(),
  ).toBeVisible();

  // The card of the patch's author counts what the other key did, and
  // lists both keys.
  await page
    .locator(".node-id-trigger", { hasText: "Eve Adams" })
    .first()
    .hover();

  const card = page.locator(".profile-card");
  await expect(card.getByText("Patch author")).toBeVisible();
  await expect(card.getByText("1 revision", { exact: true })).toBeVisible();
  await expect(card.getByText("2 reviews", { exact: true })).toBeVisible();
  await expect(card.getByTitle("Copy DID")).toHaveCount(2);
});

test("the identity page names each key of a person", async ({
  page,
  peerManager,
}) => {
  const { bob, actor, project } = await twoKeys(peerManager, page);
  await asOnePerson(page, bob, actor.rid);

  await page.goto(`/repos/${project.rid}/identity`);

  // Each key keeps a row of its own there, told apart by its alias. Bob's
  // node runs under the alias "alice".
  await expect(page.getByText("Eve Adams · eve").first()).toBeVisible();
  await expect(page.getByText("Eve Adams · alice").first()).toBeVisible();

  // The header shows the two delegate keys as one person.
  const delegates = page.locator(".meta-item", { hasText: "Delegates" });
  await expect(delegates.getByText("1/2")).toBeVisible();
  await expect(delegates.locator(".node-id-trigger")).toHaveCount(1);
});

test("the pickers list each key of a person under their name", async ({
  page,
  peerManager,
}) => {
  const { bob, actor, project } = await twoKeys(peerManager, page);
  await asOnePerson(page, bob, actor.rid);

  await page.goto(`/repos/${project.rid}/issues/${project.issueId}`);

  const heading = page.locator(".suggestion-heading");
  const keyRows = page.locator(".suggestion.grouped");

  // Assigning is by key: the person is named once, with a row for each key.
  await page.getByRole("button", { name: "Add assignees" }).click();
  await page.getByPlaceholder(/^Alias or DID/).fill("Eve");
  await expect(heading).toHaveText("Eve Adams");
  await expect(keyRows).toHaveCount(2);
  // This device's key goes by the alias `alice`.
  await expect(keyRows.filter({ hasText: /^\s*alice/ })).toContainText("you");
  await waitForCommand(page, "edit_issue", () =>
    keyRows.filter({ hasText: /^\s*eve/ }).click(),
  );

  // The page takes the saved assignees in again, which would close the
  // input if it were open by then.
  await reload(page);

  // The assigned key is offered no more, and one key needs no heading.
  await page.getByRole("button", { name: "Assignees" }).click();
  await page.getByPlaceholder(/^Alias or DID/).fill("Eve");
  const last = page.locator(".suggestion", { hasText: "Eve Adams" });
  await expect(last).toBeVisible();
  await expect(heading).toBeHidden();
  await waitForCommand(page, "edit_issue", () => last.click());
  await reload(page);

  // Two assignees that are one person are told apart by key.
  await expect(page.getByText("Eve Adams · eve").first()).toBeVisible();
  await expect(page.getByText("Eve Adams · alice").first()).toBeVisible();

  // A mention is of a key too.
  await page.getByPlaceholder("Leave a comment").click();
  await page.keyboard.insertText("@Eve");
  await expect(heading).toHaveText("Eve Adams");
  await expect(keyRows).toHaveCount(2);
});
