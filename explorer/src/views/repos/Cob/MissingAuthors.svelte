<script lang="ts">
  import type { Author, BaseUrl } from "@http-client";
  import type { CobKind } from "@app/lib/router/definitions";

  import { capList } from "@app/lib/utils";

  import Command from "@app/components/Command.svelte";
  import NodeId from "@app/components/NodeId.svelte";

  export let baseUrl: BaseUrl;
  export let kind: CobKind | "repository";
  export let rid: string;
  export let id: string | undefined = undefined;
  export let authors: Author[];
  export let total: number | undefined = undefined;

  $: ({ shown, more } = capList(authors, 5, total));
  $: show = {
    issue: `rad issue show ${id}`,
    patch: `rad patch show ${id}`,
    release: `rad-artifact show --release ${id}`,
  } satisfies Record<CobKind, string>;
</script>

<style>
  .missing {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    font: var(--txt-body-m-regular);
    text-align: left;
  }
  .people {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem 0.75rem;
  }
  .commands {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  .secondary {
    color: var(--color-text-secondary);
  }
  .steps {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }
  .mobile {
    display: none;
  }
  @media (max-width: 719.98px) {
    .steps {
      display: none;
    }
    .mobile {
      display: inline;
    }
  }
</style>

<div class="missing">
  <div class="people">
    <span class="secondary">
      {#if kind === "repository"}
        This seed doesn't have these people's copy of the repository's identity:
      {:else}
        This seed doesn't have these people's copy of the {kind}:
      {/if}
    </span>
    {#each shown as author (author.id)}
      <NodeId {baseUrl} nodeId={author.id} alias={author.alias} />
    {/each}
    {#if more > 0}
      <span class="secondary">and {more} more</span>
    {/if}
  </div>
  <span class="secondary mobile">
    This page only shows what this seed has. Open it on a computer for the steps
    to see {kind === "repository" ? "the repository" : `the full ${kind}`} with the
    <code>rad</code>
    CLI.
  </span>
  {#if kind === "repository"}
    <div class="steps">
      <span class="secondary">
        This page only shows what this seed has. If their copies are on other
        seeds, you can see the repository on your own device with the
        <code>rad</code>
        CLI:
      </span>
      <span class="secondary">1. Follow these people:</span>
      <div class="commands">
        {#each shown as author (author.id)}
          <Command command="rad follow {author.id}" fullWidth />
        {/each}
      </div>
      <span class="secondary">2. Clone the repository:</span>
      <Command command="rad clone {rid}" fullWidth />
    </div>
  {:else}
    <div class="steps">
      <span class="secondary">
        This page only shows what this seed has. If their copies are on other
        seeds, you can see the full {kind} on your own device with the
        <code>rad</code>
        CLI:
      </span>
      <span class="secondary">
        1. Clone the repository, if you haven't yet:
      </span>
      <Command command="rad clone {rid}" fullWidth />
      <span class="secondary">2. Follow these people:</span>
      <div class="commands">
        {#each shown as author (author.id)}
          <Command command="rad follow {author.id}" fullWidth />
        {/each}
      </div>
      <span class="secondary">3. Fetch their changes:</span>
      <Command command="rad sync --fetch {rid}" fullWidth />
      {#if kind === "release"}
        <span class="secondary">
          4. In the cloned repository, show the release with
          <code>rad-artifact</code>
          :
        </span>
      {:else}
        <span class="secondary">
          4. In the cloned repository, show the {kind}:
        </span>
      {/if}
      <Command command={show[kind]} fullWidth />
    </div>
  {/if}
</div>
