import { describe, expect, test } from "vitest";

import { capList } from "@app/lib/utils";

const authors = (count: number) =>
  Array.from({ length: count }, (_, index) => ({ id: `did:key:z6Mk${index}` }));

describe("missing authors", () => {
  test.each([
    { count: 1, shown: 1, more: 0 },
    { count: 5, shown: 5, more: 0 },
    { count: 8, shown: 5, more: 3 },
  ])("of $count shows $shown and $more more", ({ count, shown, more }) => {
    const all = authors(count);

    expect(capList(all, 5)).toEqual({ shown: all.slice(0, shown), more });
  });

  test("counts the people the seed left out of the list", () => {
    const listed = authors(20);

    expect(capList(listed, 5, 23)).toEqual({
      shown: listed.slice(0, 5),
      more: 18,
    });
  });
});
