<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    onclick?: () => void;
    disabled?: boolean;
    children: Snippet;
  }

  const { onclick, disabled = false, children }: Props = $props();
</script>

<style>
  /* An outline button that sits on a warning background. */
  .button {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
    height: 1.75rem;
    padding: 0 0.5rem;
    white-space: nowrap;
    border: 1px solid var(--color-feedback-warning-border);
    border-radius: var(--border-radius-sm);
    background-color: transparent;
    color: var(--color-text-primary);
    cursor: pointer;
  }
  .button:hover:not(:disabled) {
    background-color: color-mix(
      in srgb,
      var(--color-feedback-warning-border) 20%,
      transparent
    );
  }
  .button:disabled {
    cursor: default;
    color: var(--color-text-secondary);
  }
</style>

<button class="button txt-body-m-regular" {onclick} {disabled}>
  {@render children()}
</button>
