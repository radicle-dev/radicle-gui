<script lang="ts">
  import type { MergeState } from "@bindings/cob/patch/MergeState";

  import { keys } from "@radicle-gui/core/keys";
  import { onInvalidate } from "@radicle-gui/ui/lib/query.svelte";

  import { nodeRunning } from "@app/lib/events";
  import { invoke, InvokeError } from "@app/lib/invoke";
  import { queryClient } from "@app/lib/query";
  import * as router from "@app/lib/router";
  import { formatOid } from "@app/lib/utils";

  import { announce } from "@app/components/AnnounceSwitch.svelte";
  import Button from "@app/components/Button.svelte";
  import Command from "@app/components/Command.svelte";
  import Icon from "@app/components/Icon.svelte";
  import Popover, { closeFocused } from "@app/components/Popover.svelte";

  interface Props {
    rid: string;
    patchId: string;
    revisionId: string;
    // Whether the patch has a revision after this one.
    laterRevisions: boolean;
  }

  const { rid, patchId, revisionId, laterRevisions }: Props = $props();

  let mergeState: MergeState | undefined = $state();
  let expanded = $state(false);
  let merging = $state(false);
  let error: string | undefined = $state();

  async function refresh() {
    const requested = revisionId;
    const loaded = await invoke<MergeState>("patch_merge_status", {
      rid,
      id: patchId,
      revision: requested,
      rebase: true,
    });
    if (requested === revisionId) {
      mergeState = loaded;
    }
  }

  $effect(() => {
    void revisionId;
    mergeState = undefined;
    error = undefined;
    refresh().catch(e => console.error("Loading the merge status failed", e));
  });
  // The status depends on the patch and on the branches of the delegates.
  onInvalidate(queryClient, () => keys.patch(rid, patchId), refresh);
  onInvalidate(queryClient, () => keys.code(rid), refresh);

  const status = $derived(mergeState?.status);
  const target = $derived(mergeState?.target ?? "");
  const revision = $derived(formatOid(revisionId));

  async function merge(onto: string) {
    merging = true;
    error = undefined;
    try {
      await invoke("merge_patch", {
        rid,
        cobId: patchId,
        revision: revisionId,
        onto,
        opts: { announce: $nodeRunning && $announce },
      });
      closeFocused();
    } catch (e) {
      error =
        e instanceof InvokeError && e.code === "MergeError.Stale"
          ? `${target} or the patch changed. Check again before merging.`
          : e instanceof Error
            ? e.message
            : String(e);
    } finally {
      merging = false;
    }
  }
</script>

<style>
  .panel {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    padding: 1rem;
    width: 24rem;
    border: 1px solid var(--color-border-subtle);
    border-radius: var(--border-radius-sm);
    background-color: var(--color-surface-canvas);
    font: var(--txt-body-m-regular);
    color: var(--color-text-primary);
  }
  .note {
    color: var(--color-text-secondary);
  }
  .error {
    color: var(--color-feedback-error-text);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 0.5rem;
  }
</style>

{#snippet rebaseCommands()}
  <Command
    command={`rad patch checkout ${formatOid(patchId)}`}
    styleWidth="100%" />
  <Command command={`git rebase rad/${target}`} styleWidth="100%" />
  <Command command="git push --force" styleWidth="100%" />
{/snippet}

{#if status && status.status !== "notAllowed" && status.status !== "merged"}
  <Popover placement="bottom-end" bind:expanded>
    {#snippet toggle(onclick)}
      <Button
        variant="naked"
        title={status.status === "mergedByMe"
          ? "You merged this patch. It waits for other delegates."
          : `Merge this revision into ${target}`}
        {onclick}
        active={expanded}>
        <Icon name="patch-merged" />
        <span class="global-hide-on-medium-desktop-down">
          {status.status === "mergedByMe" ? "Merged by you" : "Merge"}
        </span>
      </Button>
    {/snippet}
    {#snippet popover()}
      <div class="panel">
        {#if status.status === "fastForward" || status.status === "alreadyInBranch"}
          {#if status.status === "fastForward"}
            <span>Merge revision {revision} into {target}?</span>
          {:else}
            <span>
              Your {target} already contains revision {revision}. Merging
              records that on the patch.
            </span>
          {/if}
          {#if laterRevisions}
            <span class="note">
              The patch has later revisions, which this merge leaves out.
            </span>
          {/if}
          {#if error}
            <span class="error" role="alert">{error}</span>
          {/if}
          <div class="actions">
            <Button variant="outline" onclick={closeFocused}>Cancel</Button>
            <Button
              variant="secondary"
              disabled={merging}
              onclick={() => void merge(status.onto)}>
              Merge revision {revision}
            </Button>
          </div>
        {:else if status.status === "mergedByMe"}
          <span>
            You merged revision {formatOid(status.revision)} into your {target}.
          </span>
          <span class="note">
            The patch counts as merged once enough delegates have done the same.
          </span>
        {:else if status.status === "targetNotAgreed"}
          <span>
            The delegates disagree on {target}, or too few of their branches are
            on this device.
          </span>
          <span class="note">
            A merge now could fork the branch further, so it is turned off.
          </span>
          <div class="actions">
            <Button
              variant="outline"
              onclick={() => {
                closeFocused();
                void router.push({
                  resource: "repo.home",
                  rid,
                  revision: target,
                });
              }}>
              Show {target}
            </Button>
          </div>
        {:else if status.status === "rebaseClean" || status.status === "overlaps" || status.status === "needsRebase"}
          <span>
            Revision {revision} is not based on the tip of {target}. Rebase it
            in your working copy:
          </span>
          {@render rebaseCommands()}
        {:else if status.reason === "archived"}
          <span>An archived patch cannot be merged. Reopen it first.</span>
        {:else if status.reason === "missingCommits"}
          <span>
            The commits of revision {revision} are not on this device yet.
          </span>
        {:else if status.reason === "alreadyInTarget"}
          <span>
            {target} already has the changes of revision {revision}, but not its
            commits, so there is nothing to merge.
          </span>
        {:else}
          <span>
            {#if status.reason === "mergeCommits"}
              Revision {revision} is not based on the tip of {target} and has merge
              commits.
            {:else}
              Revision {revision} shares no history with {target}.
            {/if}
            Rebase it in your working copy:
          </span>
          {@render rebaseCommands()}
        {/if}
      </div>
    {/snippet}
  </Popover>
{/if}
