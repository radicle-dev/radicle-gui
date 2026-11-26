import type { KeyProfiles } from "@bindings/actor/KeyProfiles";
import type { ShownProfile } from "@bindings/actor/ShownProfile";
import type { Author } from "@bindings/cob/Author";
import type { NamedKey } from "@bindings/cob/NamedKey";
import type { Query } from "@radicle-gui/ui/lib/query.svelte";

import { createQuery } from "@radicle-gui/ui/lib/query.svelte";

import { keyProfiles } from "@app/lib/cobQueries";
import { labs } from "@app/lib/labs";
import { matchesName } from "@app/lib/nameMatch";
import { byPerson } from "@app/lib/people";
import { queryClient } from "@app/lib/query";
import { didFromPublicKey, publicKeyFromDid, truncateId } from "@app/lib/utils";

// One observer for every key on the page, for as long as the app runs. Its
// options follow the lab, so that turning the lab on finds the query in the
// cache again: one that nothing observed for a while is dropped from it, and
// no change would reach an observer still holding the dropped one.
let query: Query<KeyProfiles>;
$effect.root(() => {
  query = createQuery(queryClient, () => ({
    ...keyProfiles(),
    enabled: labs.actorRepos,
  }));

  // Observed for as long as the lab is on, whether or not a key is on the
  // page, so that the profiles are loaded and current when one is.
  $effect(() => {
    if (labs.actorRepos) void query.current;
  });
});

// The profile `key` shows as in place of its alias, read from the cache
// without waiting; `key` is a public key or its DID. Undefined with the lab
// off, until the profiles have loaded, when loading them failed, and for a
// key whose actor has no profile to show or that no actor or more than one
// binds; the alias shows then.
export function profileOf(key: string): ShownProfile | undefined {
  if (!labs.actorRepos) return undefined;

  const { data } = query.current;
  const rid = data?.keys[didFromPublicKey(publicKeyFromDid(key))];

  return rid === undefined ? undefined : data?.profiles[rid];
}

// The display name of the profile that `key` (a public key or its DID)
// belongs to. Undefined when the key has no profile to show; the caller
// then shows the alias.
export function profileName(key: string): string | undefined {
  return profileOf(key)?.profile.displayName;
}

// The person `key` (a public key or its DID) is: the ID of the profile it
// shows as, else its own DID. Two keys with the same answer belong to
// one person; a key that shows as no profile is a person of its own.
export function personOf(key: string): string {
  return profileOf(key)?.rid ?? didFromPublicKey(publicKeyFromDid(key));
}

// Every key of the person `key` (a public key or its DID) is, by DID, `key`'s
// own among them: the keys that show as the same profile. Empty when `key`
// shows as no profile. Read from the cache without waiting; walks every key
// that shows as a profile.
export function keysOf(key: string): string[] {
  const rid = profileOf(key)?.rid;
  const { data } = query.current;
  if (rid === undefined || data === undefined) return [];

  return Object.entries(data.keys).flatMap(([did, bound]) =>
    bound === rid ? [did] : [],
  );
}

// `authors` with the keys of one person together, people and their keys in
// the order first seen. A key listed twice is kept once.
export function peopleOf(authors: Author[]): Author[][] {
  const once = authors.filter(
    (author, index) =>
      authors.findIndex(other => other.did === author.did) === index,
  );

  return byPerson(once, author => author.did, personOf);
}

// The most keys `keysNamed` returns: more than a list of suggestions shows.
const NAMED_KEYS_LIMIT = 200;

// The keys whose profile's display name matches `text`, each by its DID with
// that name; at most 200 of them. Empty for empty text, with the lab off and
// until the profiles have loaded. Read from the cache without waiting; walks
// every key that shows as a profile.
export function keysNamed(text: string): NamedKey[] {
  if (text.trim() === "" || !labs.actorRepos) return [];

  const { data } = query.current;
  if (data === undefined) return [];

  return Object.entries(data.keys)
    .flatMap(([did, rid]) => {
      const name = data.profiles[rid]?.profile.displayName;

      return name !== undefined && matchesName(text, name)
        ? [{ did, name }]
        : [];
    })
    .slice(0, NAMED_KEYS_LIMIT);
}

// The name an author shows under wherever it is plain text: the profile's
// display name, else the alias, else the shortened key.
export function authorName(author: { did: string; alias?: string }): string {
  return (
    profileName(author.did) ??
    author.alias ??
    truncateId(publicKeyFromDid(author.did))
  );
}

// Returns the text for one key where the key itself matters, for example
// `Eve Adams · eve`. `alias` is the key's alias, or the shortened key if it
// has none. Two keys of one profile share the profile's name, so the alias
// tells them apart. Returns `alias` alone if the key has no profile to show.
export function keyLabel(key: string, alias: string): string {
  const name = profileName(key);

  return name === undefined ? alias : `${name} · ${alias}`;
}
