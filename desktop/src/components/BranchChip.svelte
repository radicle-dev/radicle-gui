<script lang="ts">
  import * as router from "@app/lib/router";

  import Icon from "@app/components/Icon.svelte";

  // A branch named in running text, linked to the branch's source view.
  interface Props {
    rid: string;
    // A branch name without `refs/heads/`.
    branch: string;
    title?: string;
    // Whether the chip is a flex item, which already has the height of the
    // line, rather than inline in text.
    flush?: boolean;
    // Called on a click, before the link is followed, e.g. to close what
    // the chip is in.
    onnavigate?: () => void;
  }

  const {
    rid,
    branch,
    title = `Show ${branch}`,
    flush = false,
    onnavigate,
  }: Props = $props();
</script>

<style>
  .branch {
    /* Inline, so that its border and padding don't grow the line. */
    display: inline;
    padding: 0.125rem 0.375rem;
    white-space: nowrap;
    border: 1px solid var(--color-border-subtle);
    border-radius: var(--border-radius-sm);
    background-color: var(--color-surface-canvas);
    color: var(--color-text-tertiary);
    text-decoration: none;
  }
  .flush {
    padding-block: 0;
  }
  .branch:hover,
  .branch:focus-visible {
    background-color: var(--color-surface-subtle);
    color: var(--color-text-primary);
  }
</style>

<a
  class="branch"
  class:flush
  {title}
  href={router.routeToPath({ resource: "repo.home", rid, revision: branch })}
  onclick={() => onnavigate?.()}>
  <Icon name="branch" styleDisplay="inline" styleVerticalAlign="-0.2em" />
  {branch}
</a>
