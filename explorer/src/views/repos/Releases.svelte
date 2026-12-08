<script lang="ts">
  import type { BaseUrl, Release, ReleaseScope, Repo } from "@http-client";
  import type { RepoNode } from "./router";

  import { HttpdClient } from "@http-client";
  import { fetchReleasesPage } from "./router";
  import { replaceUrl } from "@app/lib/router";
  import { baseUrlToString } from "@app/lib/utils";

  import Button from "@app/components/Button.svelte";
  import CobSearch from "./CobSearch.svelte";
  import ErrorMessage from "@app/components/ErrorMessage.svelte";
  import Icon from "@app/components/Icon.svelte";
  import Layout from "./Layout.svelte";
  import Link from "@app/components/Link.svelte";
  import List from "@app/components/List.svelte";
  import Loading from "@app/components/Loading.svelte";
  import Placeholder from "@app/components/Placeholder.svelte";
  import ReleaseTeaser from "@app/views/repos/Release/ReleaseTeaser.svelte";
  import Separator from "./Separator.svelte";
  import UntrustedWarning from "@app/views/repos/Release/UntrustedWarning.svelte";

  export let baseUrl: BaseUrl;
  export let releases: Release[];
  export let lastPageFull: boolean;
  export let repo: Repo;
  export let repoId: string;
  export let scope: ReleaseScope;
  export let showFilters: boolean;
  export let node: RepoNode;
  export let q: string | undefined = undefined;
  export let searchAvailable: boolean;

  let loading = false;
  let page = 0;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  let error: any;
  let allReleases: Release[];
  let morePages: boolean;

  $: {
    allReleases = releases;
    morePages = lastPageFull;
    page = 0;
  }

  $: delegateIds = new Set(repo.delegates.map(d => d.id));

  // Without counts per scope, the segments go without counters.
  $: counts = repo.cobs?.releases;

  $: showSearch =
    searchAvailable &&
    (Boolean(q) ||
      (counts ? counts.delegate + counts.other > 0 : allReleases.length > 0));

  const api = new HttpdClient(baseUrl);

  async function loadReleases(): Promise<void> {
    loading = true;
    // Only advance the cursor once the page is in hand, so a failed load
    // doesn't leave a gap behind on retry.
    const next = page + 1;
    try {
      const response = await fetchReleasesPage(
        api,
        repo.rid,
        Promise.resolve(repo.delegates),
        scope,
        q,
        next,
      );
      allReleases = [...allReleases, ...response.releases];
      morePages = response.morePages;
      page = next;
    } catch (e) {
      error = e;
    } finally {
      loading = false;
    }
  }

  function search(event: CustomEvent<string | undefined>) {
    void replaceUrl({
      resource: "repo.releases",
      repo: repoId,
      node: baseUrl,
      scope,
      q: event.detail,
    });
  }

  // The count for the current filter isn't in repo metadata, so offer "More"
  // while the last page came back full; a short page means we've reached the
  // end.
  $: showMoreButton = !loading && !error && morePages;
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
  .warning {
    padding: 0.75rem 1rem;
    border-bottom: 1px solid var(--color-border-subtle);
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
  .hover {
    background-color: var(--color-surface-strong);
    color: var(--color-text-primary);
  }
  .title-counter {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }
  .more {
    margin-top: 2rem;
    min-height: 3rem;
    display: flex;
    align-items: center;
    justify-content: center;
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
  }
</style>

<Layout {node} {baseUrl} {repo} {repoId} activeTab="releases">
  <svelte:fragment slot="breadcrumb">
    <Separator />
    <Link
      route={{
        resource: "repo.releases",
        repo: repoId,
        node: baseUrl,
      }}>
      Releases
    </Link>
  </svelte:fragment>
  <svelte:fragment slot="header">
    {#if showFilters || showSearch}
      <div class="header">
        {#if showFilters}
          <Link
            route={{
              resource: "repo.releases",
              repo: repoId,
              node: baseUrl,
              q,
            }}>
            <Button
              let:hover
              variant={scope === "trusted" ? "gray" : "background"}>
              <Icon name="badge" />
              <div class="title-counter">
                Delegates
                {#if counts}
                  <span
                    class="counter"
                    class:selected={scope === "trusted"}
                    class:hover={hover && scope !== "trusted"}>
                    {counts.delegate}
                  </span>
                {/if}
              </div>
            </Button>
          </Link>
          <Link
            route={{
              resource: "repo.releases",
              repo: repoId,
              node: baseUrl,
              scope: "untrusted",
              q,
            }}>
            <Button
              let:hover
              title="Non-delegates"
              variant={scope === "untrusted" ? "gray" : "background"}>
              <Icon name="avatar-incognito" />
              <div class="title-counter">
                Others
                {#if counts}
                  <span
                    class="counter"
                    class:selected={scope === "untrusted"}
                    class:hover={hover && scope !== "untrusted"}>
                    {counts.other}
                  </span>
                {/if}
              </div>
            </Button>
          </Link>
        {/if}
        {#if showSearch}
          <CobSearch
            value={q}
            placeholder="Search releases…"
            on:search={search} />
        {/if}
      </div>
    {/if}
    {#if scope === "untrusted"}
      <div class="warning">
        <UntrustedWarning
          text="Not from delegates. Only download from authors you trust." />
      </div>
    {/if}
  </svelte:fragment>

  <List items={allReleases}>
    <ReleaseTeaser
      slot="item"
      let:item
      {baseUrl}
      {repoId}
      {delegateIds}
      release={item} />
  </List>

  {#if error}
    <ErrorMessage
      title="Couldn't load releases"
      description="Please make sure you are able to connect to the seed:"
      seed={baseUrlToString(api.baseUrl)}
      {error} />
  {/if}

  {#if allReleases.length === 0 && !error}
    <div class="placeholder">
      <Placeholder
        iconName="parcel"
        caption={q
          ? "No releases match"
          : !showFilters
            ? "No releases"
            : scope === "trusted"
              ? "No releases by delegates"
              : "No releases by others"} />
    </div>
  {/if}

  {#if loading || showMoreButton}
    <div class="more">
      {#if loading}
        <Loading noDelay small center />
      {/if}

      {#if showMoreButton}
        <Button size="large" variant="outline" on:click={loadReleases}>
          More
        </Button>
      {/if}
    </div>
  {/if}
</Layout>
