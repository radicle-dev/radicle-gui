import type { Page } from "@playwright/test";
import type { PeerManager } from "@tests/support/peerManager.js";

import * as Path from "node:path";

import { api } from "@tests/support/api.js";
import * as issue from "@tests/support/cobs/issue.js";
import {
  clone,
  createCollaborators,
  createProject,
  waitForCobFrom,
} from "@tests/support/collaboration.js";
import {
  expect,
  goto,
  test,
  useBackend,
  waitForCommand,
} from "@tests/support/fixtures.js";

// Bob's project, opened as bob. Eve has a profile that bob's node holds, and
// she is assigned to the first issue, has reacted to it and commented on it.
// A second issue has nothing of hers. Her alias is "eve", so only her
// profile's name holds "adams".
async function withAnotherProfile(
  page: Page,
  peerManager: PeerManager,
  lab: boolean,
  { blocked = false }: { blocked?: boolean } = {},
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

  await eve.rad(
    [
      "issue",
      "react",
      project.issueId,
      "--emoji",
      "👍",
      "--to",
      project.issueId,
    ],
    { cwd: Path.join(eve.checkoutPath, "project") },
  );
  await waitForCobFrom(bob, eve, project.rid, project.issueId);
  await eve.rad(
    ["issue", "comment", project.issueId, "--message", "They are fine by me"],
    { cwd: Path.join(eve.checkoutPath, "project") },
  );
  await waitForCobFrom(bob, eve, project.rid, project.issueId);
  await bob.rad(
    ["issue", "assign", project.issueId, "--add", `did:key:${eve.nodeId}`],
    { cwd: project.repoFolder },
  );
  const unassignedId = await issue.create(
    bob,
    "The margins are too wide",
    "Nobody owns this one.",
    [],
    { cwd: project.repoFolder },
  );
  if (blocked) await bob.rad(["block", eve.nodeId]);

  await bob.startHttpd();
  await useBackend(page, bob);
  await page.addInitScript(
    value => localStorage.setItem("labs.actorRepos", value),
    String(lab),
  );

  return { ...project, unassignedId };
}

function suggestion(page: Page, text: string) {
  return page.locator(".suggestion", { hasText: text });
}

async function typeAssignee(page: Page, text: string) {
  await page.getByRole("button", { name: "Add assignees" }).click();
  await page.getByPlaceholder(/^Alias or DID/).fill(text);
}

async function typeMention(page: Page, text: string) {
  await page.getByPlaceholder("Leave a comment").click();
  await page.keyboard.insertText(text);
}

function reaction(page: Page) {
  return page.getByRole("button", { name: /^👍/ });
}

async function openAssignMenu(page: Page, rid: string) {
  await goto(page, `/repos/${rid}/issues`);
  await page.getByText("The notes are too quiet").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Assign" }).hover();
}

test("another person's key shows as their profile", async ({
  page,
  peerManager,
}) => {
  const { rid, issueId } = await withAnotherProfile(page, peerManager, true);

  await page.goto(`/repos/${rid}/issues/${issueId}`);
  await expect(reaction(page)).toContainText("Eve Adams");
  await expect(reaction(page)).toHaveAttribute("title", "Eve Adams");

  // Typing still matches the alias, so it stays beside the name.
  await page.getByPlaceholder("Leave a comment").click();
  await page.keyboard.insertText("@ev");
  const mention = page.locator(".suggestion", { hasText: "Eve Adams" });
  await expect(mention).toContainText("eve ·");

  // Two keys of one profile share its name, so the alias tells them apart.
  await openAssignMenu(page, rid);
  await expect(
    page.getByRole("menuitemcheckbox", { name: "Eve Adams · eve" }),
  ).toBeVisible();
});

test("without the lab the same key shows as its alias", async ({
  page,
  peerManager,
}) => {
  const { rid, issueId } = await withAnotherProfile(page, peerManager, false);

  await page.goto(`/repos/${rid}/issues/${issueId}`);
  await expect(reaction(page)).toContainText("eve");
  await expect(reaction(page)).toHaveAttribute("title", "eve");

  await openAssignMenu(page, rid);
  await expect(
    page.getByRole("menuitemcheckbox", { name: / eve$/ }),
  ).toBeVisible();
  await expect(page.getByText("Eve Adams")).toBeHidden();
});

test("typing a profile's name finds the person", async ({
  page,
  peerManager,
}) => {
  const { rid, unassignedId } = await withAnotherProfile(
    page,
    peerManager,
    true,
  );
  const hers = page.getByText("The notes are too quiet");
  const other = page.getByText("The margins are too wide");

  await page.goto(`/repos/${rid}/issues/${unassignedId}`);
  await typeAssignee(page, "adams");
  await expect(suggestion(page, "Eve Adams")).toBeVisible();
  await page.keyboard.press("Escape");
  await typeMention(page, "@adams");
  await expect(suggestion(page, "Eve Adams")).toBeVisible();

  await goto(page, `/repos/${rid}/issues`);
  await page.getByRole("button", { name: "icon-search" }).last().click();
  await page.getByPlaceholder(/^Search issues/).fill("adams");
  await expect(other).toBeHidden();
  await expect(hers).toBeVisible();

  await goto(page, "/inbox");
  await expect(hers).toBeVisible();
  await page.getByRole("button", { name: "icon-search" }).last().click();
  // Text that finds nothing hides the row, so its return is the name's doing.
  await page.getByPlaceholder(/^Search notifications/).fill("margins");
  await expect(hers).toBeHidden();
  await page.getByPlaceholder(/^Search notifications/).fill("adams");
  await expect(hers).toBeVisible();

  await page.addInitScript(() => localStorage.setItem("labs.boards", "true"));
  await goto(page, `/repos/${rid}/board`);
  await waitForCommand(page, "create_board", async () => {
    await page.getByRole("button", { name: "Create board" }).first().click();
    await page
      .getByRole("button", { name: "icon-dashboard Create", exact: true })
      .click();
  });
  await expect(other).toBeVisible();
  await page.getByPlaceholder("Search").fill("adams");
  await expect(other).toBeHidden();
  await expect(hers).toBeVisible();
});

test("without the lab a profile's name finds nobody", async ({
  page,
  peerManager,
}) => {
  const { rid, unassignedId } = await withAnotherProfile(
    page,
    peerManager,
    false,
  );

  await page.goto(`/repos/${rid}/issues/${unassignedId}`);
  await typeAssignee(page, "adams");
  await expect(page.getByText("No one matches “adams”")).toBeVisible();

  await goto(page, `/repos/${rid}/issues`);
  await page.getByRole("button", { name: "icon-search" }).last().click();
  await page.getByPlaceholder(/^Search issues/).fill("adams");
  await expect(page.getByText("The notes are too quiet")).toBeHidden();
});

test("a blocked person is not offered by their profile's name", async ({
  page,
  peerManager,
}) => {
  const { rid, unassignedId } = await withAnotherProfile(
    page,
    peerManager,
    true,
    { blocked: true },
  );

  await page.goto(`/repos/${rid}/issues/${unassignedId}`);
  await typeAssignee(page, "adams");
  await expect(page.getByText("No one matches “adams”")).toBeVisible();
  await page.keyboard.press("Escape");
  // Only once the search has answered can her absence mean anything.
  await waitForCommand(page, "search_people", () =>
    typeMention(page, "@adams"),
  );
  await expect(suggestion(page, "Eve Adams")).toBeHidden();
});
