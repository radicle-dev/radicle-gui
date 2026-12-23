<script lang="ts">
  import type { Author, BaseUrl } from "@http-client";
  import type { CobKind } from "@app/lib/router/definitions";

  import Icon from "@app/components/Icon.svelte";
  import MissingAuthors from "./MissingAuthors.svelte";
  import Popover from "@app/components/Popover.svelte";

  export let baseUrl: BaseUrl;
  export let kind: CobKind;
  export let rid: string;
  export let id: string;
  export let authors: Author[] | undefined = undefined;
  export let total: number | undefined = undefined;

  $: missing = authors ?? [];

  const losses: Record<CobKind, string> = {
    issue: "Comments, edits, labels or a status change may be missing.",
    patch: "Revisions, reviews or a merge may be missing.",
    release:
      "Artifacts, attestations or redactions may be missing. Downloads are disabled for the artifacts that a missing change may redact.",
  };
</script>

<style>
  .wrapper {
    padding: 1rem 1rem 0 1rem;
    background-color: var(--color-surface-canvas);
  }
  .banner {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-height: 2.5rem;
    padding: 0.375rem 0.375rem 0.375rem 0.75rem;
    border: 1px solid var(--color-feedback-warning-border);
    border-radius: var(--border-radius-md);
    background-color: var(--color-feedback-warning-bg);
    color: var(--color-text-primary);
    font: var(--txt-body-m-regular);
  }
  .message {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: flex-start;
    gap: 0.5rem;
  }
  .icon {
    display: flex;
    align-items: center;
    height: 1lh;
    flex-shrink: 0;
    color: var(--color-feedback-warning-text);
  }
  .toggle {
    display: inline-flex;
    align-items: center;
    height: 2rem;
    padding: 0 0.75rem;
    white-space: nowrap;
    border: 1px solid var(--color-feedback-warning-border);
    border-radius: var(--border-radius-sm);
    background-color: transparent;
    color: var(--color-text-primary);
    font: var(--txt-body-m-regular);
    cursor: pointer;
  }
  .toggle:hover {
    background-color: color-mix(
      in srgb,
      var(--color-feedback-warning-border) 20%,
      transparent
    );
  }
  .details {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    width: 30rem;
    max-width: calc(100vw - 4.5rem);
    max-height: calc(100vh - var(--global-header-height) - 8rem);
    overflow-y: auto;
    overscroll-behavior: contain;
    font: var(--txt-body-m-regular);
  }
</style>

{#if missing.length > 0}
  <div class="wrapper">
    <div class="banner" role="note">
      <div class="message">
        <span class="icon"><Icon name="warning" /></span>
        <span>
          Some changes to this {kind} are left out because this seed can't verify
          them
        </span>
      </div>
      <Popover popoverPositionTop="3rem" popoverPositionRight="0">
        <button slot="toggle" let:toggle class="toggle" on:click={toggle}>
          What's missing?
        </button>
        <div slot="popover" class="details">
          <span>
            They are left out along with any changes made on top of them, so
            what's shown here may be out of date. {losses[kind]}
          </span>
          <MissingAuthors
            {baseUrl}
            {kind}
            {rid}
            {id}
            {total}
            authors={missing} />
        </div>
      </Popover>
    </div>
  </div>
{/if}
