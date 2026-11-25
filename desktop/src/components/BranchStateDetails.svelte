<script lang="ts">
  import type { SourceBaseRoute } from "@app/views/repo/router";
  import type { Author } from "@bindings/cob/Author";
  import type { BranchState } from "@bindings/repo/BranchState";

  import { keyLabel } from "@app/lib/keyProfiles.svelte";
  import * as router from "@app/lib/router";
  import { formatOid, pluralize, publicKeyFromDid } from "@app/lib/utils";

  import BranchAdopt from "@app/components/BranchAdopt.svelte";
  import KeyAvatar from "@app/components/KeyAvatar.svelte";

  interface Props {
    baseRoute: SourceBaseRoute;
    rid: string;
    // A branch name without `refs/heads/`.
    branch: string;
    state: BranchState;
    // Closes the popover the details are shown in.
    close: () => void;
  }

  const { baseRoute, rid, branch, state, close }: Props = $props();

  const agreement = $derived(state.agreement);

  function routeTo(author: Author) {
    return {
      ...baseRoute,
      peer: publicKeyFromDid(author.did),
      revision: branch,
    };
  }

  // HoverPopover stops clicks from reaching the document, where the router
  // follows links, so the browser would load the page from scratch instead.
  function navigate(event: MouseEvent, author: Author) {
    event.preventDefault();
    void router.push(routeTo(author));
  }

  function name(author: Author): string {
    return keyLabel(
      author.did,
      author.alias ?? formatOid(publicKeyFromDid(author.did)),
    );
  }

  function names(authors: Author[]): string {
    return authors.map(name).join(", ");
  }

  // The side the canonical branch moved to before the others diverged, if
  // any: the node keeps the canonical value when the delegates diverge.
  const canonicalSide = $derived(
    agreement.status === "forked"
      ? agreement.sides.find(side => side.tip === state.canonical)
      : undefined,
  );
  const otherSides = $derived(
    agreement.status === "forked"
      ? agreement.sides.filter(side => side !== canonicalSide)
      : [],
  );

  // Graphs are drawn in px of a 16px rem: each row is 2rem high, a row's dot
  // sits in its lane, and its text starts right after that dot.
  const ROW = 32;
  const LANE = 14;
  const X0 = 8;
  const GAP = 14;
  // How far a row reaches into the popover's padding on each side, so that
  // its hover background sits as far from the left and right edges as the
  // first row's does from the top.
  const INSET = "0.375rem";

  type Dot = "side" | "base" | "stray" | "none";
  interface Graph {
    dots: { x: number; y: number; dot: Dot }[];
    edges: string[];
    width: number;
    height: number;
  }

  function laneX(lane: number): number {
    return X0 + lane * LANE;
  }

  function rowY(row: number): number {
    return row * ROW + ROW / 2;
  }

  // The left padding of a row whose dot is in `lane`.
  function indent(lane: number): string {
    return `calc(${(laneX(lane) + GAP) / 16}rem + ${INSET})`;
  }

  function graph(lanes: { lane: number; dot: Dot }[], edges: string[]): Graph {
    return {
      dots: lanes.map(({ lane, dot }, row) => ({
        x: laneX(lane),
        y: rowY(row),
        dot,
      })),
      edges,
      width: laneX(Math.max(0, ...lanes.map(l => l.lane))) + X0,
      height: lanes.length * ROW,
    };
  }

  // One lane per side. Every side runs down its lane and bends into the
  // first lane above the base, so the bends stay left of each row's text.
  const forkGraph = $derived.by(() => {
    if (agreement.status !== "forked") {
      return undefined;
    }
    const n = agreement.sides.length;
    if (!agreement.base) {
      return graph(
        [
          ...agreement.sides.map(() => ({ lane: 0, dot: "side" as const })),
          { lane: 0, dot: "none" as const },
        ],
        [],
      );
    }
    const join = n * ROW;
    const edges = agreement.sides.map((_, i) => {
      const x = laneX(i);
      return i === 0
        ? `M ${x} ${rowY(0)} V ${rowY(n)}`
        : `M ${x} ${rowY(i)} V ${join - 12} C ${x} ${join} ${X0} ${join - 6} ${X0} ${join + 4}`;
    });
    return graph(
      [
        ...agreement.sides.map((_, i) => ({ lane: i, dot: "side" as const })),
        { lane: 0, dot: "base" as const },
      ],
      edges,
    );
  });

  // Delegates ahead of the quorum lie on one line above it.
  const pendingGraph = $derived.by(() => {
    if (agreement.status !== "pending") {
      return undefined;
    }
    const rows = [
      ...agreement.ahead.map(() => ({ lane: 0, dot: "side" as const })),
      ...(agreement.quorum ? [{ lane: 0, dot: "base" as const }] : []),
    ];
    const edges =
      rows.length > 1 ? [`M ${X0} ${rowY(0)} V ${rowY(rows.length - 1)}`] : [];
    return graph(rows, edges);
  });

  const strayGraph = $derived(
    graph(
      state.strayed.map(() => ({ lane: 0, dot: "stray" as const })),
      [],
    ),
  );
</script>

<style>
  .details {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    width: 26rem;
    font: var(--txt-body-m-regular);
    color: var(--color-text-secondary);
  }
  .graph {
    position: relative;
    display: flex;
    flex-direction: column;
  }
  /* A row is 2rem high around a 1.25rem line of text, so the first one would
     add 0.375rem to the popover's top padding. */
  .graph:first-child {
    margin-top: -0.375rem;
  }
  .lanes {
    position: absolute;
    top: 0;
    left: 0;
    pointer-events: none;
  }
  .edge {
    fill: none;
    stroke: var(--color-border-mid);
    stroke-width: 1;
  }
  .dot-side {
    fill: var(--color-feedback-warning-border);
  }
  .dot-base {
    fill: var(--color-surface-subtle);
    stroke: var(--color-border-mid);
    stroke-width: 1;
  }
  .dot-stray {
    fill: var(--color-surface-subtle);
    stroke: var(--color-feedback-warning-border);
    stroke-width: 1;
  }
  .row {
    display: flex;
    align-items: center;
    height: 2rem;
    margin: 0 -0.375rem;
    padding-right: 0.375rem;
    border-radius: var(--border-radius-sm);
    color: inherit;
    text-decoration: none;
  }
  a.row:hover,
  .row:has(> a.line:hover) {
    background-color: var(--color-surface-mid);
  }
  .row .line {
    flex: 1;
  }
  a.line {
    align-self: stretch;
    color: inherit;
    text-decoration: none;
  }
  .row .line.who-only {
    flex: 0 1 auto;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 0.375rem;
    min-width: 0;
    padding-right: 0.5rem;
  }
  .who {
    display: flex;
    align-items: center;
    gap: 0.375rem;
    color: var(--color-text-primary);
    flex-shrink: 0;
  }
  .count {
    flex-shrink: 0;
  }
  .summary {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
    flex: 1;
  }
  .shown {
    flex-shrink: 0;
    display: inline-flex;
    align-items: center;
    height: 1.25rem;
    padding: 0 0.375rem;
    font: var(--txt-body-s-regular);
    border-radius: var(--border-radius-sm);
    background-color: var(--color-surface-brand-primary);
    color: var(--color-text-on-brand);
  }
  .note {
    font: var(--txt-body-s-regular);
    color: var(--color-text-tertiary);
  }
</style>

{#snippet who(authors: Author[])}
  <span class="who">
    {#each authors as author (author.did)}
      <KeyAvatar nodeId={author.did} styleWidth="1rem" />
    {/each}
    {names(authors)}
  </span>
{/snippet}

{#snippet shown(oid: string | undefined)}
  {#if oid !== undefined && oid === state.canonical}
    <span class="shown" title="The canonical {branch} points here">
      Canonical
    </span>
  {/if}
{/snippet}

{#snippet lanes(g: Graph)}
  <svg
    class="lanes"
    style:width="{g.width / 16}rem"
    style:height="{g.height / 16}rem"
    viewBox="0 0 {g.width} {g.height}"
    aria-hidden="true">
    {#each g.edges as edge, i (i)}
      <path class="edge" d={edge} />
    {/each}
    {#each g.dots as dot, i (i)}
      {#if dot.dot === "side"}
        <circle class="dot-side" cx={dot.x} cy={dot.y} r="5" />
      {:else if dot.dot !== "none"}
        <circle class="dot-{dot.dot}" cx={dot.x} cy={dot.y} r="4" />
      {/if}
    {/each}
  </svg>
{/snippet}

<div class="details">
  {#if agreement.status === "forked" && forkGraph}
    <div class="graph">
      {@render lanes(forkGraph)}
      {#each agreement.sides as side, i (side.tip)}
        <div class="row" style:padding-left={indent(agreement.base ? i : 0)}>
          <a
            class="line"
            href={side.delegates[0]
              ? router.routeToPath(routeTo(side.delegates[0]))
              : undefined}
            onclick={e => side.delegates[0] && navigate(e, side.delegates[0])}
            title="Browse this side">
            {@render who(side.delegates)}
            {#if side.ahead !== undefined}
              <span class="count">
                +{side.ahead}
                {pluralize("commit", side.ahead)}
              </span>
            {/if}
            <span class="txt-id">{formatOid(side.tip)}</span>
            <span class="summary">{side.summary}</span>
            {@render shown(side.tip)}
          </a>
          {#if side.delegates[0]}
            <BranchAdopt
              {rid}
              {branch}
              delegate={side.delegates[0]}
              linkPatch={false}
              {close} />
          {/if}
        </div>
      {/each}
      <div class="row" style:padding-left={indent(0)}>
        <span class="line">
          {#if agreement.base}
            <span class="txt-id">{formatOid(agreement.base)}</span>
            <span class="summary">last commit in common</span>
            {@render shown(agreement.base)}
          {:else}
            <span class="summary">no commit in common</span>
          {/if}
        </span>
      </div>
    </div>
  {:else if agreement.status === "pending" && pendingGraph}
    <div class="graph">
      {@render lanes(pendingGraph)}
      {#each agreement.ahead as ahead (ahead.delegate.did)}
        <div class="row" style:padding-left={indent(0)}>
          <a
            class="line who-only"
            href={router.routeToPath(routeTo(ahead.delegate))}
            onclick={e => navigate(e, ahead.delegate)}
            title="Browse this branch">
            {@render who([ahead.delegate])}
            <span class="count">
              +{ahead.commits}
              {pluralize("commit", ahead.commits)}
            </span>
          </a>
          <BranchAdopt
            {rid}
            {branch}
            delegate={ahead.delegate}
            linkPatch
            {close} />
        </div>
      {/each}
      {#if agreement.quorum}
        <div class="row" style:padding-left={indent(0)}>
          <span class="line">
            <span class="txt-id">{formatOid(agreement.quorum)}</span>
            <span class="summary">
              agreed by {state.threshold}
              {pluralize("delegate", state.threshold)}
            </span>
            {@render shown(agreement.quorum)}
          </span>
        </div>
      {/if}
    </div>
  {/if}
  {#if state.strayed.length > 0}
    <div class="graph">
      {@render lanes(strayGraph)}
      {#each state.strayed as author (author.did)}
        <a
          class="row"
          style:padding-left={indent(0)}
          href={router.routeToPath(routeTo(author))}
          onclick={e => navigate(e, author)}
          title="Browse this branch">
          <span class="line">
            {@render who([author])}
            <span class="summary">diverged</span>
          </span>
        </a>
      {/each}
    </div>
  {/if}
  <div class="note">
    {#if agreement.status === "forked"}
      The delegates disagree on {branch}.
      {#if canonicalSide}
        It moved to {names(canonicalSide.delegates)}'s commit before
        {names(otherSides.flatMap(side => side.delegates))} diverged, and stays there
        until they agree on one history.
      {:else if state.canonical !== undefined && state.canonical === agreement.base}
        It stays at the last commit in common until they agree on one history.
      {:else if state.canonical !== undefined}
        It stays where it is until they agree on one history.
      {:else}
        It has no canonical commit until they agree on one history.
      {/if}
    {:else if agreement.status === "pending"}
      {#if agreement.votesNeeded > 0}
        Newer commits on {branch} need {agreement.votesNeeded} more
        {pluralize("delegate", agreement.votesNeeded)} to become canonical.
      {:else}
        The delegates agree on newer commits than the canonical {branch} on this device
        has.
      {/if}
    {:else if agreement.status === "noQuorum"}
      The state of {branch} is unknown: only {agreement.known} of the
      {state.threshold}
      {pluralize("delegate", state.threshold)} it needs have a branch on this device.
    {/if}
    {#if state.strayed.length > 0}
      The canonical {branch} does not include commits from {names(
        state.strayed,
      )}, whose {pluralize("branch", state.strayed.length)}
      diverged.
    {/if}
    {#if state.unknown.length > 0}
      There is no {branch} on this device from {names(state.unknown)}.
    {/if}
  </div>
</div>
