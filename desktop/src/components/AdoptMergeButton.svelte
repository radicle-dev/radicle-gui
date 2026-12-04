<script lang="ts">
  import type { Author } from "@bindings/cob/Author";
  import type { MergeState } from "@bindings/cob/patch/MergeState";
  import type { Job } from "@bindings/repo/Job";

  import { keys } from "@radicle-gui/core/keys";
  import { createQuery } from "@radicle-gui/ui/lib/query.svelte";

  import { headStatus } from "@app/lib/ciJobs";
  import { nodeEvents, nodeRunning } from "@app/lib/events";
  import { invoke, listJobs } from "@app/lib/invoke";
  import { describeMergeError, loadMergeState } from "@app/lib/merge";
  import { queryClient } from "@app/lib/query";
  import { authorForNodeId, formatOid, publicKeyFromDid } from "@app/lib/utils";

  import { announce } from "@app/components/AnnounceSwitch.svelte";
  import BranchChip from "@app/components/BranchChip.svelte";
  import Button from "@app/components/Button.svelte";
  import NodeId from "@app/components/NodeId.svelte";
  import Popover, { closeFocused } from "@app/components/Popover.svelte";

  // Merges the revision that another delegate merged, in place of the local
  // key's merge of another revision, so that the two merges add up.
  interface Props {
    rid: string;
    patchId: string;
    // The revision the other delegate merged.
    revisionId: string;
    // Its 1-based position in the patch's timeline.
    revisionNumber: number;
    // The head of that revision.
    head: string;
    // The 1-based position of the revision the local key merged.
    mineNumber: number;
    // The delegate whose merge this adopts.
    author: Author;
  }

  const {
    rid,
    patchId,
    revisionId,
    revisionNumber,
    head,
    mineNumber,
    author,
  }: Props = $props();

  let expanded = $state(false);
  let mergeState: MergeState | undefined = $state();
  let failed = $state(false);
  let writing = $state(false);
  let error: string | undefined = $state();

  $effect(() => {
    if (!expanded) {
      return;
    }
    mergeState = undefined;
    failed = false;
    error = undefined;
    loadMergeState(rid, patchId, revisionId)
      .then(loaded => (mergeState = loaded))
      .catch(e => {
        console.error("Loading the merge status failed", e);
        failed = true;
      });
  });

  const status = $derived(mergeState?.status);
  const target = $derived(mergeState?.target ?? "");
  // What adopting does: merge the revision, by fast-forward or with the
  // branch as it is, or move the local key's branch to the delegate's, which
  // drops the commits of the revision the local key merged, and merge then.
  type Plan =
    | { kind: "merge"; onto: string; forward: boolean; ahead: boolean }
    | { kind: "reset"; from: string; to: string; back: boolean };
  const plan: Plan | undefined = $derived.by(() => {
    const delegates = mergeState?.merges?.delegates ?? [];
    const mine = delegates.find(d => d.me)?.head;
    const delegate = delegates.find(d => d.author.did === author.did);
    const theirs = delegate?.head;
    const reset =
      mine !== undefined && theirs !== undefined && delegate?.resettable
        ? { kind: "reset" as const, from: mine, to: theirs }
        : undefined;
    switch (status?.status) {
      case "fastForward":
        return {
          kind: "merge",
          onto: status.onto,
          forward: true,
          ahead: false,
        };
      case "alreadyInBranch":
        return reset
          ? { ...reset, back: true }
          : {
              kind: "merge",
              onto: status.onto,
              forward: false,
              ahead: mine !== theirs,
            };
      case "targetNotAgreed":
      case "needsRebase":
        return reset ? { ...reset, back: false } : undefined;
      default:
        return undefined;
    }
  });
  // How many merges of the revision there are with the local key's, and how
  // many it needs.
  const count = $derived.by(() => {
    const merges = mergeState?.merges;
    if (!merges) {
      return undefined;
    }
    const others = merges.delegates.filter(
      d => !d.me && d.revision === revisionId,
    ).length;
    return {
      merged: others + 1,
      threshold: merges.threshold,
      complete: others + 1 >= merges.threshold,
    };
  });

  const jobsQuery = createQuery<Job[]>(queryClient, () => ({
    queryKey: keys.jobs(rid),
    queryFn: () => listJobs(rid),
    staleTime: $nodeEvents ? Infinity : 30_000,
    enabled: expanded,
  }));
  const ciFailed = $derived(
    headStatus(jobsQuery.current.data, head) === "failed",
  );

  async function adopt(plan: Plan) {
    writing = true;
    error = undefined;
    const opts = { announce: $nodeRunning && $announce };
    try {
      if (plan.kind === "merge") {
        await invoke("merge_patch", {
          rid,
          cobId: patchId,
          revision: revisionId,
          onto: plan.onto,
          opts,
        });
      } else {
        await invoke("adopt_merge", {
          rid,
          cobId: patchId,
          revision: revisionId,
          delegate: publicKeyFromDid(author.did),
          expectedHead: plan.to,
          resetFrom: plan.from,
          opts,
        });
      }
      closeFocused();
    } catch (e) {
      error = describeMergeError(
        e,
        `${target} or the patch changed. Try again.`,
      );
    } finally {
      writing = false;
    }
  }
</script>

<style>
  .panel {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    padding: 1.25rem;
    width: 26rem;
    border: 1px solid var(--color-border-subtle);
    border-radius: var(--border-radius-sm);
    background-color: var(--color-surface-canvas);
    font: var(--txt-body-m-regular);
    color: var(--color-text-primary);
  }
  .title {
    font: var(--txt-body-m-medium);
  }
  .note {
    font: var(--txt-body-s-regular);
    color: var(--color-text-tertiary);
  }
  .warning {
    color: var(--color-feedback-warning-text);
  }
  .error {
    color: var(--color-feedback-error-text);
  }
  .with-chips {
    line-height: 1.5rem;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 0.5rem;
    margin-top: 0.5rem;
  }
</style>

{#snippet branch()}
  {#if target}
    <BranchChip {rid} branch={target} onnavigate={closeFocused} />
  {/if}
{/snippet}

<Popover placement="bottom-end" bind:expanded>
  {#snippet toggle(onclick)}
    <Button
      variant="outline"
      bordered
      styleHeight="1.75rem"
      title="Merge this revision in place of yours"
      {onclick}
      active={expanded}>
      Adopt
    </Button>
  {/snippet}
  {#snippet popover()}
    <div class="panel">
      <span class="title with-chips">
        Adopt the merge of <NodeId {...authorForNodeId(author)} inline />
      </span>
      <span class="with-chips">
        You merged revision r{mineNumber}, <NodeId
          {...authorForNodeId(author)}
          inline /> merged revision r{revisionNumber}. Merges only count when
        they're of the same revision.
      </span>
      {#if failed}
        <span class="error" role="alert">
          Couldn't check whether this revision can be merged.
        </span>
      {:else if status === undefined}
        <span class="note">Checking…</span>
      {:else if plan}
        <span class="with-chips">
          Adopting switches your merge to revision r{revisionNumber}{#if plan.kind === "merge" && plan.forward}
            and moves your {@render branch()} forward to
            <span class="txt-id">{formatOid(head)}</span>{/if}.
          {#if plan.kind === "reset"}
            Your {@render branch()}
            {plan.back ? "moves back" : "moves"} to that of
            <NodeId {...authorForNodeId(author)} inline />.
          {/if}
          {#if count}
            That makes {count.merged} of {count.threshold}{count.complete
              ? ", so the patch is merged."
              : "."}
          {/if}
        </span>
        {#if plan.kind === "reset"}
          <span class="note">
            The commits of revision r{mineNumber} that it drops stay in the patch.
          </span>
        {:else if plan.ahead}
          <span class="note">
            Your {target} keeps commits that revision r{revisionNumber} doesn't have,
            so it stays ahead of the other delegates.
          </span>
        {/if}
        {#if ciFailed}
          <span class="warning">CI failed for this revision.</span>
        {/if}
        {#if error}
          <span class="error" role="alert">{error}</span>
        {/if}
        <div class="actions">
          <Button variant="outline" onclick={closeFocused}>Cancel</Button>
          <Button
            variant="secondary"
            disabled={writing}
            onclick={() => void adopt(plan)}>
            {writing ? "Adopting…" : "Adopt"}
          </Button>
        </div>
      {:else}
        <span class="with-chips">
          {#if status.status === "targetNotAgreed"}
            Your {@render branch()} can't move to this revision until the delegates
            agree on {target}.
          {:else if status.status === "needsRebase"}
            This revision isn't based on your {@render branch()}, so it can't be
            merged by fast-forward.
          {:else if status.status === "merged"}
            The patch is merged already.
          {:else}
            This revision can't be merged from here.
          {/if}
        </span>
      {/if}
    </div>
  {/snippet}
</Popover>
