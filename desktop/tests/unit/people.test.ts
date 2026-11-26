import { expect, test } from "vitest";

import {
  byPerson,
  eachKeyAlone,
  listedByPerson,
  otherKeysOf,
} from "@app/lib/people";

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

test("puts the items of one person's keys together, in the order first seen", () => {
  expect(
    ids(byPerson(items, item => item.by.did, onePerson(laptop, phone))),
  ).toEqual([
    [1, 3],
    [2, 4],
  ]);
});

test("keeps the keys apart when every key is a person of its own", () => {
  expect(ids(byPerson(items, item => item.by.did, eachKeyAlone))).toEqual([
    [1],
    [2, 4],
    [3],
  ]);
});

test("groups nothing into no groups", () => {
  expect(byPerson([], () => "", eachKeyAlone)).toEqual([]);
});

test("returns the person's other keys that acted, whether the one asking did or not", () => {
  const personOf = onePerson(laptop, phone);

  expect(otherKeysOf([phone.did, bob.did], laptop.did, personOf)).toEqual([
    phone.did,
  ]);
  expect(otherKeysOf([phone.did, laptop.did], laptop.did, personOf)).toEqual([
    phone.did,
  ]);
});

test("returns no other key when only other people acted", () => {
  expect(otherKeysOf([bob.did], laptop.did, onePerson(laptop, phone))).toEqual(
    [],
  );
});

test("returns no other key when every key is a person of its own", () => {
  expect(otherKeysOf([phone.did], laptop.did, eachKeyAlone)).toEqual([]);
});

test("lists a person's keys together under one heading, at the place of the first", () => {
  const personOf = onePerson(laptop, phone);

  expect(
    listedByPerson([laptop, bob, phone], author => personOf(author.did)),
  ).toEqual([
    { item: laptop, grouped: true, heading: true },
    { item: phone, grouped: true, heading: false },
    { item: bob, grouped: false, heading: false },
  ]);
});

test("lists one key for each person as it was, with no heading", () => {
  expect(
    listedByPerson([laptop, bob, phone], author => eachKeyAlone(author.did)),
  ).toEqual([
    { item: laptop, grouped: false, heading: false },
    { item: bob, grouped: false, heading: false },
    { item: phone, grouped: false, heading: false },
  ]);
});
