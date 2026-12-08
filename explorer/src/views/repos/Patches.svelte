<script lang="ts">
  import type { BaseUrl, Patch, PatchState, Repo } from "@http-client";
  import type { CobFilters, RepoNode } from "./router";

  import { HttpdClient } from "@http-client";

  import {
    PATCHES_PER_PAGE,
    fetchPatchesPage,
    hasCobFilters,
    patchesSearch,
  } from "./router";
  import { replaceUrl } from "@app/lib/router";
  import { baseUrlToString, hasMorePages } from "@app/lib/utils";

  import Button from "@app/components/Button.svelte";
  import ErrorMessage from "@app/components/ErrorMessage.svelte";
  import Icon from "@app/components/Icon.svelte";
  import Layout from "./Layout.svelte";
  import Link from "@app/components/Link.svelte";
  import ListSearch from "./ListSearch.svelte";
  import List from "@app/components/List.svelte";
  import Loading from "@app/components/Loading.svelte";
  import PatchTeaser from "./Patch/PatchTeaser.svelte";
  import Placeholder from "@app/components/Placeholder.svelte";
  import Separator from "./Separator.svelte";

  export let baseUrl: BaseUrl;
  export let patches: Patch[];
  export let repo: Repo;
  export let repoId: string;
  export let status: PatchState["status"];
  export let node: RepoNode;
  export let filters: CobFilters;
  export let searchAvailable: boolean;

  let loading = false;
  let searchOpen = false;
  let page = 0;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  let error: any;
  let allPatches: Patch[];

  $: {
    allPatches = patches;
    page = 0;
  }

  const api = new HttpdClient(baseUrl);

  async function loadMore(status: PatchState["status"]): Promise<void> {
    loading = true;
    page += 1;
    try {
      const response = await fetchPatchesPage(
        api,
        repo.rid,
        status,
        filters,
        page,
      );
      allPatches = [...allPatches, ...response];
    } catch (e) {
      error = e;
    } finally {
      loading = false;
    }
  }

  function changeFilters(event: CustomEvent<CobFilters>) {
    void replaceUrl({
      resource: "repo.patches",
      repo: repoId,
      node: baseUrl,
      search: patchesSearch(status, event.detail),
    });
  }

  $: totalForStatus = repo.cobs?.patches?.[status];
  // Without counts, go by what the page loaded.
  $: hasPatches = repo.cobs?.patches
    ? Object.values(repo.cobs.patches).some(count => count > 0)
    : allPatches.length > 0;
  $: showEmpty = hasCobFilters(filters)
    ? allPatches.length === 0 && !loading && !error
    : totalForStatus === 0;

  $: showMoreButton =
    !loading &&
    !error &&
    hasMorePages(
      allPatches.length,
      page + 1,
      PATCHES_PER_PAGE,
      hasCobFilters(filters) ? undefined : totalForStatus,
    );
</script>

<style>
  .header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.25rem;
    padding: 1rem;
    border-bottom: 1px solid var(--color-border-subtle);
  }
  .more {
    margin-top: 2rem;
    min-height: 3rem;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .counter {
    border-radius: var(--border-radius-sm);
    background-color: var(--color-surface-mid);
    color: var(--color-text-tertiary);
    padding: 0 0.25rem;
    min-width: 1.5rem;
    text-align: center;
  }
  .selected {
    background-color: var(--color-surface-alpha-subtle);
    color: var(--color-text-primary);
  }
  .title-counter {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }
  .placeholder {
    height: calc(100% - 4rem);
    display: flex;
    align-items: center;
    justify-content: center;
  }
  @media (max-width: 719.98px) {
    .placeholder {
      height: calc(100vh - 10rem);
    }
    .header.searching > :global(a) {
      display: none;
    }
    .title-counter:not(.active) {
      display: none;
    }
  }
</style>

<Layout {node} {baseUrl} {repo} {repoId} activeTab="patches">
  <svelte:fragment slot="breadcrumb">
    <Separator />
    <Link
      route={{
        resource: "repo.patches",
        repo: repoId,
        node: baseUrl,
      }}>
      Patches
    </Link>
  </svelte:fragment>
  <div slot="header" class="header" class:searching={searchOpen}>
    <Link
      route={{
        resource: "repo.patches",
        repo: repoId,
        node: baseUrl,
        search: patchesSearch("open", filters),
      }}>
      <Button variant={status === "open" ? "gray" : "background"}>
        <Icon name="patch" />
        <div class="title-counter" class:active={status === "open"}>
          Open
          {#if repo.cobs?.patches}
            <span class="counter" class:selected={status === "open"}>
              {repo.cobs.patches.open}
            </span>
          {/if}
        </div>
      </Button>
    </Link>
    <Link
      route={{
        resource: "repo.patches",
        repo: repoId,
        node: baseUrl,
        search: patchesSearch("draft", filters),
      }}>
      <Button variant={status === "draft" ? "gray" : "background"}>
        <Icon name="patch-draft" />
        <div class="title-counter" class:active={status === "draft"}>
          Draft
          {#if repo.cobs?.patches}
            <span class="counter" class:selected={status === "draft"}>
              {repo.cobs.patches.draft}
            </span>
          {/if}
        </div>
      </Button>
    </Link>
    <Link
      route={{
        resource: "repo.patches",
        repo: repoId,
        node: baseUrl,
        search: patchesSearch("archived", filters),
      }}>
      <Button variant={status === "archived" ? "gray" : "background"}>
        <Icon name="patch-archived" />
        <div class="title-counter" class:active={status === "archived"}>
          Archived
          {#if repo.cobs?.patches}
            <span class="counter" class:selected={status === "archived"}>
              {repo.cobs.patches.archived}
            </span>
          {/if}
        </div>
      </Button>
    </Link>
    <Link
      route={{
        resource: "repo.patches",
        repo: repoId,
        node: baseUrl,
        search: patchesSearch("merged", filters),
      }}>
      <Button variant={status === "merged" ? "gray" : "background"}>
        <Icon name="patch-merged" />
        <div class="title-counter" class:active={status === "merged"}>
          Merged
          {#if repo.cobs?.patches}
            <span class="counter" class:selected={status === "merged"}>
              {repo.cobs.patches.merged}
            </span>
          {/if}
        </div>
      </Button>
    </Link>
    {#if searchAvailable && (hasPatches || hasCobFilters(filters))}
      <ListSearch
        bind:expanded={searchOpen}
        {baseUrl}
        rid={repo.rid}
        delegates={repo.delegates}
        kind="patches"
        {filters}
        placeholder="Search, or filter with author: assignee: label:"
        on:change={changeFilters} />
    {/if}
  </div>

  <List items={allPatches}>
    <PatchTeaser slot="item" let:item {baseUrl} {repoId} patch={item} />
  </List>

  {#if error}
    <ErrorMessage
      title="Couldn’t load patches"
      description="Please make sure you are able to connect to the seed:"
      seed={baseUrlToString(api.baseUrl)}
      {error} />
  {/if}

  {#if showEmpty}
    <div class="placeholder">
      <Placeholder
        iconName="patch"
        caption={hasCobFilters(filters)
          ? "No patches match"
          : `No ${status} patches`} />
    </div>
  {/if}

  {#if loading || showMoreButton}
    <div class="more">
      {#if loading}
        <div style:margin-top={page === 0 ? "8rem" : ""}>
          <Loading noDelay small={page !== 0} center />
        </div>
      {/if}

      {#if showMoreButton}
        <Button
          size="large"
          variant="outline"
          on:click={() => loadMore(status)}>
          More
        </Button>
      {/if}
    </div>
  {/if}
</Layout>
