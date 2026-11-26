import type { Author } from "@bindings/cob/Author";
import type { Thread } from "@bindings/cob/thread/Thread";

import type { ActivityItem } from "@app/lib/cobActivity";
import type { PersonOf } from "@app/lib/people";
import { eachKeyAlone } from "@app/lib/people";

export type TimelineEntry<A> =
  | { kind: "thread"; key: string; timestamp: number; thread: Thread }
  | {
      kind: "activity";
      key: string;
      timestamp: number;
      data: A;
      standalone: boolean;
    };

type ActivityEntry<A> = Extract<TimelineEntry<A>, { kind: "activity" }>;

export type Run<A> =
  | { kind: "thread"; entry: Extract<TimelineEntry<A>, { kind: "thread" }> }
  | { kind: "single"; entry: ActivityEntry<A>; repeatsAuthor: boolean }
  | {
      kind: "group";
      author: Author;
      /// Every key the run's entries are by, `author` first. More than one
      /// when the person acted from several devices.
      keys: Author[];
      entries: ActivityEntry<A>[];
      repeatsAuthor: boolean;
    };

/// Comment threads and activity in one list, oldest first.
export function mergeTimeline<A>(
  threads: Thread[],
  activity: ActivityItem<A>[],
): TimelineEntry<A>[] {
  return [
    ...threads.map(
      thread =>
        ({
          kind: "thread",
          key: thread.root.id,
          timestamp: thread.root.edits[0].timestamp,
          thread,
        }) satisfies TimelineEntry<A>,
    ),
    ...activity.map(
      item =>
        ({
          kind: "activity",
          key: item.key,
          timestamp: item.timestamp,
          data: item.data,
          standalone: item.standalone === true,
        }) satisfies TimelineEntry<A>,
    ),
  ].sort((a, b) => a.timestamp - b.timestamp);
}

/// Groups consecutive activity by the same person under one heading.
/// `personOf` says whose a key is, by its DID; left out, every key is a
/// person of its own.
///
/// A thread or a standalone entry breaks a run. A run only names its author
/// when the run before it was someone else's (`repeatsAuthor` is false), so the
/// same person's actions aren't re-attributed on the other side of their own
/// comment.
export function timelineRuns<A>(
  timeline: TimelineEntry<A>[],
  authorOf: (data: A) => Author | undefined = () => undefined,
  personOf: PersonOf = eachKeyAlone,
): Run<A>[] {
  const same = (a: Author | undefined, b: Author | undefined) =>
    a !== undefined && b !== undefined && personOf(a.did) === personOf(b.did);
  const entryAuthor = (entry: TimelineEntry<A>) =>
    entry.kind === "thread" ? entry.thread.root.author : authorOf(entry.data);
  const runAuthor = (run: Run<A>) => {
    if (run.kind === "thread") return run.entry.thread.root.author;
    if (run.kind === "single") return entryAuthor(run.entry);
    return run.author;
  };

  const result: Run<A>[] = [];
  for (const entry of timeline) {
    if (entry.kind === "thread") {
      result.push({ kind: "thread", entry });
      continue;
    }
    const author = entryAuthor(entry);
    const last = result[result.length - 1];
    const groupable =
      !entry.standalone && !(last?.kind === "single" && last.entry.standalone);
    if (
      groupable &&
      author &&
      last &&
      ((last.kind === "single" && same(entryAuthor(last.entry), author)) ||
        (last.kind === "group" && same(last.author, author)))
    ) {
      if (last.kind === "single") {
        const first = entryAuthor(last.entry) ?? author;

        result[result.length - 1] = {
          kind: "group",
          author: first,
          keys: first.did === author.did ? [first] : [first, author],
          entries: [last.entry, entry],
          repeatsAuthor: last.repeatsAuthor,
        };
      } else {
        last.entries.push(entry);
        if (!last.keys.some(key => key.did === author.did)) {
          last.keys.push(author);
        }
      }
    } else {
      result.push({ kind: "single", entry, repeatsAuthor: false });
    }
  }
  for (let i = 1; i < result.length; i++) {
    const run = result[i];
    if (run.kind === "thread") continue;
    run.repeatsAuthor = same(runAuthor(result[i - 1]), runAuthor(run));
  }
  return result;
}

/// A run's identity across updates, so that a thread keeps its open reply
/// draft when comments are added or removed around it.
export function runKey<A>(run: Run<A>): string {
  if (run.kind === "group") return `group:${run.entries[0].key}`;
  return `${run.kind}:${run.entry.key}`;
}
