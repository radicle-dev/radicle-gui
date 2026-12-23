import type { Page } from "@playwright/test";

import { test, cobRid, cobUrl, expect } from "@tests/support/fixtures.js";
import {
  createRepo,
  radArtifact,
  registerArtifact,
} from "@tests/support/repo.js";

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Json = any;

// Changes that can't be verified can't be made with the `rad` CLI, so these
// tests rewrite real httpd responses into what httpd returns for them.

async function rewrite(
  page: Page,
  path: RegExp,
  change: (json: Json) => { status?: number; json: Json },
) {
  await page.route(
    ({ pathname }) => path.test(pathname),
    async route => {
      const response = await route.fetch();
      await route.fulfill({ response, ...change(await response.json()) });
    },
  );
}

const repoPath = "^/api(/v1)?/repos/[^/]+";
const indicator =
  "Some changes are left out because this seed can't verify them";

function banner(page: Page, kind: "issue" | "patch" | "release") {
  return page.getByRole("note").filter({
    hasText: `Some changes to this ${kind} are left out because this seed can't verify them`,
  });
}

test("issue with changes that can't be verified", async ({ page }) => {
  await rewrite(page, new RegExp(`${repoPath}/issues$`), issues => {
    issues[0].unverified = true;
    return { json: issues };
  });
  await rewrite(page, new RegExp(`${repoPath}/issues/[0-9a-f]{40}$`), issue => {
    issue.unreachableAuthors = [issue.author];
    issue.unreachableAuthorsTotal = 23;
    return { json: issue };
  });

  await page.goto(`${cobUrl}/issues`);
  await expect(page.getByTitle(indicator)).toHaveCount(1);
  await expect(page.getByTitle(indicator)).toHaveText("May be outdated");

  await page.getByText("This title has **markdown**").click();
  const issueBanner = banner(page, "issue");
  await issueBanner.getByRole("button", { name: "What's missing?" }).click();
  await expect(issueBanner).toContainText(
    "This seed doesn't have these people's copy of the issue",
  );
  await expect(issueBanner.getByText("and 22 more")).toBeVisible();
  await expect(
    issueBanner.getByText(/^rad clone rad:z[0-9a-zA-Z]+$/),
  ).toBeVisible();
  await expect(issueBanner.getByText(/^rad follow did:key:z6Mk/)).toBeVisible();
  await expect(
    issueBanner.getByText(/^rad sync --fetch rad:z[0-9a-zA-Z]+$/),
  ).toBeVisible();
});

test("patch with changes that can't be verified", async ({ page }) => {
  await rewrite(page, new RegExp(`${repoPath}/patches$`), patches => {
    patches[0].unverified = true;
    return { json: patches };
  });
  await rewrite(
    page,
    new RegExp(`${repoPath}/patches/[0-9a-f]{40}$`),
    patch => {
      patch.unreachableAuthors = [patch.author];
      return { json: patch };
    },
  );

  await page.goto(`${cobUrl}/patches`);
  await expect(page.locator(".patch-teaser")).toHaveCount(2);
  await expect(page.getByTitle(indicator)).toHaveCount(1);

  await page.getByText("Add subtitle to README").click();
  await expect(banner(page, "patch")).toBeVisible();
});

test("issue with no changes that can be verified", async ({ page }) => {
  await rewrite(
    page,
    new RegExp(`${repoPath}/issues/[0-9a-f]{40}$`),
    issue => ({
      status: 404,
      json: {
        error: "changes can't be verified",
        code: 404,
        rid: cobRid,
        unreachableAuthors: [issue.author],
      },
    }),
  );

  await page.goto(`${cobUrl}/issues`);
  await page.getByText("This title has **markdown**").click();

  await expect(page.getByText("This issue can't be shown")).toBeVisible();
  await expect(
    page.getByText("None of the changes to this issue can be verified."),
  ).toBeVisible();
  await expect(page.getByText(/^rad follow did:key:z6Mk/)).toBeVisible();
  await expect(page.getByText(`rad sync --fetch ${cobRid}`)).toBeVisible();
});

test("repository with an identity that can't be verified", async ({ page }) => {
  await rewrite(page, new RegExp(`${repoPath}$`), repo => ({
    status: 404,
    json: {
      error: "repository identity can't be verified",
      code: 404,
      rid: cobRid,
      unreachableAuthors: [repo.delegates[0]],
    },
  }));

  await page.goto(cobUrl);

  await expect(page.getByText("This repository can't be shown")).toBeVisible();
  await expect(
    page.getByText("This seed can't verify the repository's identity."),
  ).toBeVisible();
  await expect(
    page.getByText(
      "This seed doesn't have these people's copy of the repository's identity:",
    ),
  ).toBeVisible();
  await expect(page.getByText(/^rad follow did:key:z6Mk/)).toBeVisible();
  await expect(page.getByText(`rad clone ${cobRid}`)).toBeVisible();
});

test("release with an artifact that can't be verified", async ({
  page,
  peer,
}) => {
  // Release fixtures need several rad-artifact commands, which takes longer
  // than the default per-test budget.
  test.setTimeout(30_000);

  const { rid, repoFolder } = await createRepo(peer, {
    name: "unverified-release",
  });
  const { releaseId, cid } = await registerArtifact(peer, repoFolder, {
    name: "binary",
  });
  await radArtifact(peer, repoFolder, [
    "location",
    "add",
    "--release",
    releaseId,
    "--cid",
    cid,
    "https://example.com/binary",
  ]);
  await rewrite(page, new RegExp(`${repoPath}/releases/[^/]+$`), release => {
    release.unreachableAuthors = [release.creator];
    release.artifacts[0].unverified = true;
    release.artifacts[0].locations = [];
    return { json: release };
  });

  await rewrite(page, new RegExp(`${repoPath}/releases$`), releases => {
    releases[0].unverified = true;
    releases[0].artifacts[0].unverified = true;
    releases[0].artifacts[0].locations = [];
    return { json: releases };
  });

  await page.goto(`${peer.uiUrl()}/${rid}/releases`);
  await expect(
    page.getByTitle(`${indicator}. Downloads they may affect are disabled.`),
  ).toHaveText("Downloads disabled");

  await page.goto(`${peer.uiUrl()}/${rid}/releases/${releaseId}`);
  await expect(banner(page, "release")).toBeVisible();

  const download = page
    .locator(".artifact")
    .filter({ hasText: "binary" })
    .getByRole("button", { name: "Download" });
  await expect(download).toBeDisabled();
  await expect(download).toHaveAttribute(
    "title",
    "A change to this release that can't be verified may redact this artifact",
  );
});
