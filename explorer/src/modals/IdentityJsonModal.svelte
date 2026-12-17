<script lang="ts">
  import debounce from "lodash/debounce";

  import * as modal from "@app/lib/modal";
  import { toClipboard } from "@app/lib/utils";

  import Button from "@app/components/Button.svelte";
  import Icon from "@app/components/Icon.svelte";
  import IconButton from "@app/components/IconButton.svelte";

  export let json: string;

  let copyIcon: "copy" | "checkmark" = "copy";
  const restoreIcon = debounce(() => (copyIcon = "copy"), 1000);

  async function copy() {
    await toClipboard(json);
    copyIcon = "checkmark";
    restoreIcon();
  }
</script>

<style>
  .modal {
    width: min(46rem, 92vw);
    max-height: min(38rem, 85vh);
    display: flex;
    flex-direction: column;
    border: 1px solid var(--color-border-subtle);
    border-radius: var(--border-radius-md);
    background-color: var(--color-surface-subtle);
    box-shadow: var(--elevation-low);
    overflow: hidden;
  }
  .header {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    padding: 0 0.75rem 0 1.25rem;
    height: 3.25rem;
    flex-shrink: 0;
    border-bottom: 1px solid var(--color-border-subtle);
  }
  .title {
    font: var(--txt-heading-s);
    color: var(--color-text-primary);
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 0.25rem;
    margin-left: auto;
  }
  .code {
    flex: 1;
    min-height: 0;
    margin: 0;
    padding: 1rem 1.25rem;
    overflow: auto;
    font: var(--txt-code-regular);
    color: var(--color-text-primary);
    white-space: pre;
  }
</style>

<div class="modal">
  <div class="header">
    <span class="title">Identity document</span>
    <div class="actions">
      <Button variant="outline" on:click={copy}>
        <Icon name={copyIcon} />
        Copy JSON
      </Button>
      <IconButton ariaLabel="Close" on:click={modal.hide}>
        <Icon name="close" />
      </IconButton>
    </div>
  </div>
  <pre class="code">{json}</pre>
</div>
