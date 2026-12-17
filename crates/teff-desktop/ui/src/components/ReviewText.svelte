<script lang="ts">
  import { replaceReviewMarkdown } from "../editor/reviewMarkdown";

  interface Props {
    text: string;
    inline?: boolean;
    class?: string;
  }

  let { text, inline = false, class: className = "" }: Props = $props();
  let host = $state<HTMLElement | null>(null);

  const classes = $derived(
    className.length > 0
      ? `teff-review-text ${className}`
      : "teff-review-text",
  );

  $effect(() => {
    if (host === null) return;
    replaceReviewMarkdown(host, text, { inline, breaks: true });
  });
</script>

{#if inline}
  <span bind:this={host} class={classes}></span>
{:else}
  <div bind:this={host} class={classes}></div>
{/if}

<style>
  .teff-review-text {
    overflow-wrap: anywhere;
  }

  .teff-review-text :global(p) {
    margin: 0 0 0.4em;
  }

  .teff-review-text :global(p:last-child) {
    margin-bottom: 0;
  }

  .teff-review-text :global(ul),
  .teff-review-text :global(ol) {
    margin: 0 0 0.4em;
    padding-left: 1.25em;
  }

  .teff-review-text :global(li) {
    margin: 0;
  }

  .teff-review-text :global(pre) {
    margin: 0 0 0.4em;
    padding: 6px 8px;
    overflow-x: auto;
    white-space: pre-wrap;
  }

  .teff-review-text :global(blockquote) {
    margin: 0 0 0.4em;
  }

  .teff-review-text :global(table) {
    border-collapse: collapse;
    margin: 0 0 0.4em;
  }

  .teff-review-text :global(th),
  .teff-review-text :global(td) {
    border: 1px solid var(--border-strong, #c9ced6);
    padding: 2px 6px;
    text-align: left;
  }

  .teff-review-text :global(hr) {
    border: 0;
    border-top: 1px solid var(--border-strong, #c9ced6);
    margin: 0.5em 0;
  }

  .teff-review-text :global(.teff-review-image) {
    color: var(--text-muted, inherit);
    font-style: italic;
  }

  .teff-review-text :global(.teff-review-link-blocked) {
    text-decoration: underline dotted;
  }

  .teff-review-text :global(.teff-review-block) {
    display: inline;
  }
</style>
