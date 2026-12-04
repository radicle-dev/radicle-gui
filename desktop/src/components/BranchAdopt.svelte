<script lang="ts">
  import type { Author } from "@bindings/cob/Author";

  import { createQuery } from "@radicle-gui/ui/lib/query.svelte";

  import { adoptState } from "@app/lib/cobQueries";
  import { show } from "@app/lib/modal";
  import { queryClient } from "@app/lib/query";
  import * as router from "@app/lib/router";
  import { publicKeyFromDid } from "@app/lib/utils";

  import Button from "@app/components/Button.svelte";
  import AdoptBranch from "@app/modals/AdoptBranch.svelte";
  import ResetBranch from "@app/modals/ResetBranch.svelte";

  interface Props {
    rid: string;
    // A branch name without `refs/heads/`.
    branch: string;
    delegate: Author;
    // Whether a patch that brought the delegate's branch to its head is
    // linked instead of offering to adopt the head.
    linkPatch: boolean;
    // Closes the popover this sits in.
    close: () => void;
  }

  const { rid, branch, delegate, linkPatch, close }: Props = $props();

  const query = createQuery(queryClient, () =>
    adoptState(rid, branch, publicKeyFromDid(delegate.did), linkPatch),
  );
  const adopt = $derived(query.current.data);
  const patch = $derived(linkPatch ? adopt?.patch : undefined);
  const status = $derived(adopt?.status);

  const patchRoute = $derived(
    patch
      ? ({
          resource: "repo.patch",
          rid,
          patch: patch.id,
          status: undefined,
          reviewId: undefined,
        } as const)
      : undefined,
  );
</script>

<style>
  .patch {
    display: flex;
    gap: 0.375rem;
    min-width: 0;
    flex: 1;
    color: inherit;
    text-decoration: none;
    white-space: nowrap;
  }
  .patch:hover .title {
    text-decoration: underline;
  }
  .title {
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--color-text-primary);
  }
</style>

{#if patch && patchRoute}
  <!-- The popover stops clicks from reaching the document, where the router
       follows links. -->
  <a
    class="patch"
    href={router.routeToPath(patchRoute)}
    title="Open the patch to merge it too"
    onclick={e => {
      e.preventDefault();
      close();
      void router.push(patchRoute);
    }}>
    merged patch
    <span class="title">{patch.title}</span>
  </a>
{:else if status?.status === "adoptable" || status?.status === "wouldReset"}
  <Button
    variant="outline"
    styleHeight="1.5rem"
    title="Move your {branch} to this commit"
    onclick={() => {
      close();
      if (status.status === "wouldReset") {
        show({
          component: ResetBranch,
          props: { rid, branch, delegate, status },
        });
      } else {
        show({
          component: AdoptBranch,
          props: { rid, branch, delegate, status },
        });
      }
    }}>
    Adopt
  </Button>
{/if}
