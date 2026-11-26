<script lang="ts">
  import type { SourceBaseRoute } from "@app/views/repo/router";

  import { createQuery } from "@radicle-gui/ui/lib/query.svelte";

  import { branchState } from "@app/lib/cobQueries";
  import { queryClient } from "@app/lib/query";

  import BranchStateDetails from "@app/components/BranchStateDetails.svelte";
  import HoverPopover from "@app/components/HoverPopover.svelte";
  import Icon from "@app/components/Icon.svelte";

  interface Props {
    baseRoute: SourceBaseRoute;
    rid: string;
    // A branch name without `refs/heads/`.
    branch: string;
  }

  const { baseRoute, rid, branch }: Props = $props();

  const query = createQuery(queryClient, () => branchState(rid, branch));
  const state = $derived(query.current.data ?? undefined);

  const label = $derived.by(() => {
    if (!state) {
      return undefined;
    }
    switch (state.agreement.status) {
      case "forked":
        return { text: "Diverged", icon: "warning", warn: true } as const;
      case "pending":
        return { text: "Pending", icon: "hourglass", warn: false } as const;
      case "noQuorum":
        return { text: "Unknown", icon: "help", warn: false } as const;
      case "agreed":
        return state.strayed.length > 0
          ? ({ text: "Diverged", icon: "warning", warn: false } as const)
          : undefined;
    }
  });
</script>

<style>
  .badge {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    height: 1.25rem;
    padding: 0 0.375rem;
    flex-shrink: 0;
    font: var(--txt-body-s-regular);
    border-radius: var(--border-radius-sm);
    background-color: var(--color-surface-alpha-mid);
    color: var(--color-text-secondary);
  }
  .badge.warn {
    background-color: var(--color-feedback-warning-bg);
    color: var(--color-feedback-warning-text);
  }
  /* HoverPopover's container is an inline-block, whose line box would push
     the badge off the centre line of the trigger. Neither it nor the wrapper
     needs a line box of its own. */
  .wrapper,
  .wrapper :global(.container) {
    display: inline-flex;
    align-items: center;
    line-height: 0;
  }
</style>

{#if state && label}
  <span class="wrapper">
    <HoverPopover nested placement="bottom-end" stylePadding="0.75rem">
      {#snippet toggle()}
        <span class="badge" class:warn={label.warn}>
          <Icon name={label.icon} />
          {label.text}
        </span>
      {/snippet}
      {#snippet popover()}
        <BranchStateDetails {baseRoute} {branch} {state} />
      {/snippet}
    </HoverPopover>
  </span>
{/if}
