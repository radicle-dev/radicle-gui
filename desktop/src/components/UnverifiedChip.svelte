<script lang="ts">
  import Icon from "@app/components/Icon.svelte";

  interface Props {
    noun: string;
  }

  const { noun }: Props = $props();
</script>

<style>
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    white-space: nowrap;
    padding: 0.125rem 0.5rem;
    border: 1px solid var(--color-feedback-warning-border);
    border-radius: var(--border-radius-sm);
    background-color: var(--color-feedback-warning-bg);
    color: var(--color-text-primary);
  }
</style>

<div
  class="chip txt-body-m-regular"
  title={`Some changes to this ${noun} can't be verified and are hidden, so it may be out of date.`}>
  <Icon name="warning" />
  May be outdated
</div>
