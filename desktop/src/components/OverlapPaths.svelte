<script lang="ts">
  // The paths that a revision and its target branch both changed.
  interface Props {
    paths: string[];
  }

  const { paths }: Props = $props();

  // The most paths that are listed until the list is expanded.
  const SHOWN_PATHS = 5;
  let allPaths = $state(false);

  // A path split into its file name and the directory it is in.
  function splitPath(path: string): { name: string; dir: string } {
    const slash = path.lastIndexOf("/");
    return slash === -1
      ? { name: path, dir: "" }
      : { name: path.slice(slash + 1), dir: path.slice(0, slash + 1) };
  }
</script>

<style>
  .paths {
    display: flex;
    flex-direction: column;
    gap: 0.125rem;
    margin: 0;
    max-height: 14rem;
    overflow-y: auto;
    padding: 0.5rem 0.75rem;
    list-style: none;
    border-radius: var(--border-radius-sm);
    background-color: var(--color-surface-subtle);
    font: var(--txt-code-regular);
  }
  .path {
    display: flex;
    min-width: 0;
    white-space: nowrap;
  }
  .path-name {
    flex-shrink: 0;
    color: var(--color-text-primary);
  }
  /* Cut from the left, so that the end of the directory next to the file
     name stays. */
  .path-dir {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    direction: rtl;
    text-align: left;
    color: var(--color-text-tertiary);
  }
  .more-paths {
    align-self: flex-start;
    padding: 0;
    border: 0;
    background: none;
    font: var(--txt-body-s-regular);
    color: var(--color-text-secondary);
    cursor: pointer;
  }
  .more-paths:hover {
    color: var(--color-text-primary);
  }
</style>

<ul class="paths">
  {#each allPaths ? paths : paths.slice(0, SHOWN_PATHS) as path (path)}
    {@const { name, dir } = splitPath(path)}
    <li class="path" title={path}>
      {#if dir}
        <span class="path-dir"><bdi>{dir}</bdi></span>
      {/if}
      <span class="path-name">{name}</span>
    </li>
  {/each}
  {#if !allPaths && paths.length > SHOWN_PATHS}
    <li>
      <button class="more-paths" onclick={() => (allPaths = true)}>
        {paths.length - SHOWN_PATHS} more…
      </button>
    </li>
  {/if}
</ul>
