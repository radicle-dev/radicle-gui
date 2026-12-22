<script lang="ts" module>
  import { SvelteMap } from "svelte/reactivity";

  export interface FetchResult {
    reached: boolean;
    complete: boolean;
  }

  interface Outcome {
    result?: FetchResult;
    error?: string;
  }

  // Kept apart from the component, as a fetch can outlast the popover that
  // shows it.
  const outcomes = new SvelteMap<string, Outcome>();

  // The outcome of the last fetch for `key`, once it is done.
  export function lastFetch(key: string): Outcome | undefined {
    return outcomes.get(key);
  }
</script>

<script lang="ts">
  import type { Author } from "@bindings/cob/Author";

  import { nodeRunning } from "@app/lib/events";
  import {
    afterOthersFetch,
    fetchRepoOnce,
    repoFetching,
  } from "@app/lib/repoFetch.svelte";

  import Button from "@app/components/Button.svelte";
  import Spinner from "@app/components/Spinner.svelte";

  interface Props {
    rid: string;
    // What the fetch is for, such as an object, to keep its outcome by.
    key: string;
    people: Author[];
    toFollow: boolean;
    // Follows those of `follow` still missing where needed, then fetches.
    run: (follow: string[]) => Promise<FetchResult>;
    // Another view's fetch of the repository was running and has finished.
    onJoined?: () => void;
  }

  const { rid, key, people, toFollow, run, onJoined }: Props = $props();

  const fetching = $derived(repoFetching(rid));
  const result = $derived(outcomes.get(key)?.result);
  const error = $derived(outcomes.get(key)?.error);
  let started = false;

  // An outcome is about who was missing then.
  let shownFor: { key: string; people: string } | undefined;
  $effect(() => {
    const now = { key, people: people.map(person => person.did).join(",") };
    if (shownFor?.key === now.key && shownFor.people !== now.people) {
      outcomes.delete(now.key);
    }
    shownFor = now;
  });

  afterOthersFetch(
    () => rid,
    () => started,
    () => onJoined?.(),
  );

  async function start() {
    const startedFor = key;
    outcomes.delete(startedFor);
    started = true;
    try {
      // Only who is shown is followed, not whoever is missing by now.
      const done = await fetchRepoOnce(rid, () =>
        run(people.map(person => person.did)),
      );
      if (done) outcomes.set(startedFor, { result: done });
    } catch (e) {
      outcomes.set(startedFor, {
        error: e instanceof Error ? e.message : String(e),
      });
    } finally {
      started = false;
    }
  }
</script>

<style>
  .fetch {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }
  .secondary {
    color: var(--color-text-secondary);
  }
</style>

<div class="fetch">
  <div class="actions">
    <Button
      variant="secondary"
      disabled={fetching || (!toFollow && !$nodeRunning)}
      onclick={start}>
      {#if fetching}
        {toFollow ? "Following" : "Fetching"}
        <Spinner />
      {:else if toFollow}
        Follow and fetch
      {:else}
        Fetch missing references
      {/if}
    </Button>
    {#if !$nodeRunning && !toFollow}
      <span class="secondary">Start your node to fetch.</span>
    {/if}
  </div>
  {#if toFollow}
    <span class="secondary">
      This repository only fetches from people you follow and its delegates.
      Once you follow them, your node fetches their references too.
    </span>
  {/if}
  {#if error}
    <span>{error}</span>
  {:else if result && !result.reached && !$nodeRunning}
    <span class="secondary">
      Your node fetches their references once it is running.
    </span>
  {:else if result && !result.reached}
    <span class="secondary">
      None of the seeds that have this repository could be reached. Check that
      your node is connected to the network, then try again.
    </span>
  {:else if result && !result.complete}
    <span class="secondary">
      None of the seeds this node could reach had everything that is missing.
      Try again later.
    </span>
  {/if}
</div>
