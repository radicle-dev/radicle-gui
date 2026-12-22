<script lang="ts">
  import type { Snippet } from "svelte";

  import Icon from "@app/components/Icon.svelte";

  interface Props {
    onclick: () => void;
    title?: string;
    children: Snippet;
  }

  const { onclick, title, children }: Props = $props();
</script>

<style>
  /* A warning that sits in a top bar and opens its details. */
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 0.375rem;
    height: 1.75rem;
    padding: 0 0.5rem;
    white-space: nowrap;
    border: 1px solid var(--color-feedback-warning-border);
    border-radius: var(--border-radius-sm);
    background-color: var(--color-feedback-warning-bg);
    color: var(--color-text-primary);
    cursor: pointer;
  }
  .chip:hover {
    background-color: color-mix(
      in srgb,
      var(--color-feedback-warning-border) 20%,
      var(--color-feedback-warning-bg)
    );
  }
</style>

<button class="chip txt-body-m-regular" {onclick} {title}>
  <Icon name="warning" />
  {@render children()}
</button>
