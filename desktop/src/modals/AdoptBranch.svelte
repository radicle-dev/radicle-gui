<script lang="ts">
  import type { Author } from "@bindings/cob/Author";
  import type { AdoptStatus } from "@bindings/repo/AdoptStatus";

  import { nodeRunning } from "@app/lib/events";
  import { invoke } from "@app/lib/invoke";
  import { keyLabel } from "@app/lib/keyProfiles.svelte";
  import { describeMergeError } from "@app/lib/merge";
  import { hide } from "@app/lib/modal";
  import {
    authorForNodeId,
    formatOid,
    pluralize,
    publicKeyFromDid,
  } from "@app/lib/utils";

  import AdoptCommitList from "@app/components/AdoptCommitList.svelte";
  import { announce } from "@app/components/AnnounceSwitch.svelte";
  import BranchChip from "@app/components/BranchChip.svelte";
  import ModalCommitLink from "@app/components/ModalCommitLink.svelte";
  import NodeId from "@app/components/NodeId.svelte";
  import ConfirmModal from "@app/modals/ConfirmModal.svelte";

  interface Props {
    rid: string;
    // A branch name without `refs/heads/`.
    branch: string;
    delegate: Author;
    status: Extract<AdoptStatus, { status: "adoptable" }>;
  }

  const { rid, branch, delegate, status }: Props = $props();

  const nid = $derived(publicKeyFromDid(delegate.did));
  const name = $derived(
    keyLabel(delegate.did, delegate.alias ?? formatOid(nid)),
  );
  const count = $derived(status.commits.length + status.more);

  async function adopt() {
    await invoke("adopt_branch", {
      rid,
      branch,
      delegate: nid,
      expectedHead: status.head,
      opts: { announce: $nodeRunning && $announce },
    });
  }

  function describeError(e: unknown): string {
    return describeMergeError(
      e,
      `${branch} changed. Close this and check again.`,
    );
  }
</script>

<style>
  .primary {
    color: var(--color-text-primary);
  }
  .with-chips {
    line-height: 1.5rem;
  }
</style>

{#snippet branchChip()}
  <BranchChip {rid} {branch} onnavigate={hide} />
{/snippet}

<ConfirmModal
  title="Adopt {name}'s {branch}"
  width="30rem"
  variant="secondary"
  label="Adopt {count} {pluralize('commit', count)}"
  busyLabel="Adopting…"
  {describeError}
  confirm={adopt}>
  {#snippet body()}
    <span class="primary with-chips">
      Move your {@render branchChip()} to
      <ModalCommitLink {rid} commit={status.head} /> from
      <NodeId {...authorForNodeId(delegate)} inline />?
    </span>
    <span>
      This endorses {count === 1 ? "this commit" : `these ${count} commits`}:
      your {branch} takes {count === 1 ? "it" : "them"} on, and counts towards making
      {count === 1 ? "it" : "them"} canonical.
    </span>
    <AdoptCommitList {rid} commits={status.commits} more={status.more} />
    <span class="with-chips">
      {#if status.settles}
        This settles {branch} at <ModalCommitLink
          {rid}
          commit={status.settles} />.
      {:else if status.needed > 0}
        {status.needed} more
        {pluralize("delegate", status.needed)} needed before {branch} moves there.
      {:else}
        {branch} stays where it is until the other delegates agree.
      {/if}
    </span>
  {/snippet}
</ConfirmModal>
