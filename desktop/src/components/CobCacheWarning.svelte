<script lang="ts">
  import type { CacheEvent } from "@bindings/cob/CacheEvent";

  import Button from "@app/components/Button.svelte";
  import Icon from "@app/components/Icon.svelte";
  import Popover from "@app/components/Popover.svelte";
  import Spinner from "@app/components/Spinner.svelte";
  import WarningChip from "@app/components/WarningChip.svelte";

  interface Props {
    noun: string;
    cacheState: CacheEvent | undefined;
    onRebuild: () => Promise<void>;
  }

  const { noun, cacheState, onRebuild }: Props = $props();
</script>

<style>
  .details {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    width: 24rem;
    padding: 1rem;
    border-radius: var(--border-radius-md);
    border: 1px solid var(--color-border-subtle);
    background-color: var(--color-surface-canvas);
    color: var(--color-text-primary);
  }
  .actions {
    display: flex;
  }
</style>

<Popover placement="bottom-end">
  {#snippet toggle(onclick)}
    <WarningChip {onclick} title="Your COB cache is out of date">
      {#if cacheState?.event === "started" || cacheState?.event === "progress"}
        Rebuilding cache
        <Spinner />
      {:else if cacheState?.event === "finished"}
        Cache rebuilt
      {:else}
        Cache out of date
      {/if}
    </WarningChip>
  {/snippet}
  {#snippet popover()}
    <div class="details txt-body-m-regular">
      <span>
        There's a problem with your COB cache, so some {noun} may not be displayed.
        You can rebuild the cache to resolve this.
      </span>
      <div class="actions">
        <Button
          variant="secondary"
          onclick={onRebuild}
          disabled={cacheState !== undefined}>
          {#if cacheState?.event === "started" || cacheState?.event === "progress"}
            Rebuilding
            <Spinner />
          {:else if cacheState?.event === "finished"}
            Done
            <Icon name="checkmark" />
          {:else}
            Rebuild cache
          {/if}
        </Button>
      </div>
    </div>
  {/snippet}
</Popover>
