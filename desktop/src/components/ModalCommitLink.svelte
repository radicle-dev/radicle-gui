<script lang="ts">
  import { hide } from "@app/lib/modal";
  import * as router from "@app/lib/router";
  import { formatOid } from "@app/lib/utils";

  // A commit in a modal, which closes the modal and shows the commit.
  interface Props {
    rid: string;
    commit: string;
  }

  const { rid, commit }: Props = $props();

  function showCommit() {
    // The props of a modal come from the modal store, which `hide` empties,
    // so they are read before.
    const route = { resource: "repo.commit", rid, commit } as const;
    hide();
    void router.push(route);
  }
</script>

<style>
  .commit {
    flex-shrink: 0;
    padding: 0;
    border: 0;
    background: none;
    font: var(--txt-code-regular);
    color: var(--color-text-secondary);
    cursor: pointer;
  }
  .commit:hover {
    color: var(--color-text-primary);
    text-decoration: underline;
  }
</style>

<button class="commit" title="Show this commit" onclick={showCommit}>
  {formatOid(commit)}
</button>
