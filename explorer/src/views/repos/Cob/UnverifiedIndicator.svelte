<script lang="ts">
  import Icon from "@app/components/Icon.svelte";

  export let unverified: boolean | undefined = undefined;
  export let downloadsDisabled: boolean = false;

  $: title = downloadsDisabled
    ? "Some changes are left out because this seed can't verify them. Downloads they may affect are disabled."
    : "Some changes are left out because this seed can't verify them";
</script>

<style>
  .chip {
    display: inline-flex;
    align-items: center;
    flex-shrink: 0;
    gap: 0.25rem;
    white-space: nowrap;
    padding: 0.125rem 0.5rem;
    border: 1px solid var(--color-feedback-warning-border);
    border-radius: var(--border-radius-sm);
    background-color: var(--color-feedback-warning-bg);
    color: var(--color-text-primary);
    font: var(--txt-body-s-regular);
  }
</style>

{#if unverified}
  <span class="chip" {title}>
    <Icon name="warning" />
    {downloadsDisabled ? "Downloads disabled" : "May be outdated"}
  </span>
{/if}
