import type { Author } from "@bindings/cob/Author";

import fuzzysort from "fuzzysort";

interface Searchable {
  id: string;
  title: string;
  labels: string[];
  assignees: Author[];
  author: Author;
}

// `nameOf` gives the name a key shows under besides its alias, so that the
// name a row shows finds it too.
export function searchCobs<T extends Searchable>(
  query: string,
  cobs: T[],
  nameOf: (did: string) => string | undefined = () => undefined,
): T[] {
  const index = cobs.map(cob => ({
    cob,
    id: cob.id,
    title: cob.title,
    labels: cob.labels.join(" "),
    assignees: cob.assignees.map(a => a.alias ?? "").join(" "),
    author: cob.author.alias ?? "",
    assigneeNames: cob.assignees.map(a => nameOf(a.did) ?? "").join(" "),
    authorName: nameOf(cob.author.did) ?? "",
  }));
  return fuzzysort
    .go(query, index, {
      keys: [
        "title",
        "labels",
        "assignees",
        "author",
        "assigneeNames",
        "authorName",
        "id",
      ],
      threshold: 0.5,
      all: true,
    })
    .map(result => result.obj.cob);
}
