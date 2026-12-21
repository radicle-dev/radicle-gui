<script lang="ts">
  import type { FetchOutcome } from "@bindings/repo/FetchOutcome";
  import type { UnloadableRepo } from "@bindings/repo/UnloadableRepo";

  import { onDestroy } from "svelte";

  import { nodeRunning } from "@app/lib/events";
  import { invoke } from "@app/lib/invoke";
  import {
    afterOthersFetch,
    fetchRepoOnce,
    repoFetching,
  } from "@app/lib/repoFetch.svelte";
  import * as router from "@app/lib/router";
  import { formatRepositoryId, publicKeyFromDid } from "@app/lib/utils";

  import Button from "@app/components/Button.svelte";
  import ConfirmDeleteButton from "@app/components/ConfirmDeleteButton.svelte";
  import CopyableId from "@app/components/CopyableId.svelte";
  import Icon from "@app/components/Icon.svelte";
  import NodeId from "@app/components/NodeId.svelte";
  import Spinner from "@app/components/Spinner.svelte";
  import Layout from "@app/views/repo/Layout.svelte";

  interface Props {
    rid: string;
    repo: UnloadableRepo | null;
  }

  const { rid, repo: initialRepo }: Props = $props();

  // svelte-ignore state_referenced_locally
  let repo: UnloadableRepo | null = $state(initialRepo);
  const fetching = $derived(repoFetching(rid));
  let fetched = $state(false);
  let reached = $state(false);
  // svelte-ignore state_referenced_locally
  let damaged = $state(initialRepo?.damaged ?? false);
  let error: string | undefined = $state(undefined);

  let started = false;

  let destroyed = false;
  onDestroy(() => {
    destroyed = true;
  });

  async function show(next: UnloadableRepo | null) {
    if (destroyed) return;
    repo = next;
    damaged = repo?.damaged ?? false;
    if (repo === null) {
      await router.push({ resource: "repo.home", rid });
    }
  }

  // Another view's fetch of this repository may have repaired it.
  afterOthersFetch(
    () => rid,
    () => started,
    () => {
      invoke<UnloadableRepo | null>("unloadable_repo", { rid })
        .then(show)
        .catch(console.error);
    },
  );

  async function fetchMissing() {
    error = undefined;
    started = true;
    try {
      const outcome = await fetchRepoOnce(rid, () =>
        invoke<FetchOutcome>("fetch_unloadable_repo", { rid }),
      );
      if (outcome) {
        fetched = true;
        reached = outcome.reached;
        await show(outcome.repo ?? null);
      }
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      started = false;
    }
  }

  async function reclone() {
    error = undefined;
    try {
      await invoke("reclone_unloadable_repo", { rid });
      await router.push({ resource: "inbox" });
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }
</script>

<style>
  .content {
    display: grid;
    place-items: center;
    height: 100%;
  }
  .inner {
    display: flex;
    flex-direction: column;
    gap: 1.5rem;
    padding: 1rem;
    width: min(100%, 48rem);
    margin-bottom: 3rem;
  }
  .heading {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font: var(--txt-heading-l);
    color: var(--color-text-primary);
  }
  .heading .icon {
    display: flex;
    color: var(--color-feedback-warning-text);
  }
  .section {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  .label {
    font: var(--txt-body-m-semibold);
    color: var(--color-text-primary);
  }
  .body {
    font: var(--txt-body-l-regular);
    color: var(--color-text-primary);
  }
  .text {
    font: var(--txt-body-m-regular);
    color: var(--color-text-primary);
  }
  .secondary {
    font: var(--txt-body-m-regular);
    color: var(--color-text-secondary);
  }
  .selectable {
    -webkit-user-select: text;
    user-select: text;
  }
  .reason {
    font: var(--txt-body-m-regular);
    color: var(--color-text-secondary);
    overflow-wrap: anywhere;
  }
  .reason code {
    font: var(--txt-code-regular);
    font-size: inherit;
    background-color: var(--color-surface-subtle);
    padding: 0.125rem 0.25rem;
  }
  .founder-badge {
    color: var(--color-text-brand);
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    font: var(--txt-body-m-regular);
  }
  .people {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 1rem;
  }
  .error {
    color: var(--color-feedback-error-text);
  }
</style>

<Layout>
  <div class="content">
    <div class="inner">
      <div class="section">
        <div class="heading">
          <span class="icon"><Icon name="warning" /></span>
          {repo?.name ?? formatRepositoryId(rid)}
        </div>
        <CopyableId id={rid}>{rid}</CopyableId>
      </div>

      {#if repo === null}
        <div class="body">This repository loads now.</div>
      {:else}
        {#if damaged}
          <div class="body">
            This repository can't be shown because your copy of it is damaged.
            Fetching can't repair it.
            {#if repo.localData}
              Your copy holds your own data, so it isn't offered for deletion.
              Back up its folder in your Radicle storage before repairing it
              with the CLI.
            {:else}
              Nothing of yours is in it, so you can delete it and fetch it
              again.
            {/if}
          </div>
        {:else if repo.missing.length > 0}
          <div class="body">
            This repository can't be shown because its identity can't be
            verified. Verifying it takes the signed references of every person
            who changed it, and some of them are missing on this device.
          </div>
        {:else}
          <div class="body">
            This repository can't be shown because it wasn't completely fetched.
            Fetching it again should fix this.
          </div>
        {/if}

        {#if repo.description || repo.founder}
          <div class="section">
            <div class="label">Known from the repository ID</div>
            {#if repo.description}
              <div class="text selectable">{repo.description}</div>
            {/if}
            {#if repo.founder}
              <div class="text global-flex">
                Created by
                <NodeId
                  inline
                  publicKey={publicKeyFromDid(repo.founder.did)}
                  alias={repo.founder.alias} />
              </div>
            {/if}
            <div class="secondary">
              This comes from the first version of the repository's identity. It
              is authentic but may be out of date.
            </div>
          </div>
        {/if}

        {#if repo.missing.length > 0 && !damaged}
          <div class="section">
            <div class="label">Missing signed references</div>
            <div class="people">
              {#each repo.missing as person (person.did)}
                <div class="global-flex">
                  <NodeId
                    publicKey={publicKeyFromDid(person.did)}
                    alias={person.alias} />
                  {#if person.did === repo.founder?.did}
                    <span class="founder-badge">
                      <Icon name="badge" />
                      founder
                    </span>
                  {/if}
                </div>
              {/each}
            </div>
          </div>
        {/if}

        <div class="section">
          {#if damaged && !repo.localData}
            <div class="actions">
              <ConfirmDeleteButton
                noun="repository"
                label="Delete and fetch again"
                question="Delete your copy and fetch it again?"
                note="Your copy has no changes of yours, so it is safe to delete. The repository shows under Fetching until it arrives."
                toggleVariant="secondary"
                placement="bottom-start"
                disabled={!$nodeRunning}
                onDelete={reclone} />
              {#if !$nodeRunning}
                <span class="secondary">Start your node to fetch.</span>
              {/if}
            </div>
          {:else if !damaged}
            <div class="actions">
              <Button
                variant="secondary"
                disabled={fetching || !$nodeRunning}
                onclick={fetchMissing}>
                {#if fetching}
                  Fetching
                  <Spinner />
                {:else if repo.missing.length > 0}
                  Fetch missing references
                {:else}
                  Fetch again
                {/if}
              </Button>
              {#if !$nodeRunning}
                <span class="secondary">Start your node to fetch.</span>
              {/if}
            </div>
            {#if fetched && !error && !reached}
              <div class="secondary">
                None of the seeds that have this repository could be reached.
                Check that your node is connected to the network, then try
                again. If you don't need it, right-click it in the sidebar to
                unseed it.
              </div>
            {:else if fetched && !error}
              <div class="secondary">
                {#if repo.missing.length > 0}
                  None of the seeds this node could reach had everything that is
                  missing. Try again later, when a seed that has their
                  references is online. If you don't need it, right-click it in
                  the sidebar to unseed it.
                {:else}
                  Fetching didn't fix it. Try again later. If you don't need it,
                  right-click it in the sidebar to unseed it.
                {/if}
              </div>
            {/if}
          {/if}
          {#if error}
            <div class="secondary error">{error}</div>
          {/if}
        </div>

        <div class="section">
          <div class="label">Details</div>
          <div class="reason selectable">
            {#each repo.reason.split("`") as part, i}
              {#if i % 2 === 1}<code>{part}</code>{:else}{part}{/if}
            {/each}
          </div>
        </div>
      {/if}
    </div>
  </div>
</Layout>
