<script lang="ts">
  import type { AdoptCommit } from "@bindings/repo/AdoptCommit";

  import ModalCommitLink from "@app/components/ModalCommitLink.svelte";

  // The commits that adopting a delegate's branch takes on or drops.
  interface Props {
    rid: string;
    commits: AdoptCommit[];
    // How many more commits there are than those listed.
    more: number;
  }

  const { rid, commits, more }: Props = $props();
</script>

<style>
  .commits {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    margin: 0;
    padding: 0.5rem 0.75rem;
    list-style: none;
    max-height: 14rem;
    overflow-y: auto;
    border-radius: var(--border-radius-sm);
    background-color: var(--color-surface-subtle);
  }
  .commits li {
    display: flex;
    gap: 0.5rem;
    min-width: 0;
  }
  .summary {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--color-text-primary);
  }
</style>

<ul class="commits">
  {#each commits as commit (commit.id)}
    <li>
      <ModalCommitLink {rid} commit={commit.id} />
      <span class="summary" title={commit.summary}>{commit.summary}</span>
    </li>
  {/each}
  {#if more > 0}
    <li>and {more} more</li>
  {/if}
</ul>
