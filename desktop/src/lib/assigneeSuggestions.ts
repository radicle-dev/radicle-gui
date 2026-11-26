import type { AliasSuggestion } from "@bindings/cob/AliasSuggestion";
import type { Author } from "@bindings/cob/Author";

import { matchesName } from "@app/lib/nameMatch";

export interface AssigneeSuggestion {
  did: string;
  alias?: string;
  badge?: "delegate" | "following" | "you";
}

// `name` is the name the key shows under besides its alias, if it has one.
export function matchesAssignee(
  query: string,
  { did, alias }: { did: string; alias?: string },
  name?: string,
): boolean {
  const needle = query.trim().toLowerCase();
  const key = needle.replace(/^did:key:/, "");

  return (
    did
      .replace(/^did:key:/, "")
      .toLowerCase()
      .startsWith(key) ||
    (alias?.toLowerCase().includes(needle) ?? false) ||
    (name !== undefined && matchesName(query, name))
  );
}

export function rankAssigneeSuggestions({
  query,
  aliases,
  delegates,
  assignees,
  limit,
  nameOf = () => undefined,
}: {
  query: string;
  aliases: AliasSuggestion[];
  delegates: Author[];
  assignees: Author[];
  limit: number;
  // The name a key shows under besides its alias.
  nameOf?: (did: string) => string | undefined;
}): AssigneeSuggestion[] {
  const assigned = new Set(assignees.map(({ did }) => did));
  const seen = new Set<string>();

  const matchingDelegates = delegates.filter(delegate =>
    matchesAssignee(query, delegate, nameOf(delegate.did)),
  );

  const rows = [...matchingDelegates, ...aliases].flatMap(author => {
    if (assigned.has(author.did) || seen.has(author.did)) return [];
    seen.add(author.did);
    const match = aliases.find(({ did }) => did === author.did);
    const badge: AssigneeSuggestion["badge"] = match?.isSelf
      ? "you"
      : delegates.some(({ did }) => did === author.did)
        ? "delegate"
        : match?.followed
          ? "following"
          : undefined;

    return [{ did: author.did, alias: author.alias, badge }];
  });

  // A row that shows a name, its alias or its profile's, comes before one
  // that shows only a key.
  const named = (row: AssigneeSuggestion) =>
    row.alias !== undefined || nameOf(row.did) !== undefined;
  const others = rows.filter(
    row => row.badge !== "you" && row.badge !== "delegate",
  );

  return [
    ...rows.filter(row => row.badge === "you"),
    ...rows.filter(row => row.badge === "delegate"),
    ...others.filter(row => named(row)),
    ...others.filter(row => !named(row)),
  ].slice(0, limit);
}
