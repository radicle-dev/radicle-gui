import { expect, test } from "vitest";

import { eachKeyAlone } from "@app/lib/people";
import { elsewhereHint, onlyElsewhere, ownReaction } from "@app/lib/reactions";

import { author, onePerson } from "./support/cobs";

const laptop = author("laptop");
const phone = author("phone");
const tablet = author("tablet", null);
const bob = author("bob");

const publicKey = laptop.did.replace("did:key:", "");
const personOf = onePerson(laptop, phone, tablet);

test("a reaction from this device is here, and can be removed", () => {
  const own = ownReaction([bob, laptop], publicKey, personOf);

  expect(own).toEqual({ here: true, elsewhere: [] });
  expect(onlyElsewhere(own)).toBe(false);
});

test("a reaction from another key of the user is theirs, named by that key's alias", () => {
  const own = ownReaction([bob, phone], publicKey, personOf);

  expect(own).toEqual({ here: false, elsewhere: ["phone"] });
  expect(onlyElsewhere(own)).toBe(true);
  expect(elsewhereHint(own)).toBe("You reacted from phone. Remove it there.");
});

test("a reaction from both keys is here and elsewhere", () => {
  const own = ownReaction([phone, laptop], publicKey, personOf);

  expect(own).toEqual({ here: true, elsewhere: ["phone"] });
  expect(onlyElsewhere(own)).toBe(false);
});

test("a key without an alias is named by its shortened form", () => {
  expect(ownReaction([tablet], publicKey, personOf).elsewhere).toEqual([
    "z6Mkta…tablet",
  ]);
});

test("a reaction from other people is not the user's", () => {
  expect(ownReaction([bob], publicKey, personOf)).toEqual({
    here: false,
    elsewhere: [],
  });
});

test("another key is someone else when every key is a person of its own", () => {
  expect(ownReaction([phone], publicKey, eachKeyAlone)).toEqual({
    here: false,
    elsewhere: [],
  });
});

test("nobody is the user without this device's key", () => {
  expect(ownReaction([laptop, phone], undefined, personOf)).toEqual({
    here: false,
    elsewhere: [],
  });
});
