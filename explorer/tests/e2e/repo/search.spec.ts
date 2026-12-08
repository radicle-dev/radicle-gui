import type { Page } from "@playwright/test";
import type { RadiclePeer } from "@tests/support/peerManager";

import { test, expect } from "@tests/support/fixtures.js";
import {
  createContributor,
  createRepo,
  registerArtifact,
  syncFrom,
  waitForRepoMeta,
} from "@tests/support/repo";
import { e2eSource } from "@tests/support/support.js";

test.skip(
  e2eSource !== "meilisearch",
  "search is served from Meilisearch only",
);

async function repoWithTwoIssues(peer: RadiclePeer, name: string) {
  const { rid, repoFolder } = await createRepo(peer, { name });
  await openTwoIssues(peer, rid, repoFolder);

  return rid;
}

async function openTwoIssues(
  peer: RadiclePeer,
  rid: string,
  repoFolder: string,
) {
  for (const [title, description] of [
    ["Crash on startup", "The node segfaults"],
    ["Typo in the readme", "A spelling mistake"],
  ]) {
    await peer.rad(
      ["issue", "open", "--title", title, "--description", description],
      { cwd: repoFolder },
    );
  }
  await waitForRepoMeta(peer, rid, meta => meta.issues.open === 2);
}

async function openSearch(page: Page, kind: "issues" | "patches" = "issues") {
  await page.getByRole("button", { name: `Search ${kind}` }).click();

  return page.locator('input[aria-controls="list-search-suggestions"]');
}

test("search issues by text", async ({ page, peer }) => {
  const rid = await repoWithTwoIssues(peer, "issue-search-text");
  await page.goto(`${peer.uiUrl()}/${rid}/issues`);
  await expect(page.locator(".issue-teaser")).toHaveCount(2);

  const search = await openSearch(page);
  await search.fill("crash");

  await expect(page).toHaveURL(/[?&]q=crash/);
  await expect(page.locator(".issue-teaser")).toHaveCount(1);
  await expect(page.locator(".issue-teaser")).toContainText("Crash on startup");

  await search.fill("no-such-word");
  await expect(page.getByText("No issues match")).toBeVisible();
});

test("search matches are highlighted in the list", async ({ page, peer }) => {
  const rid = await repoWithTwoIssues(peer, "issue-search-highlight");
  await page.goto(`${peer.uiUrl()}/${rid}/issues`);

  const search = await openSearch(page);
  await search.fill("crash");

  await expect(page.locator(".issue-teaser mark")).toHaveText("Crash");

  await search.fill("segfaults");
  await expect(page.locator(".issue-teaser .match-context mark")).toHaveText(
    "segfaults",
  );
});

test("filter issues by one of two authors", async ({
  page,
  peer,
  peerManager,
}) => {
  const name = "issue-search-author";
  const { rid, repoFolder } = await createRepo(peer, { name });
  await openTwoIssues(peer, rid, repoFolder);
  const { contributor, repoFolder: contributorFolder } =
    await createContributor(peerManager, peer, { rid, repoName: name });
  await contributor.rad(
    [
      "issue",
      "open",
      "--title",
      "Reported by eve",
      "--description",
      "From a contributor",
    ],
    { cwd: contributorFolder },
  );
  await syncFrom(peer, repoFolder);
  await waitForRepoMeta(peer, rid, meta => meta.issues.open === 3);

  await page.goto(`${peer.uiUrl()}/${rid}/issues`);
  await expect(page.locator(".issue-teaser")).toHaveCount(3);

  const search = await openSearch(page);
  await search.fill("author:");
  await page.getByRole("option").filter({ hasText: "eve" }).click();

  await expect(page).toHaveURL(/[?&]author=did%3Akey%3A/);
  await expect(page.locator(".issue-teaser")).toHaveCount(1);
  await expect(page.locator(".issue-teaser")).toContainText("Reported by eve");

  await search.fill("author:");
  await page.getByRole("option").filter({ hasText: "delegate" }).click();

  await expect(page.locator(".issue-teaser")).toHaveCount(2);
  await expect(page.getByText("Reported by eve")).toBeHidden();
});

test("filter issues by a label picked from the list", async ({
  page,
  peer,
}) => {
  const { rid, repoFolder } = await createRepo(peer, {
    name: "issue-search-label",
  });
  await openTwoIssues(peer, rid, repoFolder);
  await peer.rad(
    [
      "issue",
      "open",
      "--title",
      "Labelled issue",
      "--description",
      "Carries a label",
      "--labels",
      "regression",
    ],
    { cwd: repoFolder },
  );
  await waitForRepoMeta(peer, rid, meta => meta.issues.open === 3);

  await page.goto(`${peer.uiUrl()}/${rid}/issues`);
  await expect(page.locator(".issue-teaser")).toHaveCount(3);

  const search = await openSearch(page);
  await search.fill("label:");
  await page.getByRole("option", { name: "regression" }).click();

  await expect(page).toHaveURL(/[?&]label=regression/);
  await expect(page.locator(".issue-teaser")).toHaveCount(1);
  await expect(page.locator(".issue-teaser")).toContainText("Labelled issue");
});

test("an unknown author is reported, not searched as text", async ({
  page,
  peer,
}) => {
  const rid = await repoWithTwoIssues(peer, "issue-search-unknown-author");
  await page.goto(`${peer.uiUrl()}/${rid}/issues`);

  const search = await openSearch(page);
  await search.fill("author:nobody-here");
  await search.press("Enter");

  await expect(
    page.getByText("No author called “nobody-here” here"),
  ).toBeVisible();
  await expect(page).not.toHaveURL(/[?&]q=/);
  await expect(page.locator(".issue-teaser")).toHaveCount(2);
});

test("search patches by text", async ({ page, peer }) => {
  const { rid, repoFolder, defaultBranch } = await createRepo(peer, {
    name: "patch-search-text",
  });
  for (const [branch, title] of [
    ["feature-1", "Rework the parser"],
    ["feature-2", "Document the config file"],
  ]) {
    await peer.git(["switch", "-c", branch, defaultBranch], {
      cwd: repoFolder,
    });
    await peer.git(["commit", "--allow-empty", "-m", title], {
      cwd: repoFolder,
    });
    await peer.git(["push", "rad", "HEAD:refs/patches"], { cwd: repoFolder });
  }
  await waitForRepoMeta(peer, rid, meta => meta.patches.open === 2);

  await page.goto(`${peer.uiUrl()}/${rid}/patches`);
  await expect(page.locator(".patch-teaser")).toHaveCount(2);

  const search = await openSearch(page, "patches");
  await search.fill("parser");

  await expect(page).toHaveURL(/[?&]q=parser/);
  await expect(page.locator(".patch-teaser")).toHaveCount(1);
  await expect(page.locator(".patch-teaser")).toContainText(
    "Rework the parser",
  );

  await search.fill("no-such-word");
  await expect(page.getByText("No patches match")).toBeVisible();
});

test("search releases by artifact name", async ({ page, peer }) => {
  const { rid, repoFolder } = await createRepo(peer, {
    name: "release-search-text",
  });
  await registerArtifact(peer, repoFolder, { name: "linux-binary" });
  await peer.git(["commit", "--allow-empty", "-m", "Second release commit"], {
    cwd: repoFolder,
  });
  await peer.git(["push", "rad"], { cwd: repoFolder });
  await registerArtifact(peer, repoFolder, { name: "windows-binary" });
  await waitForRepoMeta(peer, rid, meta => meta.releases === 2);

  await page.goto(`${peer.uiUrl()}/${rid}/releases`);
  await expect(page.locator(".release-teaser")).toHaveCount(2);

  const search = page.getByPlaceholder("Search releases…");
  await search.fill("windows");

  await expect(page).toHaveURL(/[?&]q=windows/);
  await expect(page.locator(".release-teaser")).toHaveCount(1);
  await expect(page.locator(".release-teaser")).toContainText(
    "Second release commit",
  );

  await search.fill("no-such-word");
  await expect(page.getByText("No releases match")).toBeVisible();
});
