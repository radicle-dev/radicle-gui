<script lang="ts">
  import type { CobAuthorsFetch } from "@bindings/cob/CobAuthorsFetch";
  import type { CobMissing } from "@bindings/cob/CobMissing";
  import type { RepoInfo } from "@bindings/repo/RepoInfo";

  import { listen } from "@tauri-apps/api/event";
  import { get } from "svelte/store";

  import { invoke } from "@app/lib/invoke";
  import * as router from "@app/lib/router";
  import { publicKeyFromDid } from "@app/lib/utils";

  import CopyableId from "@app/components/CopyableId.svelte";
  import FetchMissing from "@app/components/FetchMissing.svelte";
  import Icon from "@app/components/Icon.svelte";
  import NodeId from "@app/components/NodeId.svelte";
  import Topbar from "@app/components/Topbar.svelte";
  import Layout from "@app/views/repo/Layout.svelte";

  interface Props {
    repo: RepoInfo;
    kind: "issue" | "patch";
    id: string;
    missing: CobMissing;
  }

  const { repo, kind, id, missing }: Props = $props();

  function reload() {
    void router.replace(get(router.activeUnloadedRouteStore));
  }

  // Desktop restores what it can from local history in the background. Once
  // that brings back this one, loading the page again opens it.
  $effect(() => {
    const rid = repo.rid;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    void listen<{ rid: string; kind: string; id: string }>(
      "cob_restored",
      event => {
        if (event.payload.rid === rid && event.payload.id === id) reload();
      },
    ).then(fn => {
      if (cancelled) fn();
      else unlisten = fn;
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  });

  function openList() {
    void router.push(
      kind === "patch"
        ? { resource: "repo.patches", rid: repo.rid, status: undefined }
        : { resource: "repo.issues", rid: repo.rid, status: "open" },
    );
  }

  async function fetchMissing(follow: string[]) {
    const outcome = await invoke<CobAuthorsFetch>("fetch_cob_authors", {
      rid: repo.rid,
      kind,
      cobId: id,
      follow,
    });
    // Loading the page again shows the object if it can be by now, or who
    // is still missing.
    reload();
    return { reached: outcome.reached, complete: outcome.missing.length === 0 };
  }
</script>

<style>
  .page {
    display: flex;
    flex-direction: column;
    height: 100%;
  }
  .breadcrumb {
    display: flex;
    align-items: center;
    gap: 0.375rem;
    min-width: 0;
  }
  .breadcrumb-link {
    cursor: pointer;
    background: none;
    border: none;
    padding: 0;
    font: var(--txt-body-m-regular);
    color: var(--color-text-secondary);
    white-space: nowrap;
  }
  .breadcrumb-link:hover {
    color: var(--color-text-primary);
  }
  .breadcrumb-title {
    color: var(--color-text-primary);
    font: var(--txt-body-m-medium);
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .content {
    display: grid;
    place-items: center;
    flex: 1;
    min-height: 0;
  }
  .inner {
    display: flex;
    flex-direction: column;
    gap: 1.5rem;
    padding: 1rem;
    width: min(100%, 48rem);
    margin-bottom: 3rem;
  }
  .heading {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font: var(--txt-heading-l);
    color: var(--color-text-primary);
  }
  .heading .icon {
    display: flex;
    color: var(--color-feedback-warning-text);
  }
  .section {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  .label {
    font: var(--txt-body-m-semibold);
    color: var(--color-text-primary);
  }
  .body {
    font: var(--txt-body-l-regular);
    color: var(--color-text-primary);
  }
  .people {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
</style>

<Layout>
  <div class="page">
    <Topbar>
      <div class="breadcrumb">
        <Icon name={kind} />
        <button class="breadcrumb-link" onclick={openList}>
          {kind === "patch" ? "Patches" : "Issues"}
        </button>
        <Icon name="chevron-right" />
        <span class="breadcrumb-title">{id}</span>
      </div>
    </Topbar>
    <div class="content">
      <div class="inner">
        <div class="section">
          <div class="heading">
            <span class="icon"><Icon name="warning" /></span>
            {kind === "patch" ? "Unknown patch" : "Unknown issue"}
          </div>
          <CopyableId {id}>{id}</CopyableId>
        </div>

        <div class="body">
          This {kind} can't be shown because none of its changes can be verified.
          Verifying them takes the signed references of the people who made them,
          and some of them are missing on this device.
        </div>

        {#if missing.authors.length === 0}
          <div class="body">
            Only your own references to it are missing. Desktop brings them back
            from your history when it can, and this page opens the {kind}
            once that's done.
          </div>
        {:else}
          <div class="section">
            <div class="label">Missing signed references from</div>
            <div class="people">
              {#each missing.authors as person (person.did)}
                <NodeId
                  publicKey={publicKeyFromDid(person.did)}
                  alias={person.alias} />
              {/each}
            </div>
          </div>

          <FetchMissing
            rid={repo.rid}
            key={`${repo.rid}:${kind}:${id}`}
            people={missing.authors}
            toFollow={missing.toFollow}
            run={fetchMissing}
            onJoined={reload} />
        {/if}
      </div>
    </div>
  </div>
</Layout>
