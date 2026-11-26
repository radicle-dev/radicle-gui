import { describe, expect, test } from "vitest";

import { matchesName } from "@app/lib/nameMatch";

describe("matchesName", () => {
  test("a part of a word matches, ignoring case", () => {
    expect(matchesName("adams", "Eve Adams")).toBe(true);
    expect(matchesName("DAM", "Eve Adams")).toBe(true);
    expect(matchesName("bob", "Eve Adams")).toBe(false);
  });

  test("every word of the query has to match", () => {
    expect(matchesName("eve a", "Eve Adams")).toBe(true);
    expect(matchesName("adams eve", "Eve Adams")).toBe(true);
    expect(matchesName("eve a", "Steve Abbot")).toBe(true);
    expect(matchesName("eve bob", "Eve Adams")).toBe(false);
  });

  test("punctuation separates words", () => {
    expect(matchesName("jane", "Mary-Jane")).toBe(true);
    expect(matchesName("mary jane", "Mary-Jane")).toBe(true);
    expect(matchesName("mary-jane", "Mary Jane")).toBe(true);
    expect(matchesName("o brien", "O\u2019Brien")).toBe(true);
    expect(matchesName("r2 d2", "R2.D2")).toBe(true);
  });

  test("repeated and non-breaking spaces count as one space", () => {
    expect(matchesName("eve adams", "Eve  Adams")).toBe(true);
    expect(matchesName("eve adams", "Eve\u00a0Adams")).toBe(true);
    expect(matchesName("  eve   adams ", "Eve Adams")).toBe(true);
  });

  test("letters of any script match", () => {
    expect(matchesName("παπ", "Γιάννης Παπαδόπουλος")).toBe(true);
    expect(matchesName("ÉMILE", "émile zola")).toBe(true);
  });

  test("a query with no letter or digit matches nothing", () => {
    expect(matchesName("", "Eve Adams")).toBe(false);
    expect(matchesName(" - ", "Mary-Jane")).toBe(false);
  });
});
