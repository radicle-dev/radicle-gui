<script lang="ts">
  import type { Author } from "@bindings/cob/Author";
  import type { AdoptStatus } from "@bindings/repo/AdoptStatus";

  import { nodeRunning } from "@app/lib/events";
  import { invoke } from "@app/lib/invoke";
  import { keyLabel } from "@app/lib/keyProfiles.svelte";
  import { describeMergeError } from "@app/lib/merge";
  import { disableHide, enableHide, hide } from "@app/lib/modal";
  import {
    authorForNodeId,
    formatOid,
    pluralize,
    publicKeyFromDid,
  } from "@app/lib/utils";

  import AdoptCommitList from "@app/components/AdoptCommitList.svelte";
  import { announce } from "@app/components/AnnounceSwitch.svelte";
  import BranchChip from "@app/components/BranchChip.svelte";
  import Button from "@app/components/Button.svelte";
  import Command from "@app/components/Command.svelte";
  import Icon from "@app/components/Icon.svelte";
  import ModalCommitLink from "@app/components/ModalCommitLink.svelte";
  import NodeId from "@app/components/NodeId.svelte";

  // Adopting a delegate's head that lacks commits of the local key's branch,
  // which drops them from the branch.
  interface Props {
    rid: string;
    // A branch name without `refs/heads/`.
    branch: string;
    delegate: Author;
    status: Extract<AdoptStatus, { status: "wouldReset" }>;
  }

  const { rid, branch, delegate, status }: Props = $props();

  const nid = $derived(publicKeyFromDid(delegate.did));
  const name = $derived(
    keyLabel(delegate.did, delegate.alias ?? formatOid(nid)),
  );
  // The name `rad checkout` and `rad clone` give the remote of a delegate.
  const remote = $derived(delegate.alias ? `${delegate.alias}@${nid}` : nid);
  const count = $derived(status.dropped.length + status.more);
  const commits = $derived(pluralize("commit", count));

  // Reviewing the commits, confirming the drop, or done.
  let step: "review" | "confirm" | "done" = $state("review");
  let working = $state(false);
  let error: string | undefined = $state();

  async function drop() {
    working = true;
    error = undefined;
    disableHide();
    try {
      await invoke("adopt_branch", {
        rid,
        branch,
        delegate: nid,
        expectedHead: status.head,
        // Allows the move to drop the commits listed, and only those.
        resetFrom: status.mine,
        opts: { announce: $nodeRunning && $announce },
      });
      step = "done";
    } catch (e) {
      error = describeMergeError(
        e,
        `${branch} changed. Close this and check again.`,
      );
      step = "review";
    } finally {
      working = false;
      enableHide();
    }
  }
</script>

<style>
  .modal {
    display: flex;
    flex-direction: column;
    width: 30rem;
    border: 1px solid var(--color-border-subtle);
    border-radius: var(--border-radius-lg);
    background-color: var(--color-surface-canvas);
    overflow: hidden;
  }
  .header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0 1.5rem;
    height: 3.25rem;
    flex-shrink: 0;
    border-bottom: 1px solid var(--color-border-subtle);
    font: var(--txt-heading-s);
    color: var(--color-text-primary);
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    padding: 1.5rem;
    font: var(--txt-body-m-regular);
    color: var(--color-text-secondary);
  }
  .primary {
    color: var(--color-text-primary);
  }
  .error {
    color: var(--color-feedback-error-text);
  }
  details {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  summary {
    cursor: pointer;
    color: var(--color-text-secondary);
  }
  summary:hover {
    color: var(--color-text-primary);
  }
  .merge {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    margin-top: 0.5rem;
  }
  .actions {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 0.5rem;
    padding: 0 1.5rem 1.5rem;
  }
  .confirm-text {
    display: flex;
    align-items: center;
    height: 2rem;
    margin-right: auto;
    font: var(--txt-body-m-medium);
    color: var(--color-text-primary);
  }
  .with-chips {
    line-height: 1.5rem;
  }
  .drop {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
    height: 2rem;
    padding: 0 0.75rem;
    border: 0;
    border-radius: var(--border-radius-sm);
    background-color: var(--color-feedback-error-fill);
    color: var(--color-text-on-brand);
    font: var(--txt-body-m-medium);
    cursor: pointer;
    transition: background-color 0.1s ease;
  }
  .drop:hover:not(:disabled),
  .drop:focus-visible:not(:disabled) {
    background-color: var(--color-feedback-error-fill-hover);
  }
  .drop:active:not(:disabled) {
    background-color: var(--color-feedback-error-fill-active);
  }
  .drop:disabled {
    cursor: default;
    opacity: 0.6;
  }
</style>

{#snippet branchChip()}
  <BranchChip {rid} {branch} onnavigate={hide} />
{/snippet}

<div class="modal">
  <div class="header">
    Adopt {name}'s {branch}
    <Button variant="naked" onclick={hide} disabled={working}>
      <span style:color="var(--color-text-tertiary)">
        <Icon name="close" />
      </span>
    </Button>
  </div>

  <div class="body">
    {#if step === "done"}
      <span class="primary with-chips">
        Your {@render branchChip()} is now at <ModalCommitLink
          {rid}
          commit={status.head} />
        from <NodeId {...authorForNodeId(delegate)} inline />.
      </span>
      <span>
        Your working copy still has the dropped {commits}. To update it:
      </span>
      <Command command="git fetch rad" styleWidth="100%" />
      <Command command={`git reset --hard rad/${branch}`} styleWidth="100%" />
    {:else}
      <span class="primary with-chips">
        Your {@render branchChip()} has {count}
        {commits} that <NodeId {...authorForNodeId(delegate)} inline /> doesn't have.
        Adopting their {branch} at <ModalCommitLink
          {rid}
          commit={status.head} />
        removes {count === 1 ? "it" : "them"} from yours:
      </span>
      <AdoptCommitList {rid} commits={status.dropped} more={status.more} />
      <span class="with-chips">
        To keep your {commits} instead, leave your {@render branchChip()} as it is.
        The other delegates can adopt your side from their fork view.
      </span>
      <details>
        <summary>Keep both sides with a merge</summary>
        <div class="merge">
          <span>
            In your working copy, merge the {branch} of
            <NodeId {...authorForNodeId(delegate)} inline /> into yours and push the
            result. The other delegates can then adopt it. Only one delegate should
            do this, or the merges fork the branch again.
          </span>
          <Command command={`git fetch ${remote}`} styleWidth="100%" />
          <Command command={`git checkout ${branch}`} styleWidth="100%" />
          <Command
            command={`git merge ${remote}/${branch}`}
            styleWidth="100%" />
          <Command command={`git push rad ${branch}`} styleWidth="100%" />
        </div>
      </details>
      {#if error}
        <span class="error" role="alert">{error}</span>
      {/if}
    {/if}
  </div>

  <div class="actions">
    {#if step === "done"}
      <Button variant="outline" onclick={hide}>Close</Button>
    {:else if step === "confirm"}
      <span class="confirm-text">
        Drop {count === 1 ? formatOid(status.mine) : `${count} commits`}?
      </span>
      <Button
        variant="outline"
        disabled={working}
        onclick={() => (step = "review")}>
        Cancel
      </Button>
      <button class="drop" disabled={working} onclick={() => void drop()}>
        <Icon name="trash" />
        {working ? "Dropping…" : "Drop"}
      </button>
    {:else}
      <Button variant="outline" onclick={hide}>Cancel</Button>
      <button class="drop" onclick={() => (step = "confirm")}>
        Drop {count}
        {commits} and adopt
      </button>
    {/if}
  </div>
</div>
