// Whose a key is, by its DID. Two keys with the same answer belong to one
// person. `personOf` in `keyProfiles.svelte` answers from the profiles keys
// show as.
export type PersonOf = (did: string) => string;

// Every key is a person of its own: what a caller that knows of no profiles
// gets.
export const eachKeyAlone: PersonOf = did => did;

// `items` with those of one person together, people and their items in the
// order first seen. `didOf` gives the key an item is by.
export function byPerson<T>(
  items: T[],
  didOf: (item: T) => string,
  personOf: PersonOf,
): T[][] {
  const people = new Map<string, T[]>();
  for (const item of items) {
    const person = personOf(didOf(item));
    const theirs = people.get(person);

    if (theirs === undefined) people.set(person, [item]);
    else theirs.push(item);
  }

  return [...people.values()];
}

// Returns the keys in `dids` that belong to the same person as `did`, without
// `did` itself. If `did` is Eve's laptop key and `dids` holds her phone key
// and Bob's key, it returns the phone key. Returns an empty list if no other
// key in `dids` belongs to that person.
export function otherKeysOf(
  dids: string[],
  did: string,
  personOf: PersonOf,
): string[] {
  const person = personOf(did);

  return dids.filter(other => other !== did && personOf(other) === person);
}

// One entry of a list that groups the keys of each person. For Eve with two
// keys and Bob with one, the list looks like this:
//
//   Eve Adams      the heading, drawn above her first key
//       laptop     grouped: true,  heading: true
//       phone      grouped: true,  heading: false
//   Bob Marsh      grouped: false, heading: false
export interface Listed<T> {
  item: T;
  // True if the same person has more than one item in the list.
  grouped: boolean;
  // True for the first of those items. The person's name is drawn above it.
  heading: boolean;
}

// Reorders `items` so that the items of one person are next to each other,
// and sets `grouped` and `heading` on each.
//
// `personOfItem` returns an ID for the person an item belongs to. Items with
// the same ID are grouped. A group takes the position of its first item:
// [laptop, bob, phone] becomes [laptop, phone, bob] if laptop and phone are
// both Eve's.
//
// If every item belongs to a different person, the order does not change and
// both flags are false for every item.
export function listedByPerson<T>(
  items: T[],
  personOfItem: (item: T) => string,
): Listed<T>[] {
  return byPerson(items, personOfItem, person => person).flatMap(group =>
    group.map((item, index) => ({
      item,
      grouped: group.length > 1,
      heading: group.length > 1 && index === 0,
    })),
  );
}
