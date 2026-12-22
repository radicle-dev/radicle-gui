<script lang="ts">
  import type { CobHealth } from "@bindings/cob/CobHealth";
  import type { CobHealthFetch } from "@bindings/cob/CobHealthFetch";

  import { invoke } from "@app/lib/invoke";
  import * as router from "@app/lib/router";
  import { formatOid, publicKeyFromDid } from "@app/lib/utils";

  import FetchMissing from "@app/components/FetchMissing.svelte";
  import Icon from "@app/components/Icon.svelte";
  import NodeId from "@app/components/NodeId.svelte";
  import Popover from "@app/components/Popover.svelte";
  import WarningChip from "@app/components/WarningChip.svelte";

  interface Props {
    rid: string;
    kind: "issue" | "patch";
    health: CobHealth;
  }

  const { rid, kind, health }: Props = $props();

  const count = $derived(health.hidden.length);
  const noun = $derived(
    kind === "patch"
      ? count === 1
        ? "patch"
        : "patches"
      : count === 1
        ? "issue"
        : "issues",
  );
  const people = $derived(
    health.hidden
      .flatMap(cob => cob.missing)
      .filter(
        (person, i, all) => all.findIndex(p => p.did === person.did) === i,
      ),
  );

  async function fetchMissing(follow: string[]) {
    const outcome = await invoke<CobHealthFetch>("fetch_cob_health", {
      rid,
      kind,
      follow,
    });
    return {
      reached: outcome.reached,
      complete: outcome.health.hidden.length === 0,
    };
  }

  function open(id: string) {
    void router.push(
      kind === "patch"
        ? {
            resource: "repo.patch",
            rid,
            patch: id,
            status: undefined,
            reviewId: undefined,
          }
        : { resource: "repo.issue", rid, issue: id, status: "all" },
    );
  }
</script>

<style>
  .intro {
    color: var(--color-text-primary);
  }
  .details {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    width: 30rem;
    padding: 1rem;
    border-radius: var(--border-radius-md);
    border: 1px solid var(--color-border-subtle);
    background-color: var(--color-surface-canvas);
  }
  /* About five rows before it scrolls. */
  .items {
    display: flex;
    flex-direction: column;
    max-height: 11.5rem;
    overflow-y: auto;
    border: 1px solid var(--color-border-subtle);
    border-radius: var(--border-radius-sm);
  }
  .item {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-shrink: 0;
    height: 2.25rem;
    padding: 0 0.75rem;
    border: none;
    border-bottom: 1px solid var(--color-border-subtle);
    background: none;
    color: var(--color-text-primary);
    text-align: left;
    cursor: pointer;
  }
  .item:last-child {
    border-bottom: none;
  }
  .item:hover {
    background-color: var(--color-surface-subtle);
  }
  .item-title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .id {
    font: var(--txt-code-regular);
    color: var(--color-text-tertiary);
  }
  .people {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.25rem 0.75rem;
  }
  .secondary {
    color: var(--color-text-secondary);
  }
</style>

{#if count > 0}
  <Popover placement="bottom-end">
    {#snippet toggle(onclick)}
      <WarningChip
        {onclick}
        title={`${count} ${noun} can't be shown because none of ${count === 1 ? "its" : "their"} changes can be verified`}>
        {count}
        {noun} hidden
      </WarningChip>
    {/snippet}
    {#snippet popover()}
      <div class="details txt-body-m-regular">
        <span class="intro">
          {count === 1 ? "This" : "These"}
          {noun} can't be shown because none of {count === 1 ? "its" : "their"} changes
          can be verified.
        </span>
        <div class="items">
          {#each health.hidden as cob (cob.id)}
            <button
              class="item txt-body-m-regular"
              onclick={() => open(cob.id)}>
              <Icon name={kind} />
              <span class="item-title">
                <span class="id">{formatOid(cob.id)}</span>
              </span>
            </button>
          {/each}
        </div>
        <div class="people">
          <span class="secondary">Missing signed references from</span>
          {#each people as person (person.did)}
            <NodeId
              publicKey={publicKeyFromDid(person.did)}
              alias={person.alias} />
          {/each}
        </div>
        <FetchMissing
          {rid}
          key={`${rid}:${kind}:hidden`}
          {people}
          toFollow={health.toFollow}
          run={fetchMissing} />
      </div>
    {/snippet}
  </Popover>
{/if}
