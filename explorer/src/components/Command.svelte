<script lang="ts">
  import Clipboard from "@app/components/Clipboard.svelte";

  export let command: string;
  export let fullWidth: boolean = false;
  export let showPrompt: boolean = true;
</script>

<style>
  .wrapper {
    display: flex;
  }
  .cmd {
    height: 2.5rem;
    border-radius: var(--border-radius-sm);
    display: flex;
    align-items: center;
    font: var(--txt-code-regular);
    padding: 0 2rem 0 0.75rem;
    position: relative;
    border: 1px solid var(--color-border-alpha-subtle);
    color: var(--color-text-secondary);
    background-color: var(--color-surface-alpha-mid);
    overflow: hidden;
  }
  .cmd:hover {
    border: 1px solid var(--color-border-mid);
    color: var(--color-text-primary);
  }
  .text {
    white-space: nowrap;
    overflow-x: auto;
    scrollbar-width: none;
  }
  .prompt {
    margin-right: 1ch;
    user-select: none;
  }
  .clipboard {
    display: flex;
    align-items: center;
    justify-content: center;
    position: absolute;
    right: 0;
    top: 0;
    width: 2rem;
    height: 100%;
  }

  .full-width.wrapper,
  .full-width.cmd {
    width: 100%;
  }
</style>

<div class="wrapper" class:full-width={fullWidth}>
  <div class="cmd" class:full-width={fullWidth}>
    <div class="text">
      {#if showPrompt}<span class="prompt">$</span>{/if}{command}
    </div>
    <div class="clipboard">
      <Clipboard text={command} />
    </div>
  </div>
</div>
