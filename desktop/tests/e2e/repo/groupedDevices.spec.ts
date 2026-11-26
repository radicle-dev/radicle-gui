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
import { expect, test, useBackend } from "@tests/support/fixtures.js";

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
      "The other device.",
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

// Bob's key shows as eve's profile too, as a second device of hers would.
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

test("a person who acted from two devices is one person on a patch", async ({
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
      await waitForCobFrom(bob, eve, project.rid, patchId);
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
  await expect(page.getByRole("button", { name: /^👍/ })).toHaveText("You");

  await page.goto(`/repos/${project.rid}/patches/${patchId}`);
  await expect(page.getByText("added label")).toBeVisible();

  // The card of the patch's author counts what the other device did, and
  // lists both devices.
  await page
    .locator(".node-id-trigger", { hasText: "Eve Adams" })
    .first()
    .hover();

  const card = page.locator(".profile-card");
  await expect(card.getByText("Patch author")).toBeVisible();
  await expect(card.getByText("1 revision", { exact: true })).toBeVisible();
  await expect(card.getByText("1 review", { exact: true })).toBeVisible();
  await expect(card.getByTitle("Copy DID")).toHaveCount(2);
});

test("the identity page names each device of a person", async ({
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
