<script lang="ts">
  import type { MergeState } from "@bindings/cob/patch/MergeState";
  import type { MergeStatus } from "@bindings/cob/patch/MergeStatus";
  import type { Revision } from "@bindings/cob/patch/Revision";
  import type { Commit } from "@bindings/repo/Commit";
  import type { Job } from "@bindings/repo/Job";
  import type { Snippet } from "svelte";

  import { keys } from "@radicle-gui/core/keys";
  import { createQuery, onInvalidate } from "@radicle-gui/ui/lib/query.svelte";

  import { requestBranchState } from "@app/lib/branchStateRequest";
  import { headStatus } from "@app/lib/ciJobs";
  import { commitJobs } from "@app/lib/cobQueries";
  import { nodeEvents, nodeRunning } from "@app/lib/events";
  import { invoke } from "@app/lib/invoke";
  import {
    describeMergeError,
    loadMergeState,
    mergedElsewhere,
  } from "@app/lib/merge";
  import { queryClient } from "@app/lib/query";
  import { revisionNumbers } from "@app/lib/revisionList";
  import * as router from "@app/lib/router";
  import { authorForNodeId, formatOid, pluralize } from "@app/lib/utils";
  import { writeBlock } from "@app/lib/writeBlock";

  import { announce } from "@app/components/AnnounceSwitch.svelte";
  import BranchChip from "@app/components/BranchChip.svelte";
  import Button from "@app/components/Button.svelte";
  import Command from "@app/components/Command.svelte";
  import Icon from "@app/components/Icon.svelte";
  import JobCob from "@app/components/JobCob.svelte";
  import MergesRow from "@app/components/MergesRow.svelte";
  import NodeId from "@app/components/NodeId.svelte";
  import OverlapPaths from "@app/components/OverlapPaths.svelte";
  import Popover, { closeFocused } from "@app/components/Popover.svelte";

  interface Props {
    rid: string;
    patchId: string;
    revisionId: string;
    // Called with the revision that a rebase published.
    onRebased: (revisionId: string) => void;
    // The revisions of the patch, in timeline order.
    revisions: Revision[];
    // Selects a revision of the patch.
    onSelectRevision: (revisionId: string) => void;
    // The list of revisions of the Changes tab, which calls its argument
    // with the revision picked.
    revisionList: Snippet<[(revisionId: string) => void]>;
    // Whether the local key is likely to be offered a merge, so that the
    // button shows before its status loads.
    expected: boolean;
  }

  const {
    rid,
    patchId,
    revisionId,
    onRebased,
    revisions,
    onSelectRevision,
    revisionList,
    expected,
  }: Props = $props();

  // The status without the dry run of a rebase. It stays that of the
  // previous revision until the one of the selected revision arrives, so
  // that the button doesn't flicker.
  let mergeState: MergeState | undefined = $state();
  // The status with the dry run, which is costly and so only loaded once the
  // popover opens on a revision that needs a rebase.
  let rebaseStatus: MergeStatus | undefined = $state();
  let rebaseRequests = 0;
  let expanded = $state(false);

  // Whether the list of revisions in the popover is open.
  let picking = $state(false);
  const selected = $derived(revisions.find(r => r.id === revisionId));
  // The 1-based position of each revision in the patch's timeline.
  const numbers = $derived(revisionNumbers(revisions));
  const revisionNumber = $derived(numbers[revisionId]);
  // Whether the patch has a revision after this one.
  const laterRevisions = $derived(revisions.at(-1)?.id !== revisionId);
  $effect(() => {
    if (!expanded) picking = false;
  });
  let writing = $state(false);
  const blocked = writeBlock();
  let error: string | undefined = $state();

  // The revision the status on screen is of, which lags the selected one
  // until its status loads. CI follows it, so that the button doesn't take
  // the colour of a revision whose status hasn't loaded yet.
  const shown = $derived(
    revisions.find(r => r.id === mergeState?.revision) ?? selected,
  );

  // The CI status of the revision's head, from the same cache as the CI
  // widget: "none" without jobs, "loading" until they are listed.
  const head = $derived(shown?.head);
  const jobsQuery = createQuery<Job[]>(queryClient, () => ({
    ...commitJobs(rid, head ?? "", $nodeEvents),
    enabled: head !== undefined,
  }));
  const selectedHead = $derived(selected?.head);
  $effect(() => {
    const commit = selectedHead;
    if (commit !== undefined) {
      void queryClient.prefetchQuery(commitJobs(rid, commit, $nodeEvents));
    }
  });
  const ci = $derived(
    headStatus(jobsQuery.current.data, head, jobsQuery.current.isError),
  );
  // Whether a merge waits for a confirmation, as CI hasn't passed or other
  // delegates merged another revision.
  let confirming = $state(false);
  $effect(() => {
    void revisionId;
    void expanded;
    confirming = false;
  });
  const ciPassed = $derived(ci === "none" || ci === "succeeded");

  function mergeOrConfirm(run: () => Promise<void>) {
    if ((ciPassed && !splits) || confirming) {
      void run();
    } else {
      confirming = true;
    }
  }
  // Whether the status of the selected revision failed to load.
  let failed = $state(false);

  function load(revision: string, rebase: boolean) {
    return loadMergeState(rid, patchId, revision, rebase);
  }

  async function refreshRebase() {
    const requested = revisionId;
    const request = ++rebaseRequests;
    try {
      const loaded = await load(requested, true);
      if (requested === revisionId && request === rebaseRequests) {
        rebaseStatus = loaded.status;
      }
    } catch (e) {
      console.error("Checking the rebase failed", e);
      if (requested === revisionId && request === rebaseRequests) {
        error = "Checking the rebase failed.";
      }
    }
  }

  async function refresh() {
    const requested = revisionId;
    const loaded = await load(requested, false);
    if (requested !== revisionId) {
      return;
    }
    mergeState = loaded;
    failed = false;
    if (loaded.status.status !== "needsRebase") {
      rebaseStatus = undefined;
    } else if (rebaseStatus !== undefined) {
      await refreshRebase();
    }
  }

  async function refreshOrFail() {
    const requested = revisionId;
    try {
      await refresh();
    } catch (e) {
      console.error("Loading the merge status failed", e);
      if (requested === revisionId) {
        failed = true;
      }
    }
  }

  $effect(() => {
    void revisionId;
    rebaseStatus = undefined;
    error = undefined;
    failed = false;
    void refreshOrFail();
  });
  // The status depends on the patch and on the branches of the delegates. A
  // write such as a merge invalidates both at once, which reads it once.
  let queued: Promise<void> | undefined;
  function refreshOnce(): Promise<void> {
    queued ??= new Promise(resolve => setTimeout(resolve)).then(() => {
      queued = undefined;
      return refreshOrFail();
    });
    return queued;
  }
  onInvalidate(queryClient, () => keys.patch(rid, patchId), refreshOnce);
  onInvalidate(queryClient, () => keys.code(rid), refreshOnce);

  const status = $derived(mergeState?.status);
  // The local key's merge of another revision, which merging this one
  // replaces, with the head of the key's branch.
  const replaced = $derived.by(() => {
    const mine = mergeState?.merges?.delegates.find(d => d.me);
    return mine?.revision && mine.revision !== mergeState?.revision
      ? { number: numbers[mine.revision], head: mine.head }
      : undefined;
  });
  // Merging in place of that merge by moving the local key's branch to the
  // head of this revision, which drops only the commits of the other.
  const reset = $derived.by(() => {
    if (!current || !mergeState?.resettable || !replaced?.head || !shown) {
      return undefined;
    }
    const from = replaced.head;
    const to = shown.head;
    switch (status?.status) {
      case "alreadyInBranch":
        return { from, to, back: true };
      case "needsRebase":
        return { from, to, back: false };
      case "targetNotAgreed":
        return status.reason.kind === "forked" ||
          status.reason.kind === "strayed"
          ? { from, to, back: false }
          : undefined;
      default:
        return undefined;
    }
  });
  // Whether the status is that of the selected revision. Until it is, the
  // buttons ignore clicks but keep their look, so that switching revisions
  // doesn't flash them disabled.
  const current = $derived(mergeState?.revision === revisionId);
  const needsRebase = $derived(status?.status === "needsRebase");
  const detail = $derived(needsRebase ? rebaseStatus : status);
  const target = $derived(mergeState?.target ?? "");
  const revision = $derived(formatOid(revisionId));

  // The tip of the target branch, where the status has one.
  const onto = $derived(status && "onto" in status ? status.onto : undefined);
  // The subject of the commit at `onto`, once loaded.
  let ontoSubject: { onto: string; subject: string } | undefined = $state();
  $effect(() => {
    const tip = onto;
    if (!expanded || !tip || ontoSubject?.onto === tip) {
      return;
    }
    invoke<Commit>("repo_commit", { rid, sha: tip })
      .then(commit => {
        if (onto === tip) {
          ontoSubject = { onto: tip, subject: commit.summary };
        }
      })
      .catch(e => console.error("Loading the tip of the target failed", e));
  });
  // The most characters of the subject that the tooltip shows.
  const SUBJECT_LENGTH = 60;
  const branchTitle = $derived.by(() => {
    if (!onto) {
      return `Show ${target}`;
    }
    const subject =
      ontoSubject?.onto === onto
        ? ontoSubject.subject.length > SUBJECT_LENGTH
          ? `${ontoSubject.subject.slice(0, SUBJECT_LENGTH - 1)}…`
          : ontoSubject.subject
        : "";
    return `Show ${target}, at ${formatOid(onto)} ${subject}`.trimEnd();
  });

  $effect(() => {
    if (
      expanded &&
      current &&
      needsRebase &&
      !reset &&
      rebaseStatus === undefined
    ) {
      error = undefined;
      void refreshRebase();
    }
  });

  // Runs a write on the selected revision. The keys that the write
  // invalidates read the status again.
  async function write<T>(run: () => Promise<T>): Promise<T | undefined> {
    writing = true;
    error = undefined;
    try {
      const result = await run();
      closeFocused();
      return result;
    } catch (e) {
      error = describeMergeError(
        e,
        `${target} or the patch changed. Check again.`,
      );
      return undefined;
    } finally {
      writing = false;
    }
  }

  // `onto` is the tip of the target branch that the status was read for.
  async function merge(onto: string) {
    await write(() =>
      invoke("merge_patch", {
        rid,
        cobId: patchId,
        revision: revisionId,
        onto,
        opts: { announce: $nodeRunning && $announce },
      }),
    );
  }

  async function resetAndMerge(from: string, to: string) {
    await write(() =>
      invoke("adopt_merge", {
        rid,
        cobId: patchId,
        revision: revisionId,
        expectedHead: to,
        resetFrom: from,
        opts: { announce: $nodeRunning && $announce },
      }),
    );
  }

  async function rebase(onto: string) {
    const rebased = await write(() =>
      invoke<string>("rebase_patch", {
        rid,
        cobId: patchId,
        revision: revisionId,
        onto,
        opts: { announce: $nodeRunning && $announce },
      }),
    );
    if (rebased !== undefined) {
      onRebased(rebased);
    }
  }

  // The merges of the delegates, where more than one has to merge.
  const merges = $derived(
    current && mergeState?.merges && mergeState.merges.threshold > 1
      ? mergeState.merges
      : undefined,
  );
  // Whether a merge of the selected revision would not count with those of
  // other delegates.
  const splits = $derived(mergedElsewhere(merges, revisionId).length > 0);
</script>

<style>
  .panel {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    padding: 1.25rem;
    width: 30rem;
    border: 1px solid var(--color-border-subtle);
    border-radius: var(--border-radius-sm);
    background-color: var(--color-surface-canvas);
    font: var(--txt-body-m-regular);
    color: var(--color-text-primary);
  }
  .note {
    margin-top: 0.25rem;
    font: var(--txt-body-s-regular);
    color: var(--color-text-tertiary);
  }
  .error {
    color: var(--color-feedback-error-text);
  }
  .title {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.375rem;
    margin-bottom: 0.25rem;
    padding-bottom: 1rem;
    border-bottom: 1px solid var(--color-border-subtle);
  }
  .picker {
    position: relative;
  }
  .picker-list {
    position: absolute;
    top: calc(100% + 0.25rem);
    /* The popover opens at the right edge of the window, so the list grows to
       the left. */
    right: 0;
    z-index: 1;
    box-shadow: var(--elevation-low);
  }
  /* Room for the borders of chips when the text wraps. */
  .with-chips {
    line-height: 1.5rem;
  }
  /* Green, as the button merges a revision that can be merged cleanly. */
  .merge {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
    height: 2rem;
    padding: 0 0.75rem;
    border: 0;
    border-radius: var(--border-radius-sm);
    background-color: var(--color-feedback-success-fill);
    color: var(--color-text-on-brand);
    cursor: pointer;
    white-space: nowrap;
  }
  .merge:hover:not(:disabled),
  .merge:focus-visible:not(:disabled) {
    background-color: var(--color-feedback-success-fill-hover);
  }
  .merge:active:not(:disabled) {
    background-color: var(--color-feedback-success-fill-active);
  }
  /* Blue while CI runs or its status loads, red once it failed. */
  .merge.ci-pending {
    background-color: var(--color-surface-brand-secondary);
  }
  .merge.ci-pending:hover:not(:disabled),
  .merge.ci-pending:focus-visible:not(:disabled) {
    background-color: var(--color-surface-brand-primary);
  }
  .merge.ci-failed {
    background-color: var(--color-feedback-error-fill);
  }
  .merge.ci-failed:hover:not(:disabled),
  .merge.ci-failed:focus-visible:not(:disabled) {
    background-color: var(--color-feedback-error-fill-hover);
  }
  .merge.ci-failed:active:not(:disabled) {
    background-color: var(--color-feedback-error-fill-active);
  }
  .ci-confirm {
    display: flex;
    align-items: center;
    height: 2rem;
    gap: 0.375rem;
    margin-right: auto;
    color: var(--color-feedback-warning-text);
    font: var(--txt-body-m-regular);
  }
  .merge-icon {
    display: inline-flex;
  }
  .merge:disabled {
    cursor: default;
    opacity: 0.6;
  }
  .actions {
    margin-top: 0.5rem;
    display: flex;
    justify-content: flex-end;
    gap: 0.5rem;
  }
</style>

{#snippet branch(flush = false)}
  {#if target}
    <BranchChip
      {rid}
      branch={target}
      title={branchTitle}
      {flush}
      onnavigate={closeFocused} />
  {:else}
    …
  {/if}
{/snippet}

{#snippet thresholdNote()}
  {#if merges}
    {@const total = merges.delegates.length}
    <br />
    To update {@render branch()}, {merges.threshold} of {total} delegates need to
    merge this revision.
  {/if}
{/snippet}

{#snippet rebaseCommands()}
  <Command
    command={`rad patch checkout ${formatOid(patchId)}`}
    styleWidth="100%" />
  <Command command={`git rebase rad/${target}`} styleWidth="100%" />
  <Command command="git push --force" styleWidth="100%" />
{/snippet}

{#snippet mergeActions(run: () => Promise<void>)}
  {#if error}
    <span class="error" role="alert">{error}</span>
  {:else if blocked()}
    <span class="note">{blocked()}</span>
  {/if}
  <div class="actions">
    {#if confirming}
      <span class="ci-confirm">
        <Icon name="warning" />
        {#if splits}
          Merges won't add up
        {:else if ci === "failed"}
          CI failed
        {:else if ci === "started"}
          CI still running…
        {:else}
          CI still loading…
        {/if}
      </span>
    {/if}
    <Button
      variant="outline"
      onclick={() => (confirming ? (confirming = false) : closeFocused())}>
      {confirming ? "Back" : "Cancel"}
    </Button>
    <button
      class="merge txt-body-m-medium"
      class:ci-failed={ci === "failed" || splits}
      class:ci-pending={!splits && (ci === "started" || ci === "loading")}
      disabled={writing || blocked() !== undefined}
      aria-disabled={!current}
      onclick={() => {
        if (current) mergeOrConfirm(run);
      }}>
      <!-- Hidden, so that the button's name starts with its text. -->
      <span class="merge-icon" aria-hidden="true">
        <Icon name="patch-merged" />
      </span>
      {confirming ? "Merge anyway" : "Merge"}
    </button>
  </div>
{/snippet}

{#snippet ciRow()}
  {#if shown}
    <JobCob {rid} commit={shown.head}>
      {#snippet label()}
        <span title="CI checks run on the last commit of the revision">CI</span>
      {/snippet}
    </JobCob>
  {/if}
{/snippet}

{#snippet mergesRow()}
  {#if merges}
    <MergesRow
      {merges}
      {revisionId}
      {numbers}
      cosign={mergeState?.cosign ?? false}
      {onSelectRevision} />
  {/if}
{/snippet}

{#if status ? status.status !== "notAllowed" && status.status !== "merged" && status.status !== "mergedByMe" : expected}
  <Popover placement="bottom-end" bind:expanded>
    {#snippet toggle(onclick)}
      <Button
        variant="naked"
        title={`Merge this revision into ${target}`}
        {onclick}
        active={expanded}>
        <Icon name="patch-merged" />
        <span class="global-hide-on-medium-desktop-down">Merge</span>
      </Button>
    {/snippet}
    {#snippet popover()}
      <div class="panel">
        <div class="title">
          Merge
          <span class="picker">
            <Button
              variant="outline"
              title="Choose the revision to merge"
              active={picking}
              onclick={() => (picking = !picking)}>
              <Icon name="revision" />
              <span
                style:color={laterRevisions
                  ? "var(--color-feedback-warning-text)"
                  : "var(--color-text-secondary)"}>
                Revision {revisionNumber} of {revisions.length}
              </span>
              <span class="txt-id">{revision}</span>
              {#if selected}
                <NodeId {...authorForNodeId(selected.author)} avatarOnly />
              {/if}
              <Icon name={picking ? "chevron-up" : "chevron-down"} />
            </Button>
            {#if picking}
              <div class="picker-list">
                {@render revisionList(id => {
                  picking = false;
                  onSelectRevision(id);
                })}
              </div>
            {/if}
          </span>
          into {@render branch(true)}
        </div>
        {#if replaced && current && !reset}
          <span class="note">
            You merged revision r{replaced.number}. Merging revision r{revisionNumber}
            replaces that merge.
          </span>
        {/if}
        {#if reset}
          <span class="with-chips">
            You merged revision r{replaced?.number}. Merging revision r{revisionNumber}
            replaces that merge, and your {@render branch()}
            {reset.back ? "moves back" : "moves"} to this revision.
            {@render thresholdNote()}
          </span>
          {@render mergesRow()}
          {@render ciRow()}
          <span class="note">
            The commits of revision r{replaced?.number} that it drops stay in the
            patch.
          </span>
          {@render mergeActions(() => resetAndMerge(reset.from, reset.to))}
        {:else if needsRebase && !(detail?.status === "unsupported" && detail.reason === "alreadyInTarget")}
          <span>Only fast-forward merges are supported.</span>
          <span class="with-chips">
            This revision is not based on the tip of {@render branch()} and needs
            a rebase first.
          </span>
        {/if}
        {#if reset}
          <!-- Shown above. -->
        {:else if failed}
          <span class="error" role="alert">
            Couldn't check whether this patch can be merged.
          </span>
        {:else if status === undefined}
          <span class="note">Checking…</span>
        {:else if detail === undefined}
          {#if error}
            <span class="error" role="alert">{error}</span>
          {:else}
            <span class="note">Checking whether a rebase is possible…</span>
          {/if}
        {:else if detail.status === "fastForward" || detail.status === "alreadyInBranch"}
          {#if detail.status === "fastForward"}
            <span class="with-chips">
              This revision can be cleanly merged with a fast-forward.
              {@render thresholdNote()}
            </span>
            {@render mergesRow()}
            {@render ciRow()}
            {#if mergeState?.cosign}
              <span class="note">
                Other delegates merged this patch already. This moves your
                {@render branch()} to their commit and adds your merge to theirs.
              </span>
            {/if}
          {:else}
            <span>
              Your {@render branch()} already contains this revision. Merging records
              that on the patch.
              {@render thresholdNote()}
            </span>
            {@render mergesRow()}
          {/if}
          {#if laterRevisions}
            <span class="note">
              This isn't the latest revision. The merge won't include changes
              from revision r{revisionNumber + 1} or later.
            </span>
          {/if}
          {@render mergeActions(() => merge(detail.onto))}
        {:else if detail.status === "targetNotAgreed"}
          {@const reason = detail.reason}
          {#if reason.kind === "forked"}
            <span class="with-chips">
              The delegates' {@render branch()} has forked. Merging now could fork
              it further.
            </span>
            <span class="note">
              Adopt one of the sides of {target} first.
            </span>
          {:else if reason.kind === "strayed"}
            <span class="with-chips">
              Your {@render branch()} has commits the other delegates don't.
            </span>
            <span class="note">Adopt their {target} first.</span>
          {:else if reason.threshold > 0}
            <span class="with-chips">
              {@render branch()} needs {reason.threshold}
              {pluralize("delegate", reason.threshold)} to agree, but only {reason.known}
              of their branches
              {reason.known === 1 ? "is" : "are"} on this device.
            </span>
            <span class="note">Sync to fetch the others.</span>
          {:else}
            <span class="with-chips">
              It's unclear where {@render branch()} is.
            </span>
          {/if}
          <div class="actions">
            <Button
              variant="outline"
              onclick={() => {
                closeFocused();
                requestBranchState(rid, target);
                void router.push({
                  resource: "repo.home",
                  rid,
                  revision: target,
                });
              }}>
              Show {target}
            </Button>
          </div>
        {:else if detail.status === "rebaseClean"}
          <span class="note">
            A rebase publishes a new revision of {detail.commits}
            {pluralize("commit", detail.commits)} in your name. The new commits are
            not signed.
            {#if laterRevisions}
              This isn't the latest revision. The rebased revision won't include
              changes from revision r{revisionNumber + 1} or later.
            {/if}
          </span>
          {#if error}
            <span class="error" role="alert">{error}</span>
          {:else if blocked()}
            <span class="note">{blocked()}</span>
          {/if}
          <div class="actions">
            <Button variant="outline" onclick={closeFocused}>Cancel</Button>
            <Button
              variant="secondary"
              disabled={writing || blocked() !== undefined}
              onclick={() => {
                if (current) void rebase(detail.onto);
              }}>
              Rebase
            </Button>
          </div>
        {:else if detail.status === "overlaps"}
          <span class="with-chips">
            Both this revision and {@render branch()} changed these files, so it can't
            be rebased cleanly.
          </span>
          <OverlapPaths paths={detail.paths} />
          <span>Rebase in your working copy:</span>
          {@render rebaseCommands()}
        {:else if detail.status !== "unsupported"}
          <!-- The other statuses show no button or have no dry run. -->
        {:else if detail.reason === "archived"}
          <span>An archived patch cannot be merged. Reopen it first.</span>
        {:else if detail.reason === "missingCommits"}
          <span>The commits of this revision are not on this device yet.</span>
        {:else if detail.reason === "alreadyInTarget"}
          <span>
            {@render branch()} already has the changes of this revision, but not its
            commits, so there is nothing to merge.
          </span>
        {:else}
          <span>
            {#if detail.reason === "mergeCommits"}
              It has merge commits.
            {:else}
              It shares no history with {@render branch()}.
            {/if}
            Rebase it in your working copy:
          </span>
          {@render rebaseCommands()}
        {/if}
      </div>
    {/snippet}
  </Popover>
{/if}
