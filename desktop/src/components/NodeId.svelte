<script lang="ts">
  import type { Author } from "@bindings/cob/Author";
  import type { Config } from "@bindings/config/Config";
  import type { Placement } from "@floating-ui/dom";
  import type { ComponentProps } from "svelte";

  import UserAvatar from "@radicle-gui/ui/components/UserAvatar.svelte";

  import { cachedAlias, cachedConfig, writeToClipboard } from "@app/lib/invoke";
  import { keysOf, profileOf } from "@app/lib/keyProfiles.svelte";
  import { entityUrl } from "@app/lib/mentions";
  import { getPatchActivitySource } from "@app/lib/patchActivityContext";
  import {
    pictureFile,
    useSharedRepoImage,
  } from "@app/lib/useSharedRepoImage.svelte";
  import {
    didFromPublicKey,
    pluralize,
    publicKeyFromDid,
    truncateId,
  } from "@app/lib/utils";

  import DelegateBadge from "@app/components/DelegateBadge.svelte";
  import Icon from "@app/components/Icon.svelte";
  import KeyAvatar from "@app/components/KeyAvatar.svelte";
  import Popover from "@app/components/Popover.svelte";
  import ProfileCard from "@app/components/ProfileCard.svelte";

  type IconName = ComponentProps<typeof Icon>["name"];

  interface Props {
    publicKey: string;
    alias?: string;
    inline?: boolean;
    styleFont?: string;
    // Hides the name; the card still shows it.
    avatarOnly?: boolean;
    avatarSize?: string;
    cardPlacement?: Placement;
    cardOffset?: number;
    oncardtoggle?: (expanded: boolean) => void;
    // The person's other keys this row stands for too. The card lists every
    // key of the person, and these right after the row's own. Only a key
    // that shows as a profile has any.
    otherKeys?: Author[];
    // Shows the key's alias after the profile's name, for a row whose subject
    // is the key itself and not the person.
    perKey?: boolean;
  }

  const {
    publicKey,
    alias,
    inline = false,
    styleFont = undefined,
    avatarOnly = false,
    avatarSize = "1rem",
    cardPlacement = "bottom-start",
    cardOffset = undefined,
    oncardtoggle,
    otherKeys = [],
    perKey = false,
  }: Props = $props();

  let cardExpanded = $state(false);

  $effect(() => {
    oncardtoggle?.(cardExpanded);
  });

  let openTimer: ReturnType<typeof setTimeout> | undefined;
  let closeTimer: ReturnType<typeof setTimeout> | undefined;
  // The ID last copied from the card, while its row shows the checkmark.
  let copied: string | undefined = $state(undefined);
  let fetchedAlias: string | undefined = $state(undefined);
  let fetchedConfig: Config | undefined = $state(undefined);
  const did = $derived(didFromPublicKey(publicKey));
  const effectiveAlias = $derived(alias ?? fetchedAlias);

  // Every key of the person, for the card: its figures count them all.
  // The row's own key comes first, then the others the row stands for, then
  // the rest. Read only while the card is open.
  const personKeys: Author[] = $derived.by(() => {
    const row = [{ did, alias: effectiveAlias }, ...otherKeys];
    const rest = keysOf(publicKey).filter(
      key => !row.some(personKey => personKey.did === key),
    );

    return [...row, ...rest.map(key => ({ did: key }))];
  });
  // The aliases of the keys that came without one, by DID.
  const lookedUp: Record<string, string> = $state({});

  $effect(() => {
    if (!cardExpanded) return;

    for (const personKey of personKeys) {
      if (personKey.alias || personKey.did === did) continue;

      void cachedAlias(publicKeyFromDid(personKey.did))
        .then(result => {
          if (result) lookedUp[personKey.did] = result;
        })
        // eslint-disable-next-line @typescript-eslint/no-empty-function
        .catch(() => {});
    }
  });

  // The profile the key shows as. A person's keys then look alike, and
  // the card tells which one this is.
  const profile = $derived(profileOf(publicKey));

  const avatarFile = $derived(pictureFile(profile, "avatar"));
  const bannerFile = $derived(pictureFile(profile, "banner"));

  // The trigger shows the avatar already, so the card shares that read and
  // opens with it. The banner is read only while the card is open.
  const cardAvatar = useSharedRepoImage(() => avatarFile);
  const cardBanner = useSharedRepoImage(() =>
    cardExpanded ? bannerFile : undefined,
  );

  const activitySource = getPatchActivitySource();
  // Only while the card is open. The figures are card-only, and resolving them
  // eagerly would have every `NodeId` on the page — of which there are many —
  // ask for repo-wide patch and issue lists it never renders.
  const activity = $derived(
    cardExpanded ? activitySource?.resolve(publicKey) : undefined,
  );

  $effect(() => {
    if (cardExpanded) activitySource?.prefetch();
  });

  $effect(() => {
    if (alias) return;
    let cancelled = false;
    void cachedAlias(publicKey)
      .then(result => {
        if (cancelled) return;
        if (result) fetchedAlias = result;
      })
      // eslint-disable-next-line @typescript-eslint/no-empty-function
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  });

  // Fetch the node config lazily when the card opens; it drives the explorer
  // profile link, which needs the configured `publicExplorer`.
  $effect(() => {
    if (!cardExpanded || fetchedConfig) return;
    let cancelled = false;
    void cachedConfig()
      .then(result => {
        if (!cancelled) fetchedConfig = result;
      })
      // eslint-disable-next-line @typescript-eslint/no-empty-function
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  });

  function openCard() {
    if (closeTimer) clearTimeout(closeTimer);
    if (cardExpanded) return;
    if (openTimer) clearTimeout(openTimer);
    openTimer = setTimeout(() => {
      cardExpanded = true;
    }, 200);
  }
  function scheduleClose() {
    if (openTimer) clearTimeout(openTimer);
    if (closeTimer) clearTimeout(closeTimer);
    closeTimer = setTimeout(() => {
      cardExpanded = false;
    }, 150);
  }
  function cancelClose() {
    if (closeTimer) clearTimeout(closeTimer);
  }
  async function copy(id: string) {
    await writeToClipboard(id);
    copied = id;
    setTimeout(() => {
      if (copied === id) copied = undefined;
    }, 1000);
  }
</script>

<style>
  .avatar-alias {
    display: flex;
    align-items: center;
    gap: 0.375rem;
    font: var(--txt-body-m-regular);
  }
  .node-id-trigger {
    border-radius: var(--border-radius-sm);
  }
  .avatar-container {
    overflow: hidden;
    flex-shrink: 0;
  }
  .avatar-container :global(img) {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .no-alias {
    color: var(--color-text-secondary);
  }
  .inline {
    display: inline-flex;
    align-items: center;
    gap: 0.375rem;
  }
  .inline .alias {
    align-self: baseline;
  }
  .node-id-card {
    display: flex;
    flex-direction: column;
    gap: 0.875rem;
    padding: 0.875rem;
    min-width: 16rem;
    border: 1px solid var(--color-border-subtle);
    border-radius: var(--border-radius-sm);
    background-color: var(--color-surface-canvas);
    box-shadow: var(--elevation-low);
  }
  .profile-card {
    width: 18rem;
  }
  .profile-id {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    color: var(--color-text-tertiary);
  }
  .profile-id .node-id-card-did-row {
    margin-left: 0;
  }
  /* A key of the person that this row does not stand for. */
  .person-key.other {
    color: var(--color-text-tertiary);
  }
  .person-key.other :global(svg),
  .person-key.other :global(img) {
    opacity: 0.5;
  }
  .person-key {
    display: flex;
    align-items: center;
    gap: 0.375rem;
    min-width: 0;
    color: var(--color-text-secondary);
  }
  .per-key {
    color: var(--color-text-tertiary);
  }
  .person-key .node-id-card-did-row {
    margin-left: auto;
    flex-shrink: 0;
  }
  .node-id-card-header {
    display: flex;
    align-items: center;
    gap: 0.625rem;
  }
  .node-id-card-avatar {
    width: 4rem;
    height: 4rem;
    overflow: hidden;
    flex-shrink: 0;
  }
  .node-id-card-avatar :global(img) {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .node-id-card-text {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    min-width: 0;
  }
  .node-id-card-activity-divider {
    height: 1px;
    background-color: var(--color-border-subtle);
    margin: 0.125rem 0;
  }
  .node-id-card-alias {
    color: var(--color-text-primary);
  }
  .node-id-card-did-row {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    padding: 0.125rem 0.25rem;
    margin-left: -0.25rem;
    border: 0;
    border-radius: var(--border-radius-sm);
    background: none;
    cursor: pointer;
    width: fit-content;
  }
  .node-id-card-did-row:hover,
  .node-id-card-did-row:focus-visible {
    background-color: var(--color-surface-subtle);
  }
  .node-id-card-did-row:hover .node-id-card-did,
  .node-id-card-did-row:focus-visible .node-id-card-did,
  .node-id-card-did-row:hover .node-id-card-copy,
  .node-id-card-did-row:focus-visible .node-id-card-copy {
    color: var(--color-text-primary);
  }
  .node-id-card-did {
    color: var(--color-text-tertiary);
    font-family:
      ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, "Courier New",
      monospace;
  }
  .node-id-card-copy {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    color: var(--color-text-tertiary);
  }
  .node-id-card-activity {
    display: flex;
    flex-direction: column;
    gap: 1rem;
    padding-top: 0.875rem;
    border-top: 1px solid var(--color-border-subtle);
  }
  .node-id-card-activity-group {
    display: flex;
    flex-direction: column;
    gap: 0.625rem;
  }
  .node-id-card-activity-heading {
    color: var(--color-text-tertiary);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .node-id-card-activity-row {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    color: var(--color-text-secondary);
  }
  .node-id-card-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 0.375rem;
  }
  .node-id-card-author-chip {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: 0.375rem;
    padding: 0.125rem 0.375rem 0.125rem 0.125rem;
    border-radius: var(--border-radius-sm);
    background-color: var(--color-surface-brand-subtle);
    color: var(--color-text-brand);
  }
  .node-id-card-actions {
    display: flex;
    flex-direction: column;
    gap: 0.375rem;
  }
  .node-id-card-action {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 0.375rem;
    padding: 0.375rem 0.5rem;
    border: 1px solid var(--color-border-subtle);
    border-radius: var(--border-radius-sm);
    background-color: var(--color-surface-canvas);
    color: var(--color-text-secondary);
    cursor: pointer;
    text-decoration: none;
  }
  .node-id-card-action:hover,
  .node-id-card-action:focus-visible {
    background-color: var(--color-surface-subtle);
    color: var(--color-text-primary);
  }
</style>

{#snippet roles()}
  <!-- Being a delegate is a key's, so a card of several keys marks each
       key's row in place of one chip. -->
  {@const delegate = activity?.isDelegate && personKeys.length === 1}
  {#if activity?.isAuthor || delegate}
    <div class="node-id-card-chips">
      {#if activity?.isAuthor}
        <div class="node-id-card-author-chip txt-body-s-medium">
          <Icon name="patch" />
          <span>Patch author</span>
        </div>
      {/if}
      {#if delegate}
        <div class="node-id-card-author-chip txt-body-s-medium">
          <Icon name="badge" />
          <span>Delegate</span>
        </div>
      {/if}
    </div>
  {/if}
{/snippet}

{#snippet idRow(id: string, shown: string, title: string)}
  <button
    type="button"
    class="node-id-card-did-row"
    {title}
    onclick={event => {
      event.stopPropagation();
      void copy(id);
    }}>
    <span class="node-id-card-did txt-body-s-regular">
      {shown}
    </span>
    <span class="node-id-card-copy">
      <Icon name={copied === id ? "checkmark" : "copy"} />
    </span>
  </button>
{/snippet}

{#snippet keyRow()}
  {@render idRow(did, truncateId(publicKey), "Copy DID")}
{/snippet}

{#snippet personKeyRow(key: string, name: string | undefined, other: boolean)}
  <div class="person-key txt-body-m-regular" class:other>
    <UserAvatar nodeId={key} styleWidth="1rem" />
    {#if name}
      <span class="txt-overflow">{name}</span>
    {/if}
    {#if personKeys.length > 1 && activitySource?.isDelegate(key)}
      <DelegateBadge />
    {/if}
    {@render idRow(didFromPublicKey(key), truncateId(key), "Copy DID")}
  </div>
{/snippet}

{#snippet figures()}
  {#if activity}
    {@const patchFacts = (
      [
        activity.revisionCount > 0
          ? {
              icon: "revision" as IconName,
              label: `${activity.revisionCount} ${pluralize("revision", activity.revisionCount)}`,
            }
          : undefined,
        activity.reviewCount > 0
          ? {
              icon: "comment-checkmark" as IconName,
              label: `${activity.reviewCount} ${pluralize("review", activity.reviewCount)}`,
            }
          : undefined,
        activity.commentCount > 0
          ? {
              icon: "comment" as IconName,
              label: `${activity.commentCount} ${pluralize("comment", activity.commentCount)}`,
            }
          : undefined,
      ] as ({ icon: IconName; label: string } | undefined)[]
    ).filter((x): x is { icon: IconName; label: string } => x !== undefined)}
    {@const repoFacts = (
      [
        activity.patchesAuthored > 0
          ? {
              icon: "patch" as IconName,
              label: `${activity.patchesAuthored} ${pluralize("patch", activity.patchesAuthored)}`,
            }
          : undefined,
        activity.issuesAuthored > 0
          ? {
              icon: "issue" as IconName,
              label: `${activity.issuesAuthored} ${pluralize("issue", activity.issuesAuthored)}`,
            }
          : undefined,
      ] as ({ icon: IconName; label: string } | undefined)[]
    ).filter((x): x is { icon: IconName; label: string } => x !== undefined)}
    {#if patchFacts.length > 0 || repoFacts.length > 0}
      <div class="node-id-card-activity">
        {#if patchFacts.length > 0}
          <div class="node-id-card-activity-group">
            <div class="node-id-card-activity-heading txt-body-s-medium">
              On this patch
            </div>
            {#each patchFacts as item (item.label)}
              <div class="node-id-card-activity-row txt-body-m-regular">
                <Icon name={item.icon} />
                <span>{item.label}</span>
              </div>
            {/each}
          </div>
        {/if}
        {#if patchFacts.length > 0 && repoFacts.length > 0}
          <div class="node-id-card-activity-divider"></div>
        {/if}
        {#if repoFacts.length > 0}
          <div class="node-id-card-activity-group">
            <div class="node-id-card-activity-heading txt-body-s-medium">
              In this repo
            </div>
            {#each repoFacts as item (item.label)}
              <div class="node-id-card-activity-row txt-body-m-regular">
                <Icon name={item.icon} />
                <span>{item.label}</span>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    {/if}
  {/if}
{/snippet}

{#snippet actions()}
  <div class="node-id-card-actions">
    <a
      class="node-id-card-action txt-body-s-medium"
      href={fetchedConfig
        ? entityUrl({ type: "node", nid: publicKey }, fetchedConfig)
        : undefined}
      title="View profile on radicle.network"
      target="_blank"
      rel="noreferrer"
      onclick={event => event.stopPropagation()}>
      View profile
      <Icon name="open-external" />
    </a>
  </div>
{/snippet}

<Popover
  popoverPadding="0"
  placement={cardPlacement}
  offset={cardOffset}
  styleDisplay={inline ? "inline-flex" : undefined}
  bind:expanded={cardExpanded}>
  {#snippet toggle(_onclick)}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="avatar-alias node-id-trigger"
      class:inline
      style:font={styleFont}
      onmouseenter={openCard}
      onmouseleave={scheduleClose}
      onfocusin={openCard}
      onfocusout={scheduleClose}>
      <div
        class="avatar-container"
        style:width={avatarSize}
        style:height={avatarSize}>
        <KeyAvatar nodeId={publicKey} styleWidth={avatarSize} />
      </div>
      {#if !avatarOnly}
        {#if profile}
          <span class="txt-overflow alias">
            {profile.profile.displayName}{#if perKey}<span class="per-key">
                {` · ${effectiveAlias ?? truncateId(publicKey)}`}
              </span>{/if}
          </span>
        {:else if effectiveAlias}
          <span class="txt-overflow alias">
            {effectiveAlias}
          </span>
        {:else}
          <span class="no-alias">
            {truncateId(publicKey)}
          </span>
        {/if}
      {/if}
    </div>
  {/snippet}
  {#snippet popover()}
    {#if profile}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="profile-card"
        onmouseenter={cancelClose}
        onmouseleave={scheduleClose}>
        <ProfileCard
          displayName={profile.profile.displayName}
          fullName={profile.profile.fullName}
          bio={profile.profile.bio}
          avatar={cardAvatar.url}
          banner={cardBanner.url}
          bannerExpected={bannerFile !== undefined}
          avatarId={profile.rid}>
          {#snippet details()}
            <!-- The one thing of a profile that cannot be imitated. -->
            <div class="profile-id txt-body-s-regular">
              <span>Profile ID</span>
              {@render idRow(
                profile.rid,
                truncateId(profile.rid),
                "Copy Profile ID",
              )}
            </div>
            {#each personKeys as personKey, index (personKey.did)}
              {@render personKeyRow(
                publicKeyFromDid(personKey.did),
                personKey.alias ?? lookedUp[personKey.did],
                index > otherKeys.length,
              )}
            {/each}
            {@render roles()}
            {@render figures()}
            {@render actions()}
          {/snippet}
        </ProfileCard>
      </div>
    {:else}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="node-id-card"
        onmouseenter={cancelClose}
        onmouseleave={scheduleClose}>
        <div class="node-id-card-header">
          <div class="node-id-card-avatar">
            <UserAvatar nodeId={publicKey} styleWidth="4rem" />
          </div>
          <div class="node-id-card-text">
            {#if effectiveAlias}
              <div class="node-id-card-alias txt-body-m-medium">
                {effectiveAlias}
              </div>
            {:else}
              <div class="node-id-card-alias txt-body-m-medium">
                {truncateId(publicKey)}
              </div>
            {/if}
            {@render roles()}
            {@render keyRow()}
          </div>
        </div>
        {@render figures()}
        {@render actions()}
      </div>
    {/if}
  {/snippet}
</Popover>
