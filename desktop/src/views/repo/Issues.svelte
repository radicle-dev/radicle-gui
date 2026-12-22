<script lang="ts">
  import type { IssueStatus } from "@app/views/repo/router";
  import type { CacheEvent } from "@bindings/cob/CacheEvent";
  import type { Issue } from "@bindings/cob/issue/Issue";
  import type { PaginatedQuery } from "@bindings/cob/PaginatedQuery";
  import type { RepoInfo } from "@bindings/repo/RepoInfo";

  import { DEFAULT_TAKE } from "@app/views/repo/router";
  import { keys } from "@radicle-gui/core/keys";
  import { createQuery, onInvalidate } from "@radicle-gui/ui/lib/query.svelte";
  import delay from "lodash/delay";

  import { cobHealth, repoInfo } from "@app/lib/cobQueries";
  import { searchCobs } from "@app/lib/cobSearch";
  import { debounced } from "@app/lib/debounced.svelte";
  import { channel, invoke } from "@app/lib/invoke";
  import {
    issueCountMismatch,
    resetIssueCounts,
    updateIssueCounts,
  } from "@app/lib/issueCounts.svelte";
  import { createListContextMenu } from "@app/lib/listContextMenu.svelte";
  import { createListHealth } from "@app/lib/listHealth.svelte";
  import { show } from "@app/lib/modal";
  import { overflowFade } from "@app/lib/overflowFade";
  import { createPaginatedList } from "@app/lib/paginatedList.svelte";
  import { queryClient } from "@app/lib/query";
  import * as router from "@app/lib/router";
  import type { SidebarData } from "@app/lib/router/definitions";
  import { modifierKey } from "@app/lib/utils";

  import Button from "@app/components/Button.svelte";
  import CobCacheWarning from "@app/components/CobCacheWarning.svelte";
  import FuzzySearch from "@app/components/FuzzySearch.svelte";
  import HiddenCobsNotice from "@app/components/HiddenCobsNotice.svelte";
  import Icon from "@app/components/Icon.svelte";
  import IssueContextMenu from "@app/components/IssueContextMenu.svelte";
  import IssueTeaser from "@app/components/IssueTeaser.svelte";
  import ScrollArea from "@app/components/ScrollArea.svelte";
  import Topbar from "@app/components/Topbar.svelte";
  import VirtualList from "@app/components/VirtualList.svelte";
  import CreateIssueModal from "@app/modals/CreateIssue.svelte";

  import Layout from "./Layout.svelte";

  interface Props {
    repo: RepoInfo;
    issues: PaginatedQuery<Issue[]>;
    status: IssueStatus;
    sidebarData: SidebarData;
  }

  const { repo: loadedRepo, issues, status, sidebarData }: Props = $props();

  // Its counts change with every issue, so it follows the cache.
  const repoQuery = createQuery(queryClient, () => repoInfo(loadedRepo.rid));
  const repo = $derived(repoQuery.current.data ?? loadedRepo);

  let cacheState: CacheEvent | undefined = $state();
  const listHealth = createListHealth(
    () => loadedRepo.rid,
    "issue",
    () => cacheState,
    () => {
      void list.revalidate();
      resetIssueCounts();
    },
  );
  const health = $derived(listHealth.health);
  const shownCacheState = $derived(listHealth.cacheState);

  function listKey(filter: IssueStatus): string {
    return `repo.issues:${repo.rid}:${filter}`;
  }

  let loading = $state(false);
  let searchInput = $state("");
  const debouncedSearch = debounced(() => searchInput, 150);
  let showSearch = $state(false);

  const project = $derived(repo.payloads["xyz.radicle.project"]!);

  const list = createPaginatedList<Issue>({
    key: () => listKey(status),
    page: () => issues,
    fetchPage: (skip, take) =>
      invoke<PaginatedQuery<Issue[]>>("list_issues", {
        rid: repo.rid,
        status,
        skip,
        take,
      }),
    pageSize: DEFAULT_TAKE,
    id: issue => issue.id,
    skipPersist: () => searchInput !== "",
  });

  $effect(() => {
    // Only record counts from settled, fresh data: while a history-restore
    // revalidation is in flight (loadingMore), the snapshot's length/more are
    // stale and would flag a cache mismatch that isn't there. An update
    // refreshes the list and the repo's counts separately, so one of them
    // can briefly be ahead of the other.
    if (
      list.more === false &&
      !list.loadingMore &&
      !list.refreshing &&
      !repoQuery.current.isFetching
    ) {
      updateIssueCounts(
        list.items.length,
        {
          ...project.meta.issues,
          all: project.meta.issues.open + project.meta.issues.closed,
        },
        status,
      );
    }
  });

  $effect(() => {
    // eslint-disable-next-line @typescript-eslint/no-unused-expressions
    status;

    searchInput = "";
    showSearch = false;
  });

  async function rebuildIssueCache() {
    try {
      await invoke("rebuild_issue_cache", {
        rid: repo.rid,
        onEvent: channel<CacheEvent>(message => {
          cacheState = message;
        }),
      });
    } catch (error) {
      console.error(error);
    } finally {
      await list.revalidate();
      resetIssueCounts();
      void queryClient.invalidateQueries({
        queryKey: cobHealth(repo.rid, "issue").queryKey,
      });

      delay(() => {
        cacheState = undefined;
      }, 1500);
    }
  }

  const contextMenu = createListContextMenu(() => list.items);

  async function refresh() {
    await list.refresh();
  }

  // The paginated list keeps its own pages, so the cache only tells
  // it when to refresh.
  onInvalidate(queryClient, () => keys.issueList(repo.rid, status), refresh);

  const searchResults = $derived(
    searchCobs(debouncedSearch.current, list.items),
  );
</script>

<style>
  .page {
    display: flex;
    flex-direction: column;
    height: 100%;
  }
  .topbar-title {
    font: var(--txt-body-m-semibold);
    color: var(--color-text-secondary);
    padding-right: 0.25rem;
  }
  .filters {
    display: flex;
    align-items: center;
    gap: 0.25rem;
    min-width: 0;
    overflow-x: auto;
    scrollbar-width: none;
  }
  .filter {
    display: flex;
    align-items: center;
    gap: 0.25rem;
    font: var(--txt-body-m-regular);
    color: var(--color-text-secondary);
    padding: 0.25rem 0.5rem;
    border-radius: var(--border-radius-sm);
    text-decoration: none;
    cursor: pointer;
    white-space: nowrap;
  }
  .filter:hover {
    background-color: var(--color-surface-subtle);
    color: var(--color-text-primary);
  }
  .filter.active {
    background-color: var(--color-surface-subtle);
  }
  .filter .global-counter-badge {
    margin-left: 0.25rem;
  }
  .filters.compact .filter:not(.active) .filter-label {
    display: none;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    margin-left: auto;
    flex-shrink: 0;
  }
  .search {
    display: flex;
  }
  .search.expanded {
    width: 16rem;
  }
  @container (max-width: 40rem) {
    .search.expanded {
      width: 10rem;
    }
  }
  .row {
    border-bottom: 1px solid var(--color-border-subtle);
  }
</style>

<Layout selfScroll>
  <div class="page">
    <Topbar>
      <span class="topbar-title">Issues</span>
      <div class="filters" class:compact={showSearch} use:overflowFade>
        <a
          class="filter"
          class:active={status === "all"}
          href={router.routeToPath({
            resource: "repo.issues",
            rid: repo.rid,
            status: "all",
          })}>
          <Icon name="issue" />
          <span class="filter-label">All</span>
          <span class="global-counter-badge">
            {project.meta.issues.open + project.meta.issues.closed}
          </span>
        </a>
        <a
          class="filter"
          class:active={status === "open"}
          href={router.routeToPath({
            resource: "repo.issues",
            rid: repo.rid,
            status: "open",
          })}>
          <Icon name="issue" />
          <span class="filter-label">Open</span>
          <span class="global-counter-badge">{project.meta.issues.open}</span>
        </a>
        <a
          class="filter"
          class:active={status === "closed"}
          href={router.routeToPath({
            resource: "repo.issues",
            rid: repo.rid,
            status: "closed",
          })}>
          <Icon name="issue-closed" />
          <span class="filter-label">Closed</span>
          <span class="global-counter-badge">{project.meta.issues.closed}</span>
        </a>
      </div>
      <div class="actions">
        {#if health}
          <HiddenCobsNotice rid={repo.rid} kind="issue" {health} />
        {/if}
        {#if issueCountMismatch(status) || shownCacheState}
          <CobCacheWarning
            noun="issues"
            cacheState={shownCacheState}
            onRebuild={rebuildIssueCache} />
        {/if}
        <div class="search" class:expanded={showSearch}>
          <FuzzySearch
            hasItems={list.items.length > 0}
            placeholder={`Search issues ${modifierKey()} + f`}
            icon={loading ? "clock" : "search"}
            onFocus={async () => {
              try {
                loading = true;
                await list.loadMore(true);
              } catch (e) {
                console.error("Loading all issues failed: ", e);
              } finally {
                loading = false;
              }
            }}
            onSubmit={async () => {
              if (searchResults.length === 1) {
                await router.push({
                  resource: "repo.issue",
                  rid: repo.rid,
                  issue: searchResults[0].id,
                  status,
                });
              }
            }}
            bind:show={showSearch}
            bind:value={searchInput} />
        </div>
        <Button
          styleHeight="2rem"
          variant="secondary"
          onclick={() =>
            show({
              component: CreateIssueModal,
              props: { repo },
            })}>
          <Icon name="plus" />
          <span class="global-hide-on-small-desktop-down">New issue</span>
        </Button>
      </div>
    </Topbar>

    {#if searchResults.length === 0}
      <div
        class="global-flex"
        style:flex="1"
        style:justify-content="center"
        style:align-items="center">
        <div
          class="txt-missing txt-body-m-regular global-flex"
          style:gap="0.25rem">
          {#if list.items.length > 0}
            No matching issues
          {:else}
            No {status === "all" ? "" : status} issues
          {/if}
        </div>
      </div>
    {:else}
      <ScrollArea style="height: 100%; min-width: 0;">
        <VirtualList
          items={searchResults}
          keepRowsOnPrepend={!debouncedSearch.current}
          hasMore={list.more}
          loadingMore={list.loadingMore}
          onLoadMore={() => list.loadMore()}
          estimatedItemSize={80}
          getKey={issue => issue.id}
          initialCache={list.initialCache}
          initialScrollOffset={list.initialScrollOffset}
          onRestored={list.consumeRestoredScroll}
          onState={list.persistScroll}>
          {#snippet row(issue)}
            <div class="row">
              <IssueTeaser
                contextActive={contextMenu.isActive(issue.id)}
                oncontextmenu={event => contextMenu.open(event, issue.id)}
                focussed={searchResults.length === 1 && searchInput !== ""}
                {issue}
                rid={repo.rid}
                {status}
                unverified={listHealth.isPartial(issue.id)} />
            </div>
          {/snippet}
        </VirtualList>
      </ScrollArea>
    {/if}
  </div>

  {#if contextMenu.current}
    {@const { x, y, target, item } = contextMenu.current}
    <IssueContextMenu
      {x}
      {y}
      {target}
      issue={item}
      {repo}
      config={sidebarData.config}
      labelSuggestions={contextMenu.labelSuggestions}
      onclose={contextMenu.close} />
  {/if}
</Layout>
