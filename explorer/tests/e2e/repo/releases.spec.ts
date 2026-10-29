import { test, cobUrl, expect } from "@tests/support/fixtures.js";
import {
  createContributor,
  createRepo,
  radArtifact,
  registerArtifact,
  syncFrom,
  waitForRelease,
  waitForRepoMeta,
} from "@tests/support/repo.js";
import {
  releaseCountsOnlyLocal,
  useLocalHttpd,
} from "@tests/support/support.js";

test.describe(() => {
  // Release fixtures need several rad-artifact commands, which takes longer
  // than the default per-test budget.
  test.describe.configure({ timeout: 30_000 });

  test("navigate release listing", async ({ page, peer }) => {
    const { rid, repoFolder } = await createRepo(peer, {
      name: "release-listing",
    });
    await registerArtifact(peer, repoFolder, { name: "binary" });

    await waitForRepoMeta(peer, rid, meta => meta.releases === 1);
    await page.goto(`${peer.uiUrl()}/${rid}`);
    await page.getByRole("link", { name: "Releases 1" }).click();
    await expect(page).toHaveURL(`${peer.uiUrl()}/${rid}/releases`);

    // The release COB has no title; it falls back to the commit summary.
    await expect(
      page.locator(".release-teaser").getByText("initial commit"),
    ).toBeVisible();
  });

  test("filter releases by author", async ({ page, peer, peerManager }) => {
    test.skip(!useLocalHttpd, releaseCountsOnlyLocal);
    const name = "release-authors";
    const { rid, repoFolder } = await createRepo(peer, { name });
    await registerArtifact(peer, repoFolder, { name: "delegate-binary" });

    // Eve isn't a delegate, so her release is out of scope by default.
    const { contributor, repoFolder: contributorFolder } =
      await createContributor(peerManager, peer, { rid, repoName: name });
    // A release is keyed by a commit, so Eve needs a commit of her own in
    // storage to open one.
    await contributor.git(
      ["commit", "--allow-empty", "--message", "eve commit"],
      { cwd: contributorFolder },
    );
    await contributor.git(["push", "rad", "HEAD:refs/heads/eve"], {
      cwd: contributorFolder,
    });
    const { stdout: eveHead } = await contributor.git(["rev-parse", "HEAD"], {
      cwd: contributorFolder,
    });
    await registerArtifact(contributor, contributorFolder, {
      name: "eve-binary",
      revision: eveHead,
    });
    await syncFrom(peer, repoFolder);

    await waitForRepoMeta(peer, rid, meta => meta.releases === 2);
    await page.goto(`${peer.uiUrl()}/${rid}/releases`);
    await expect(page.locator(".release-teaser")).toHaveCount(1);
    await expect(page.getByText("eve commit")).toBeHidden();

    // The scopes don't overlap: others shows only Eve's release.
    await page.getByRole("link", { name: "Others 1" }).click();
    await expect(page).toHaveURL(
      `${peer.uiUrl()}/${rid}/releases?scope=untrusted`,
    );
    await expect(page.locator(".release-teaser")).toHaveCount(1);
    await expect(page.getByText("eve commit")).toBeVisible();

    await page.getByRole("link", { name: "Delegates 1" }).click();
    await expect(page).toHaveURL(`${peer.uiUrl()}/${rid}/releases`);
    await expect(page.locator(".release-teaser")).toHaveCount(1);
  });

  test("open on delegates when only others released", async ({
    page,
    peer,
    peerManager,
  }) => {
    test.skip(!useLocalHttpd, releaseCountsOnlyLocal);
    const name = "release-others-only";
    const { rid, repoFolder } = await createRepo(peer, { name });

    const { contributor, repoFolder: contributorFolder } =
      await createContributor(peerManager, peer, { rid, repoName: name });
    await contributor.git(
      ["commit", "--allow-empty", "--message", "eve commit"],
      { cwd: contributorFolder },
    );
    await contributor.git(["push", "rad", "HEAD:refs/heads/eve"], {
      cwd: contributorFolder,
    });
    const { stdout: eveHead } = await contributor.git(["rev-parse", "HEAD"], {
      cwd: contributorFolder,
    });
    await registerArtifact(contributor, contributorFolder, {
      name: "eve-binary",
      revision: eveHead,
    });
    await syncFrom(peer, repoFolder);

    await waitForRepoMeta(peer, rid, meta => meta.releases === 1);
    // Untrusted content shows only when asked for, even with nothing else.
    await page.goto(`${peer.uiUrl()}/${rid}/releases`);
    await expect(page.getByText("No releases by delegates")).toBeVisible();
    await expect(page.getByText("eve commit")).toBeHidden();

    await page.getByRole("link", { name: "Others 1" }).click();
    await expect(page.getByText("eve commit")).toBeVisible();
  });

  test("keep a way back from empty others", async ({ page, peer }) => {
    test.skip(!useLocalHttpd, releaseCountsOnlyLocal);
    const { rid, repoFolder } = await createRepo(peer, {
      name: "no-others-releases",
    });
    await registerArtifact(peer, repoFolder, { name: "binary" });

    await waitForRepoMeta(peer, rid, meta => meta.releases === 1);
    await page.goto(`${peer.uiUrl()}/${rid}/releases?scope=untrusted`);
    await page.getByRole("link", { name: "Delegates 1" }).click();
    await expect(page).toHaveURL(`${peer.uiUrl()}/${rid}/releases`);
  });

  test("empty release listing", async ({ page, peer }) => {
    const { rid } = await createRepo(peer, { name: "no-releases" });

    await page.goto(`${peer.uiUrl()}/${rid}/releases`);
    await expect(page.getByText("No releases", { exact: true })).toBeVisible();
  });

  test("hide fully redacted releases", async ({ page, peer }) => {
    test.skip(!useLocalHttpd, releaseCountsOnlyLocal);
    const { rid, repoFolder } = await createRepo(peer, {
      name: "redacted-release",
    });
    const { releaseId, cid } = await registerArtifact(peer, repoFolder, {
      name: "binary",
    });
    await radArtifact(peer, repoFolder, [
      "redact",
      "--release",
      releaseId,
      "--cid",
      cid,
      "--reason",
      "Compromised build",
    ]);

    await waitForRelease(
      peer,
      rid,
      releaseId,
      r => r.artifacts[0]?.redactions.length === 1,
    );
    await page.goto(`${peer.uiUrl()}/${rid}/releases`);
    await expect(page.getByText("No releases", { exact: true })).toBeVisible();

    // The tab counter comes from the repo metadata, which counts only the
    // releases left with an unredacted artifact, so it agrees with the empty
    // listing. The tab itself stays, since the node does serve releases.
    await expect(page.getByRole("link", { name: "Releases 0" })).toBeVisible();
  });
});

test("releases are unavailable on nodes without release support", async ({
  page,
}) => {
  // Report a build without release support, as httpd does without the
  // artifacts feature. The flag wins over any release count.
  await page.route("**/api/v1/info", async route => {
    const response = await route.fetch();
    const json = await response.json();
    json.httpd.releases = false;
    await route.fulfill({ response, json });
  });

  await page.goto(cobUrl);
  await expect(page.getByRole("link", { name: /^Releases/ })).toBeHidden();

  await page.goto(`${cobUrl}/releases`);
  await expect(
    page.getByText("Releases are not available on this node"),
  ).toBeVisible();

  // The header and seed picker also fetch /info, so a request can still be in
  // the route when the test ends.
  await page.unrouteAll({ behavior: "ignoreErrors" });
});
