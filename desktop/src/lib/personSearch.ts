import type { AliasSuggestion } from "@bindings/cob/AliasSuggestion";

import { cachedSearchAliases, searchPeopleNamed } from "@app/lib/invoke";
import { keysNamed } from "@app/lib/keyProfiles.svelte";

// The people `query` finds, best match first: those the node knows by an
// alias that matches and those whose profile's display name matches, without
// the blocked ones. One backend call. Without a name match, which is always
// the case with the lab off, it is the search by alias, cached as before.
// If the search with names fails it falls back to the search by alias, and
// rejects only if that does.
export async function searchPeople(query: string): Promise<AliasSuggestion[]> {
  const named = keysNamed(query);

  if (named.length > 0) {
    try {
      return await searchPeopleNamed(query, named);
    } catch (error) {
      console.warn("Not able to search people by name", error);
    }
  }

  return cachedSearchAliases(query);
}
