<script lang="ts">
  import type { BaseUrl, Issue, IssueState, Repo } from "@http-client";
  import type { CobFilters, RepoNode } from "./router";

  import { HttpdClient } from "@http-client";
  import { ISSUES_PER_PAGE, fetchIssuesPage, hasCobFilters } from "./router";
  import { replaceUrl } from "@app/lib/router";
  import { baseUrlToString, hasMorePages } from "@app/lib/utils";

  import Button from "@app/components/Button.svelte";
  import ErrorMessage from "@app/components/ErrorMessage.svelte";
  import Icon from "@app/components/Icon.svelte";
  import IssueTeaser from "@app/views/repos/Issue/IssueTeaser.svelte";
  import Layout from "./Layout.svelte";
  import Link from "@app/components/Link.svelte";
  import ListSearch from "./ListSearch.svelte";
  import List from "@app/components/List.svelte";
  import Loading from "@app/components/Loading.svelte";
  import Placeholder from "@app/components/Placeholder.svelte";
  import Separator from "./Separator.svelte";

  export let baseUrl: BaseUrl;
  export let issues: Issue[];
  export let repo: Repo;
  export let repoId: string;
  export let status: IssueState["status"];
  export let node: RepoNode;
  export let filters: CobFilters;
  export let searchAvailable: boolean;

  let loading = false;
  let searchOpen = false;
  let page = 0;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  let error: any;
  let allIssues: Issue[];

  $: {
    allIssues = issues;
    page = 0;
  }

  const api = new HttpdClient(baseUrl);

  async function loadIssues(status: IssueState["status"]): Promise<void> {
    loading = true;
    page += 1;
    try {
      const response = await fetchIssuesPage(
        api,
        repo.rid,
        status,
        filters,
        page,
      );
      allIssues = [...allIssues, ...response];
    } catch (e) {
      error = e;
    } finally {
      loading = false;
    }
  }

  function changeFilters(event: CustomEvent<CobFilters>) {
    void replaceUrl({
      resource: "repo.issues",
      repo: repoId,
      node: baseUrl,
      status,
      ...event.detail,
    });
  }

  $: totalForStatus = repo.cobs?.issues?.[status];
  // Without counts, go by what the page loaded.
  $: hasIssues = repo.cobs?.issues
    ? Object.values(repo.cobs.issues).some(count => count > 0)
    : allIssues.length > 0;
  $: showEmpty = hasCobFilters(filters)
    ? allIssues.length === 0 && !loading && !error
    : totalForStatus === 0;

  $: showMoreButton =
    !loading &&
    !error &&
    hasMorePages(
      allIssues.length,
      page + 1,
      ISSUES_PER_PAGE,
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
  }
</style>

<Layout {node} {baseUrl} {repo} {repoId} activeTab="issues">
  <svelte:fragment slot="breadcrumb">
    <Separator />
    <Link
      route={{
        resource: "repo.issues",
        repo: repoId,
        node: baseUrl,
      }}>
      Issues
    </Link>
  </svelte:fragment>
  <div slot="header" class="header" class:searching={searchOpen}>
    <Link
      route={{
        resource: "repo.issues",
        repo: repoId,
        node: baseUrl,
        status: "open",
        ...filters,
      }}>
      <Button variant={status === "open" ? "gray" : "background"}>
        <Icon name="issue" />
        <div class="title-counter">
          Open
          {#if repo.cobs?.issues}
            <span class="counter" class:selected={status === "open"}>
              {repo.cobs.issues.open}
            </span>
          {/if}
        </div>
      </Button>
    </Link>
    <Link
      route={{
        resource: "repo.issues",
        repo: repoId,
        node: baseUrl,
        status: "closed",
        ...filters,
      }}>
      <Button variant={status === "closed" ? "gray" : "background"}>
        <Icon name="issue-closed" />
        <div class="title-counter">
          Closed
          {#if repo.cobs?.issues}
            <span class="counter" class:selected={status === "closed"}>
              {repo.cobs.issues.closed}
            </span>
          {/if}
        </div>
      </Button>
    </Link>
    {#if searchAvailable && (hasIssues || hasCobFilters(filters))}
      <ListSearch
        bind:expanded={searchOpen}
        {baseUrl}
        rid={repo.rid}
        delegates={repo.delegates}
        kind="issues"
        {filters}
        placeholder="Search, or filter with author: assignee: label:"
        on:change={changeFilters} />
    {/if}
  </div>

  <List items={allIssues}>
    <IssueTeaser slot="item" let:item {baseUrl} {repoId} issue={item} />
  </List>

  {#if error}
    <ErrorMessage
      title="Couldn’t load issues"
      description="Please make sure you are able to connect to the seed:"
      seed={baseUrlToString(api.baseUrl)}
      {error} />
  {/if}

  {#if showEmpty}
    <div class="placeholder">
      <Placeholder
        iconName="issue"
        caption={hasCobFilters(filters)
          ? "No issues match"
          : `No ${status} issues`} />
    </div>
  {/if}

  {#if loading || showMoreButton}
    <div class="more">
      {#if loading}
        <Loading noDelay small={page !== 0} center />
      {/if}

      {#if showMoreButton}
        <Button
          size="large"
          variant="outline"
          on:click={() => loadIssues(status)}>
          More
        </Button>
      {/if}
    </div>
  {/if}
</Layout>
