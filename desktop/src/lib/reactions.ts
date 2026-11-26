import type { Author } from "@bindings/cob/Author";

import type { PersonOf } from "@app/lib/people";
import { otherKeysOf } from "@app/lib/people";
import { didFromPublicKey, publicKeyFromDid, truncateId } from "@app/lib/utils";

// Says which of the user's keys left one reaction.
export interface OwnReaction {
  // True if this device's key reacted. Only that reaction can be removed
  // here, because a key can only remove its own reaction.
  here: boolean;
  // The user's other keys that reacted. Each is given by its alias, or by
  // its shortened key if it has no alias.
  elsewhere: string[];
}

// Returns which of the user's keys are among `authors`, the keys that left
// a reaction. `publicKey` is this device's key. Without it, the result says
// that the user did not react.
export function ownReaction(
  authors: Author[],
  publicKey: string | undefined,
  personOf: PersonOf,
): OwnReaction {
  if (!publicKey) return { here: false, elsewhere: [] };

  const did = didFromPublicKey(publicKey);
  const others = otherKeysOf(
    authors.map(author => author.did),
    did,
    personOf,
  );

  return {
    here: authors.some(author => author.did === did),
    elsewhere: authors
      .filter(author => others.includes(author.did))
      .map(author => author.alias ?? truncateId(publicKeyFromDid(author.did))),
  };
}

// Returns true if the user reacted from other keys of theirs and not from
// this device's key. This device cannot remove that reaction, and adding its
// own would show nothing new.
export function onlyElsewhere(own: OwnReaction): boolean {
  return !own.here && own.elsewhere.length > 0;
}

// Returns the tooltip text for a reaction that only the user's other keys
// left.
export function elsewhereHint(own: OwnReaction): string {
  return `You reacted from ${own.elsewhere.join(", ")}. Remove it there.`;
}
