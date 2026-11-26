<script lang="ts">
  import type { Author } from "@bindings/cob/Author";

  import { peopleOf } from "@app/lib/keyProfiles.svelte";
  import { authorForNodeId } from "@app/lib/utils";

  import NodeId from "@app/components/NodeId.svelte";

  interface Props {
    people: Author[];
    avatarSize?: string;
  }

  const { people, avatarSize = undefined }: Props = $props();

  // One avatar for each person: the keys of one person share a face, and
  // its card lists them.
  const shown = $derived(peopleOf(people));

  // The cards are portaled out of the stack, so moving onto one ends the
  // stack's hover. Keep it fanned out while any card is still open. Only the
  // avatars shown count: one that regrouping took away never reports its
  // card closed.
  let hovered = $state(false);
  const cardsOpen: Record<string, boolean> = $state({});
  const fanned = $derived(
    hovered || shown.some(([person]) => cardsOpen[person.did]),
  );
</script>

<style>
  .avatars {
    display: flex;
    align-items: center;
  }
  /* Positioned so each avatar paints together with its ring; otherwise every
     ring is painted before any image and the one below covers it. */
  .avatar {
    position: relative;
    display: flex;
    border-radius: 2px;
    box-shadow: 0 0 0 2px var(--color-surface-canvas);
    transition: margin-left 150ms ease;
  }
  .avatar + .avatar {
    margin-left: -0.625rem;
  }
  .avatars.fanned .avatar + .avatar {
    margin-left: 0.25rem;
  }
</style>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="avatars"
  class:fanned
  onmouseenter={() => (hovered = true)}
  onmouseleave={() => (hovered = false)}>
  {#each shown as [person, ...otherKeys], index (person.did)}
    <div class="avatar" style:z-index={shown.length - index}>
      <NodeId
        {...authorForNodeId(person)}
        {otherKeys}
        avatarOnly
        {avatarSize}
        oncardtoggle={expanded => (cardsOpen[person.did] = expanded)} />
    </div>
  {/each}
</div>
