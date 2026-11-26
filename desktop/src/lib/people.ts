// Whose a key is, by its DID. Two keys with the same answer are one person's
// devices. `personOf` in `keyProfiles.svelte` answers from the profiles keys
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
