import type { Page } from "@playwright/test";
import type { RadiclePeer } from "@tests/support/peerManager.js";

import { api } from "@tests/support/api.js";
import { expect, test, waitForCommand } from "@tests/support/fixtures.js";

test("creating a profile shows what to do next, saving one is confirmed briefly", async ({
  page,
  peer: _peer,
}) => {
  await page.addInitScript(() =>
    localStorage.setItem("labs.actorRepos", "true"),
  );
  await page.goto("/profile");
  await page.getByRole("button", { name: "Create a new profile" }).click();
  const field = (label: string) =>
    page.locator(".field", { hasText: label }).getByRole("textbox");

  await field("Display name").fill("Alice Liddell");
  await waitForCommand(page, "create_actor", () =>
    page.getByRole("button", { name: "Create profile" }).click(),
  );

  // A new profile is announced with how to add the other devices.
  const created = page.locator(".modal", { hasText: "Profile created" });
  await expect(created).toContainText("Alice Liddell");
  await expect(created).toContainText("Add your other devices");
  await created.getByRole("button", { name: "Go to Keys" }).click();
  await expect(page).toHaveURL(/\/profile\?tab=keys$/);
  await page.getByRole("link", { name: "Profile" }).first().click();

  await field("Full name").fill("Alice Pleasance Liddell");

  await waitForCommand(page, "update_actor_profile", () =>
    page.getByRole("button", { name: "Save profile" }).click(),
  );
  await expect(page.getByText("Saved.")).toBeVisible();

  // A save is routine, so its confirmation goes by itself.
  await expect(page.getByText("Saved.")).toBeHidden();
});

// A picture of one pixel.
const png = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==",
  "base64",
);

test("a picture chosen for the profile is saved with it and shown from then on", async ({
  page,
  peer: _peer,
}) => {
  await page.addInitScript(() =>
    localStorage.setItem("labs.actorRepos", "true"),
  );
  await page.goto("/profile");
  await page.getByRole("button", { name: "Create a new profile" }).click();
  const field = (label: string) =>
    page.locator(".field", { hasText: label }).getByRole("textbox");
  const avatar = page.getByLabel("avatar picture");
  // The picture itself, not the pattern shown while there is none.
  const shown = page.locator(".preview.avatar img[alt='']");
  const remove = page.getByRole("button", { name: "Remove", exact: true });
  const source = page.locator(".source");
  const unsaved = page.getByText("New picture, not saved yet");

  await field("Display name").fill("Alice Liddell");

  // A file that is no picture is not taken, whatever it is called.
  await avatar.setInputFiles({
    name: "me.png",
    mimeType: "image/png",
    buffer: Buffer.from("not a picture"),
  });
  await expect(
    page.getByText("This file is not a picture that can be shown."),
  ).toBeVisible();
  await expect(remove).toBeHidden();
  await expect(shown).toBeHidden();

  // The name it was given says nothing of what it is saved as.
  await avatar.setInputFiles({
    name: "me.jpg",
    mimeType: "image/jpeg",
    buffer: png,
  });
  await expect(shown).toBeVisible();
  await expect(remove).toBeVisible();
  await expect(unsaved).toBeVisible();

  await waitForCommand(page, "create_actor", () =>
    page.getByRole("button", { name: "Create profile" }).click(),
  );
  await page.getByRole("button", { name: "Done" }).click();

  await expect(source).toHaveText("avatar.png");
  await expect(shown).toBeVisible();
  await expect(unsaved).toBeHidden();

  // It is read back from the profile, not kept by the page.
  await page.reload();
  await expect(source).toHaveText("avatar.png");
  await expect(shown).toBeVisible();

  // A picture taken back before the save changes nothing.
  await avatar.setInputFiles({
    name: "me.png",
    mimeType: "image/png",
    buffer: png,
  });
  await remove.click();
  await expect(
    page.getByRole("button", { name: "Save profile" }),
  ).toBeDisabled();
});

test("the published history lists every version once, however its pages overlap", async ({
  page,
  peer,
}) => {
  const version = (index: number, overrides: object = {}) => ({
    commit: index.toString(16).padStart(40, "0"),
    parents: [(index + 1).toString(16).padStart(40, "0")],
    savedAt: 0,
    author: `did:key:${peer.nodeId}`,
    fields: ["bio"],
    live: true,
    ...overrides,
  });
  const versions = (from: number, to: number) =>
    Array.from({ length: to - from }, (_, at) => version(from + at));
  // The profile moves by a whole page while the list is read, so the second
  // page holds nothing new.
  const pages: Record<number, object> = {
    0: {
      cursor: 0,
      more: true,
      content: [version(0, { live: false }), ...versions(1, 20)],
    },
    20: { cursor: 20, more: true, content: versions(0, 20) },
    40: {
      cursor: 40,
      more: false,
      content: [...versions(20, 22), version(22, { parents: [] })],
    },
  };
  const asked: number[] = [];
  await page.route(/\/actor_profile_history$/, route => {
    const { skip } = route.request().postDataJSON() as { skip: number };
    asked.push(skip);

    return route.fulfill({ json: pages[skip] });
  });
  await page.addInitScript(() =>
    localStorage.setItem("labs.actorRepos", "true"),
  );
  await page.goto("/profile");
  await page.getByRole("button", { name: "Create a new profile" }).click();
  await page
    .locator(".field", { hasText: "Display name" })
    .getByRole("textbox")
    .fill("Alice Liddell");
  await waitForCommand(page, "create_actor", () =>
    page.getByRole("button", { name: "Create profile" }).click(),
  );
  await page.getByRole("button", { name: "Done" }).click();

  await page.getByRole("button", { name: "View history" }).click();
  const rows = page.locator(".modal .entry");
  const more = page.getByRole("button", { name: "Show more" });

  await expect(rows).toHaveCount(20);
  // Only the version that waits for a controller is marked.
  await expect(page.getByText("Not the profile yet")).toHaveCount(1);
  await expect(rows.first()).toContainText("Not the profile yet");

  await more.click();
  await expect.poll(() => asked).toEqual([0, 20]);
  await expect(rows).toHaveCount(20);

  await more.click();
  await expect(rows).toHaveCount(23);
  await expect(rows.last()).toContainText("Created the profile");
  await expect(more).toBeHidden();
  expect(asked).toEqual([0, 20, 40]);
});

test("a profile this device cannot publish alone is only shown", async ({
  page,
  peer,
}) => {
  await api(page, peer, "create_actor", {
    profile: { version: 1, displayName: "alice", bio: "published" },
    opts: { announce: false },
  });
  await page.addInitScript(() =>
    localStorage.setItem("labs.actorRepos", "true"),
  );
  // A profile that takes two controllers needs a second one, so the
  // backend's answer is told to need them.
  await page.route(/\/actor$/, async route => {
    const response = await route.fetch();
    await route.fulfill({
      response,
      json: { ...(await response.json()), threshold: 2 },
    });
  });
  await page.goto("/profile");

  await expect(
    page.getByText(/need 2 controllers to agree, so it is shown here/),
  ).toBeVisible();
  await expect(page.locator("textarea.bio")).toHaveValue("published");
  await expect(page.locator("textarea.bio")).toBeDisabled();
  await expect(
    page.getByRole("button", { name: "Save profile" }),
  ).toBeDisabled();
});

test("a device that does not control the profile is offered no edit", async ({
  page,
  peer,
}) => {
  await api(page, peer, "create_actor", {
    profile: { version: 1, displayName: "alice" },
    opts: { announce: false },
  });
  await page.addInitScript(() =>
    localStorage.setItem("labs.actorRepos", "true"),
  );
  // A key without control joins from a second device, so the backend's
  // answer is told this one has none, and that the profile names a picture.
  await page.route(/\/actor$/, async route => {
    const response = await route.fetch();
    const actor = await response.json();
    await route.fulfill({
      response,
      json: {
        ...actor,
        keys: actor.keys.map((key: object) => ({ ...key, controller: false })),
        profile: { ...actor.profile, avatar: "https://example.com/me.png" },
      },
    });
  });
  await page.goto("/profile");

  await expect(
    page.getByText(/Only a device that controls this profile can edit it/),
  ).toBeVisible();
  await expect(page.getByText("https://example.com/me.png")).toBeVisible();
  await expect(page.getByRole("button", { name: "Remove" })).toBeHidden();
  await expect(page.getByText(/Everything you save here/)).toBeHidden();
  await expect(
    page.getByRole("button", { name: "Save profile" }),
  ).toBeDisabled();
});

// A profile on the peer that the page is told a save would refuse, changed
// by `overrides`. No save writes such a profile, so the backend's answer is
// given one on its way to the page, as another client would have left it,
// until a save from the page has gone through.
async function refusedProfile(
  page: Page,
  peer: RadiclePeer,
  overrides: (actor: { profile: object }) => object,
) {
  await api(page, peer, "create_actor", {
    profile: { version: 1, displayName: "Alice Liddell" },
    opts: { announce: false },
  });
  await page.addInitScript(() =>
    localStorage.setItem("labs.actorRepos", "true"),
  );
  let saved = false;
  page.on("response", response => {
    if (/\/update_actor_profile$/.test(response.url()) && response.ok()) {
      saved = true;
    }
  });
  await page.route(/\/actor$/, async route => {
    if (saved) return route.continue();

    const response = await route.fetch();
    const actor = await response.json();
    await route.fulfill({ response, json: { ...actor, ...overrides(actor) } });
  });
  // Such a profile shows in place of no key.
  await page.route(/\/key_profiles$/, route =>
    saved
      ? route.continue()
      : route.fulfill({ json: { profiles: {}, keys: {} } }),
  );

  await page.goto("/profile");
}

test("a profile a save would refuse says why and that nobody sees it, until it is saved", async ({
  page,
  peer,
}) => {
  const long = "A".repeat(257);
  await refusedProfile(page, peer, actor => ({
    profile: { ...actor.profile, displayName: long },
    profileRefused: {
      field: "displayName",
      message: "display name cannot exceed 255 characters",
    },
  }));
  const identity = page.getByRole("button", { name: /^Your identity/ });
  const save = page.getByRole("button", { name: "Save profile" });

  await expect(
    page.getByText(/display name cannot exceed 255 characters\./),
  ).toBeVisible();
  await expect(page.getByText("Too long by 2 characters.")).toBeVisible();
  // Everyone else sees the alias, so this device shows it too.
  await expect(identity).toContainText("alice");

  // An edit elsewhere does not make the marked field saveable.
  const field = (label: string) =>
    page.locator(".field", { hasText: label }).getByRole("textbox");
  await field("Full name").fill("Alice Pleasance Liddell");
  await expect(page.getByText("Unsaved changes")).toBeVisible();
  await expect(save).toBeDisabled();

  await field("Display name").fill("Alice L.");
  await waitForCommand(page, "update_actor_profile", () => save.click());

  // Only the saved profile can bring the name back.
  await expect(page.getByText("Profile not shown to others")).toBeHidden();
  await expect(identity).toContainText("Alice L.");
});

test("a field refused for what the form does not show is saved only once it is changed", async ({
  page,
  peer,
}) => {
  // The form holds the profile cleaned, so the avatar looks fine in it.
  await refusedProfile(page, peer, () => ({
    profileRefused: {
      field: "avatar",
      message: "avatar cannot hold characters that do not show",
    },
  }));
  const save = page.getByRole("button", { name: "Save profile" });

  await expect(
    page.getByText(
      "Avatar cannot hold characters that do not show. Change this to save the profile.",
    ),
  ).toBeVisible();

  await page
    .locator(".field", { hasText: "Full name" })
    .getByRole("textbox")
    .fill("Alice Pleasance Liddell");
  await expect(page.getByText("Unsaved changes")).toBeVisible();
  await expect(save).toBeDisabled();
});

test("a refused link is saved once its own address is changed", async ({
  page,
  peer,
}) => {
  await refusedProfile(page, peer, actor => ({
    profile: {
      ...actor.profile,
      links: [
        { url: "https://first.example" },
        { url: "https://second.example", label: "Second" },
      ],
    },
    profileRefused: {
      field: "links",
      link: { place: 0, part: "url" },
      message: "a link cannot hold characters that do not show",
    },
  }));
  const save = page.getByRole("button", { name: "Save profile" });
  const reason = page.getByText(
    "A link cannot hold characters that do not show. Change this to save the profile.",
  );
  const addresses = page.getByPlaceholder("https://example.com");

  // Said once, at the link it is about.
  await expect(reason).toHaveCount(1);

  // Another link's edit leaves the refused address as it was, and so does
  // an edit to the label beside it.
  await page.getByPlaceholder("Label").nth(1).fill("Other");
  await page.getByPlaceholder("Label").nth(0).fill("First");
  await expect(page.getByText("Unsaved changes")).toBeVisible();
  await expect(reason).toBeVisible();
  await expect(save).toBeDisabled();

  await addresses.nth(0).fill("https://first.example/retyped");
  await expect(reason).toBeHidden();
  await expect(save).toBeEnabled();
});

test("a link refused for its label is saved once the label is changed", async ({
  page,
  peer,
}) => {
  // The form holds the label cleaned, so it may fit there.
  await refusedProfile(page, peer, actor => ({
    profile: {
      ...actor.profile,
      links: [
        { url: "https://first.example", label: "First" },
        { url: "https://second.example", label: "Second" },
      ],
    },
    profileRefused: {
      field: "links",
      link: { place: 1, part: "label" },
      message: "a link label cannot exceed 64 characters",
    },
  }));
  const save = page.getByRole("button", { name: "Save profile" });
  const reason = page.getByText(
    "A link label cannot exceed 64 characters. Change this to save the profile.",
  );

  await expect(reason).toHaveCount(1);
  await expect(save).toBeDisabled();

  await page.getByPlaceholder("Label").nth(1).fill("Shorter");
  await expect(reason).toBeHidden();
  await expect(save).toBeEnabled();
});

test("links refused as a whole are saved once they are changed", async ({
  page,
  peer,
}) => {
  await refusedProfile(page, peer, () => ({
    profileRefused: {
      field: "links",
      message: "at most 16 links are allowed",
    },
  }));
  const save = page.getByRole("button", { name: "Save profile" });
  const reason = page.getByText(
    "At most 16 links are allowed. Change this to save the profile.",
  );

  await expect(reason).toBeVisible();
  await expect(save).toBeDisabled();

  await page.getByRole("button", { name: "Add link" }).click();
  await page
    .getByPlaceholder("https://example.com")
    .fill("https://alice.example");

  await expect(reason).toBeHidden();
  await expect(save).toBeEnabled();
});

test("a newer profile this version would refuse marks no field", async ({
  page,
  peer,
}) => {
  await refusedProfile(page, peer, actor => ({
    profile: { ...actor.profile, displayName: "A".repeat(257) },
    profileNewer: true,
    profileRefused: {
      field: "displayName",
      message: "display name cannot exceed 255 characters",
    },
  }));

  await expect(
    page.getByText(
      /This version would also refuse it, so the rest of the app shows/,
    ),
  ).toBeVisible();
  await expect(page.getByText("Profile not shown to others")).toBeHidden();
  await expect(page.getByText("Too long by 2 characters.")).toBeHidden();
});
