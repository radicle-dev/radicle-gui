<script lang="ts">
  import type { SourceBaseRoute } from "@app/views/repo/router";

  import { createQuery } from "@radicle-gui/ui/lib/query.svelte";

  import { takeBranchStateRequest } from "@app/lib/branchStateRequest";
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

  let hoverPopover: ReturnType<typeof HoverPopover> | undefined = $state();

  const query = createQuery(queryClient, () => branchState(rid, branch));
  const branchStateData = $derived(query.current.data ?? undefined);

  const label = $derived.by(() => {
    if (!branchStateData) {
      return undefined;
    }
    switch (branchStateData.agreement.status) {
      case "forked":
        return { text: "Diverged", icon: "warning", warn: true } as const;
      case "pending":
        return { text: "Pending", icon: "hourglass", warn: false } as const;
      case "noQuorum":
        return { text: "Unknown", icon: "help", warn: false } as const;
      case "agreed":
        return branchStateData.strayed.length > 0
          ? ({ text: "Diverged", icon: "warning", warn: false } as const)
          : undefined;
    }
  });

  // Opens the popover once if a link to the branch asked for it, such as the
  // Merge popover of a patch whose target the delegates don't agree on.
  $effect(() => {
    if (hoverPopover && takeBranchStateRequest(rid, branch)) {
      hoverPopover.pin();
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

{#if branchStateData && label}
  <span class="wrapper">
    <HoverPopover
      bind:this={hoverPopover}
      nested
      placement="bottom-end"
      stylePadding="0.75rem">
      {#snippet toggle()}
        <span class="badge" class:warn={label.warn}>
          <Icon name={label.icon} />
          {label.text}
        </span>
      {/snippet}
      {#snippet popover(close)}
        <BranchStateDetails
          {baseRoute}
          {rid}
          {branch}
          state={branchStateData}
          {close} />
      {/snippet}
    </HoverPopover>
  </span>
{/if}
