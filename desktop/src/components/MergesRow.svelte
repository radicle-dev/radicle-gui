<script lang="ts">
  import type { DelegateMerge } from "@bindings/cob/patch/DelegateMerge";
  import type { Merges } from "@bindings/cob/patch/Merges";

  import { mergedElsewhere } from "@app/lib/merge";
  import { authorForNodeId } from "@app/lib/utils";

  import Icon from "@app/components/Icon.svelte";
  import NodeId from "@app/components/NodeId.svelte";

  // The merges of the delegates of a target branch that more than one of them
  // has to merge, and how a merge of the selected revision adds to them.
  interface Props {
    merges: Merges;
    revisionId: string;
    // The 1-based position of each revision in the patch's timeline.
    numbers: Record<string, number>;
    // Whether the local key's merge would add to a merge of the patch.
    cosign: boolean;
    onSelectRevision: (revisionId: string) => void;
  }

  const { merges, revisionId, numbers, cosign, onSelectRevision }: Props =
    $props();

  const revisionNumber = $derived(numbers[revisionId]);
  const mergedHere = $derived(
    merges.delegates.filter(d => d.revision === revisionId),
  );
  const elsewhere = $derived(mergedElsewhere(merges, revisionId));
</script>

<style>
  .merges {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.375rem 0.5rem;
    min-height: 2rem;
  }
  .merges-count {
    color: var(--color-text-tertiary);
  }
  .delegate {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    height: 1.5rem;
    padding: 0 0.375rem;
    border: 1px solid var(--color-border-subtle);
    border-radius: var(--border-radius-sm);
    font: var(--txt-body-s-regular);
    color: var(--color-text-tertiary);
  }
  .delegate.merged {
    color: var(--color-text-primary);
  }
  .delegate .done {
    display: inline-flex;
    color: var(--color-feedback-success-text);
  }
  .delegate-revision {
    font: var(--txt-code-regular);
  }
  /* Room for the borders of chips when the text wraps. */
  .with-chips {
    line-height: 1.5rem;
  }
  .link {
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    color: inherit;
    text-decoration: underline;
    cursor: pointer;
  }
  .link:hover {
    color: var(--color-text-brand);
  }
</style>

{#snippet names(delegates: DelegateMerge[])}
  {#each delegates as d, i (d.author.did)}
    {#if i > 0}{i === delegates.length - 1 ? " and " : ", "}{/if}<NodeId
      {...authorForNodeId(d.author)}
      inline />
  {/each}
{/snippet}

<div class="merges">
  <span>
    Merged
    <span class="merges-count">
      {mergedHere.length} of {merges.threshold}
    </span>
  </span>
  {#each merges.delegates as d (d.author.did)}
    {@const here = d.revision === revisionId}
    {@const other = d.revision !== undefined && !here}
    <span
      class="delegate"
      class:merged={here}
      title={here
        ? `Merged revision r${revisionNumber}`
        : other
          ? `Merged revision r${numbers[d.revision!]}`
          : "Not merged yet"}>
      <NodeId {...authorForNodeId(d.author)} />
      {#if here}
        <span class="done"><Icon name="checkmark" /></span>
      {:else if other}
        <span class="delegate-revision">r{numbers[d.revision!]}</span>
      {/if}
    </span>
  {/each}
</div>
{#if mergedHere.length > 0 && !cosign}
  <span class="with-chips">
    {@render names(mergedHere)} merged revision r{revisionNumber}. Your merge
    makes it
    {mergedHere.length + 1} of {merges.threshold}.
  </span>
{/if}
{#each elsewhere as group (group.id)}
  {@const merge = group.delegates.length === 1 ? "merge" : "merges"}
  <span class="with-chips">
    {@render names(group.delegates)} merged revision r{numbers[group.id]}.
    Merging this revision instead won't count towards their {merge}.
    <button
      class="link"
      title="Choose this revision"
      onclick={() => onSelectRevision(group.id)}>
      Pick revision r{numbers[group.id]}
    </button>
    to complete it.
  </span>
{/each}
