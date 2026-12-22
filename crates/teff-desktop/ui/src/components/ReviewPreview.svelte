<script lang="ts">
  import { EditorState } from "prosemirror-state";
  import { EditorView } from "prosemirror-view";
  import { applyHostedPresentationToElement } from "../editor/hostedPresentation";
  import { parseRenderedMarkdown } from "../editor/rendered";
  import type { TeffStore } from "../state/appStore.svelte";
  import { focusDialog } from "../ui/actions";

  let { store }: { store: TeffStore } = $props();
  let host = $state<HTMLElement | null>(null);
  const preview = $derived(store.bulkReview);

  $effect(() => {
    if (host === null || !preview) return;
    const view = new EditorView(host, {
      state: EditorState.create({ doc: parseRenderedMarkdown(preview.body) }),
      editable: () => false,
      attributes: { class: "teff-editor teff-editor-rendered", "aria-label": "Document preview" },
    });
    const policy = store.createPresentationPolicy?.() ?? null;
    const cleanup = policy ? applyHostedPresentationToElement(view.dom, policy) : null;
    return () => {
      cleanup?.();
      policy?.dispose();
      view.destroy();
    };
  });
</script>

{#if preview}
  {@const accept = preview.choice === "accept"}
  <div class="review-backdrop">
    <div class="review-dialog" role="dialog" aria-modal="true" aria-label="Preview suggestions" use:focusDialog>
      <header>
        <strong>{accept ? "With suggested changes" : "Without suggested changes"}</strong>
        <button type="button" class="btn" onclick={() => (store.bulkReview = null)}>Back</button>
      </header>
      <article bind:this={host}></article>
      <footer>
        <span>Preview only. The file has not changed.</span>
        <button type="button" class="btn btn-primary" disabled={store.busy}
          onclick={() => void store.confirmReview()}>
          {accept ? "Accept all" : "Reject all"} ({preview.steps.length})
        </button>
      </footer>
    </div>
  </div>
{/if}

<style>
  .review-backdrop {
    position: fixed;
    inset: 0;
    display: grid;
    place-items: center;
    background: rgb(0 0 0 / 28%);
    z-index: 90;
  }
  .review-dialog {
    width: min(840px, 95vw);
    max-height: 90vh;
    display: flex;
    flex-direction: column;
    background: var(--bg-paper);
    border-radius: var(--radius-md);
  }
  header, footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 14px 20px;
  }
  article {
    border-block: 1px solid var(--border-subtle);
    overflow: auto;
    padding: 22px 40px;
    min-height: 100px;
  }
</style>
