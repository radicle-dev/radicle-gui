import type { ProfileLink } from "@bindings/actor/ProfileLink";
import type { ProfileRefusal } from "@bindings/actor/ProfileRefusal";

import {
  compareVersions,
  type Form,
  laidOver,
  stillRefused,
} from "@app/views/profile/form";
import { describe, expect, test } from "vitest";

const empty: Form = {
  displayName: "",
  fullName: "",
  pronouns: "",
  bio: "",
  location: "",
  timezone: "",
  avatar: "",
  banner: "",
  links: [],
};

const loaded: Form = {
  ...empty,
  displayName: "Alice",
  bio: "Curiouser.",
  links: [{ id: 0, url: "https://alice.example", label: "Website" }],
};

test("a create form laid over an existing profile keeps what was not typed", () => {
  // Its own empty list, as a form built on its own has.
  const typed: Form = { ...empty, pronouns: "she/her", links: [] };
  const merged = laidOver(typed, loaded, empty);

  expect(merged.pronouns).toBe("she/her");
  expect(merged.displayName).toBe("Alice");
  expect(merged.bio).toBe("Curiouser.");
  expect(merged.links).toEqual(loaded.links);
});

test("typed links replace the loaded ones", () => {
  const typed: Form = {
    ...empty,
    links: [{ id: 1, url: "mailto:alice@example.com" }],
  };

  expect(laidOver(typed, loaded, empty).links).toEqual(typed.links);
});

test("a split takes one-sided changes and leaves both-sided ones to pick", () => {
  const base = { version: 1, displayName: "Alice", bio: "Curiouser." };
  const mine = { ...base, bio: "Curiouser and curiouser." };
  const theirs = {
    ...base,
    bio: "Down the rabbit hole.",
    location: "Wonderland",
  };

  expect(compareVersions(mine, theirs, base)).toEqual([
    { field: "bio", changedOn: "both" },
    { field: "location", changedOn: "theirs" },
  ]);
});

test("a split with no common version leaves every difference to pick", () => {
  const mine = { version: 1, displayName: "Alice" };
  const theirs = { version: 1, displayName: "Alice", location: "Wonderland" };

  expect(compareVersions(mine, theirs, undefined)).toEqual([
    { field: "location", changedOn: "both" },
  ]);
});

describe("stillRefused", () => {
  const first = { url: "https://first.example", label: "First" };
  const second = { url: "https://second.example", label: "Second" };
  const opened = {
    version: 1,
    displayName: "Alice",
    avatar: "a.png",
    links: [first, second],
  };
  const about = (
    field: ProfileRefusal["field"],
    link?: ProfileRefusal["link"],
  ): ProfileRefusal => ({ field, link, message: "refused" });
  // The form as it opened, with `rows` in place of its links.
  const withRows = (refusal: ProfileRefusal, rows: ProfileLink[]) =>
    stillRefused(refusal, opened, { ...opened, links: rows }, rows, false);

  test("a field stays refused until it is changed or its picture chosen again", () => {
    const refusal = about("avatar");

    expect(stillRefused(refusal, opened, opened, opened.links, false)).toEqual({
      field: "avatar",
    });
    expect(
      stillRefused(
        refusal,
        opened,
        { ...opened, displayName: "Alice L." },
        opened.links,
        false,
      ),
    ).toEqual({ field: "avatar" });
    expect(
      stillRefused(
        refusal,
        opened,
        { ...opened, avatar: "b.png" },
        opened.links,
        false,
      ),
    ).toBeUndefined();
    expect(
      stillRefused(refusal, opened, opened, opened.links, true),
    ).toBeUndefined();
  });

  test("a refused address holds on its row whatever else changes there", () => {
    const refusal = about("links", { place: 0, part: "url" });

    expect(withRows(refusal, [first, second])?.rows).toEqual([true, false]);
    expect(
      withRows(refusal, [
        { ...first, label: "Renamed" },
        { ...second, label: "Other" },
      ])?.rows,
    ).toEqual([true, false]);
    // The row is found by its address, wherever it has moved to.
    expect(withRows(refusal, [second, first])?.rows).toEqual([false, true]);
    expect(
      withRows(refusal, [{ ...first, url: "https://first.example/x" }, second]),
    ).toBeUndefined();
    expect(withRows(refusal, [second])).toBeUndefined();
  });

  test("a refused label holds only on the row as it opened", () => {
    const refusal = about("links", { place: 1, part: "label" });

    expect(withRows(refusal, [first, second])?.rows).toEqual([false, true]);
    expect(
      withRows(refusal, [{ ...first, label: "Renamed" }, second])?.rows,
    ).toEqual([false, true]);
    expect(
      withRows(refusal, [first, { ...second, label: "Shorter" }]),
    ).toBeUndefined();
    expect(withRows(refusal, [first, { url: second.url }])).toBeUndefined();
  });

  test("a refusal about the links as a whole holds until any of them changes", () => {
    const refusal = about("links");

    expect(withRows(refusal, [first, second])).toEqual({ field: "links" });
    expect(withRows(refusal, [first])).toBeUndefined();
    expect(
      withRows(refusal, [first, { ...second, label: "Other" }]),
    ).toBeUndefined();
  });

  test("a link that is not among those opened counts as the links as a whole", () => {
    const refusal = about("links", { place: 5, part: "url" });

    expect(withRows(refusal, [first, second])).toEqual({ field: "links" });
    expect(withRows(refusal, [first])).toBeUndefined();
  });
});
