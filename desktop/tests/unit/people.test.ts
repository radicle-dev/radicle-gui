import { expect, test } from "vitest";

import { byPerson, eachKeyAlone } from "@app/lib/people";

import { author, onePerson } from "./support/cobs";

const laptop = author("laptop");
const phone = author("phone");
const bob = author("bob");

const items = [
  { id: 1, by: laptop },
  { id: 2, by: bob },
  { id: 3, by: phone },
  { id: 4, by: bob },
];
const ids = (groups: { id: number }[][]) =>
  groups.map(group => group.map(item => item.id));

test("puts the items of one person's devices together, in the order first seen", () => {
  expect(
    ids(byPerson(items, item => item.by.did, onePerson(laptop, phone))),
  ).toEqual([
    [1, 3],
    [2, 4],
  ]);
});

test("keeps the devices apart when every key is a person of its own", () => {
  expect(ids(byPerson(items, item => item.by.did, eachKeyAlone))).toEqual([
    [1],
    [2, 4],
    [3],
  ]);
});

test("groups nothing into no groups", () => {
  expect(byPerson([], () => "", eachKeyAlone)).toEqual([]);
});
