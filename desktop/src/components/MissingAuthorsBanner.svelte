<script lang="ts">
  import type { CobAuthorsFetch } from "@bindings/cob/CobAuthorsFetch";
  import type { CobKind } from "@bindings/cob/CobKind";

  import type { CheckedMissing } from "@app/lib/cobQueries";
  import { invoke } from "@app/lib/invoke";
  import { repoFetching } from "@app/lib/repoFetch.svelte";
  import { publicKeyFromDid } from "@app/lib/utils";

  import FetchMissing, { lastFetch } from "@app/components/FetchMissing.svelte";
  import Icon from "@app/components/Icon.svelte";
  import NodeId from "@app/components/NodeId.svelte";
  import Popover from "@app/components/Popover.svelte";
  import WarningButton from "@app/components/WarningButton.svelte";

  interface Props {
    rid: string;
    kind: CobKind;
    id: string;
    missing: CheckedMissing | undefined;
  }

  const { rid, kind, id, missing }: Props = $props();

  const losses: Record<CobKind, string> = {
    issue: "Comments, edits, labels or a status change may be missing.",
    patch:
      "Revisions, reviews or a merge may be missing. Fetch before reviewing or merging.",
    board:
      "Columns, cards or moves may be missing, and removed cards may be back.",
    release:
      "Artifacts, attestations or redactions may be missing. Downloads wait until the release can be verified.",
  };

  const authors = $derived(missing?.authors ?? []);
  const blocking = $derived(missing?.blocking ?? []);
  const blocked = $derived(blocking.length > 0);
  // Boards and releases also warn about authors that only need fetching, as
  // what they hide can matter beyond this page.
  const shown = $derived(
    authors.length > 0 ||
      blocked ||
      ((kind === "board" || kind === "release") &&
        missing?.unverified === true),
  );

  const fetching = $derived(repoFetching(rid));
  const fetchKey = $derived(`${rid}:${kind}:${id}`);
  const last = $derived(lastFetch(fetchKey));

  async function fetchMissing(follow: string[]) {
    const outcome = await invoke<CobAuthorsFetch>("fetch_cob_authors", {
      rid,
      kind,
      cobId: id,
      follow,
    });
    return { reached: outcome.reached, complete: outcome.missing.length === 0 };
  }
</script>

<style>
  .strip {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-height: 2.5rem;
    padding: 0.25rem 0.75rem;
    border: 1px solid var(--color-feedback-warning-border);
    border-radius: var(--border-radius-md);
    background-color: var(--color-feedback-warning-bg);
    color: var(--color-text-primary);
  }
  .message {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }
  .details {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    width: 30rem;
    padding: 1rem;
    border-radius: var(--border-radius-md);
    border: 1px solid var(--color-border-subtle);
    background-color: var(--color-surface-canvas);
  }
  .people {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.25rem 0.75rem;
  }
  .secondary {
    color: var(--color-text-secondary);
  }
</style>

{#if missing && shown}
  <div>
    <div class="strip txt-body-m-regular">
      <div class="message">
        <Icon name="warning" />
        <span>
          {#if blocked}
            You can't change this {kind} until its missing changes are fetched
          {:else}
            Some changes to this {kind} can't be verified
          {/if}
          {#if fetching}
            <span class="secondary">· Fetching</span>
          {:else if last?.result && !last.result.complete}
            <span class="secondary">· Fetching didn't find them</span>
          {/if}
        </span>
      </div>
      <Popover placement="bottom-end">
        {#snippet toggle(onclick)}
          <WarningButton {onclick}>What's missing?</WarningButton>
        {/snippet}
        {#snippet popover()}
          <div class="details txt-body-m-regular">
            {#if blocked}
              <span>
                Your version of this {kind} builds on changes that can't be verified.
                Saving a change on top of what remains would make your copy look rewritten
                to others, so changing it waits until they can be verified.
              </span>
              <div class="people">
                <span class="secondary">
                  Changing it needs the signed references of
                </span>
                {#each blocking as person (person.did)}
                  <NodeId
                    publicKey={publicKeyFromDid(person.did)}
                    alias={person.alias} />
                {/each}
              </div>
            {/if}
            {#if authors.length > 0}
              <span>
                {blocked ? "Those changes are" : "They're"} hidden, along with any
                changes made after them, so what you see may be out of date. {losses[
                  kind
                ]}
              </span>
              <div class="people">
                <span class="secondary">Missing signed references from</span>
                {#each authors as person (person.did)}
                  <NodeId
                    publicKey={publicKeyFromDid(person.did)}
                    alias={person.alias} />
                {/each}
              </div>
              <FetchMissing
                {rid}
                key={fetchKey}
                people={authors}
                toFollow={missing.toFollow}
                run={fetchMissing} />
            {:else if missing.checkFailed}
              <span class="secondary">
                Desktop couldn't check whose changes are missing. Try again
                later.
              </span>
            {:else if !blocked}
              <span class="secondary">
                Only your own references to it are missing. Desktop brings them
                back from your history when it can.
              </span>
            {/if}
          </div>
        {/snippet}
      </Popover>
    </div>
  </div>
{/if}
