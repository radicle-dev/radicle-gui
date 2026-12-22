import { SvelteMap } from "svelte/reactivity";

// Fetches of missing references by repository, shared by every view that
// offers one, so that each shows it and none starts a second.
const running = new SvelteMap<string, Promise<unknown>>();

export function repoFetching(rid: string): boolean {
  return running.has(rid);
}

// Calls `done` when a fetch of `rid` that this view didn't start finishes, so
// it can check whether that brought in what it is missing. `mine` tells
// whether the view started the fetch that is running.
export function afterOthersFetch(
  rid: () => string,
  mine: () => boolean,
  done: () => void,
) {
  let was = false;
  let others = false;
  let watched: string | undefined;
  $effect(() => {
    const current = rid();
    const now = running.has(current);
    // A fetch of another repository says nothing about this one.
    if (current !== watched) {
      watched = current;
      was = now;
      others = now && !mine();
      return;
    }
    if (now && !was) others = !mine();
    if (was && !now && others) done();
    was = now;
  });
}

// Runs `fetch` for `rid`, or waits for the fetch already running for it and
// returns `undefined`, as its outcome belongs to the view that started it.
export async function fetchRepoOnce<T>(
  rid: string,
  fetch: () => Promise<T>,
): Promise<T | undefined> {
  const current = running.get(rid);
  if (current) {
    await current.catch(() => undefined);
    return undefined;
  }
  const promise = fetch();
  running.set(rid, promise);
  try {
    return await promise;
  } finally {
    running.delete(rid);
  }
}
