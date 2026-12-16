<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import {
    AlertTriangle,
    Bold,
    ChevronDown,
    ChevronUp,
    FilePlus,
    FolderOpen,
    Italic,
    Link2,
    MessageSquarePlus,
    RefreshCw,
    ShieldAlert,
    ShieldCheck,
    Sparkles,
    X,
  } from "@lucide/svelte";
  import {
    TeffEditor,
    type SearchMatch,
    type SelectionScreenRect,
  } from "../editor/editor";
  import type { ByteRange } from "../editor/offsets";
  import type { TeffStore } from "../state/appStore.svelte";
  import { focusOnMount } from "../ui/actions";
  import FormatToolbar from "./FormatToolbar.svelte";

  interface Props {
    store: TeffStore;
    onAnchorPositions?: (tops: Record<string, number>) => void;
    onScrollContainerReady?: (el: HTMLElement | null) => void;
  }

  let { store, onAnchorPositions, onScrollContainerReady }: Props = $props();

  let editorHost = $state<HTMLDivElement | null>(null);
  let scrollEl = $state<HTMLDivElement | null>(null);
  let editor: TeffEditor | null = null;
  let selectionRect = $state<SelectionScreenRect | null>(null);
  let reattachReason = $state("");

  // Find & Replace state
  let searchQuery = $state("");
  let replaceQuery = $state("");
  let matches = $state<SearchMatch[]>([]);
  let activeMatchIdx = $state(0);

  const wordStats = $derived.by(() => {
    const body = store.view?.body ?? "";
    const trimmed = body.trim();
    const words = trimmed.length === 0 ? 0 : trimmed.split(/\s+/).length;
    const mins = Math.max(1, Math.round(words / 220));
    return { words, chars: body.length, mins };
  });

  const showFloatingBar = $derived(
    store.view !== null &&
      !store.view.ambiguous &&
      store.interactionMode !== "viewing" &&
      selectionRect !== null &&
      store.selection !== null &&
      store.selection.end > store.selection.start &&
      store.reattachingDiscussionId === null,
  );

  function reportAnchors(): void {
    if (editor !== null && scrollEl !== null && onAnchorPositions) {
      onAnchorPositions(editor.getDiscussionAnchorTops(scrollEl));
    }
  }

  onMount(() => {
    if (editorHost === null) return;
    editor = new TeffEditor({
      container: editorHost,
      initialBody: store.view?.body ?? "",
      initialMode: store.surfaceMode,
      initialInteractionMode: store.interactionMode,
      onChange: () => {
        store.handleEditorBodyChanged();
        requestAnimationFrame(reportAnchors);
      },
      onSelectionChange: (range: ByteRange | null, rect: SelectionScreenRect | null) => {
        store.selection = range;
        selectionRect = rect;
      },
      onFormatStateChange: (state) => {
        store.formatState = state;
      },
      onOutlineChange: (headings) => {
        store.outline = headings;
      },
      onSuggestEdit: (capture) => {
        store.startDraftSuggestion(capture, "inline");
        requestAnimationFrame(reportAnchors);
      },
      onSuggestCommit: (capture) => {
        void store.commitInlineSuggestion(capture).then(() => {
          requestAnimationFrame(reportAnchors);
        });
      },
      onSuggestCancel: () => {
        store.cancelDraftSuggestion();
      },
      onDiscussionClick: (discussionId) => {
        store.selectDiscussion(discussionId, false);
      },
      onMappingError: (message) => {
        store.pushToast("warn", message, 5000);
      },
    });
    store.attachEditor(editor);
    onScrollContainerReady?.(scrollEl);
    requestAnimationFrame(reportAnchors);
  });

  onDestroy(() => {
    store.attachEditor(null);
    editor?.destroy();
    editor = null;
  });

  $effect(() => {
    // Recompute anchor positions whenever the document view or selection changes.
    void store.view;
    void store.selectedDiscussionId;
    void store.surfaceMode;
    requestAnimationFrame(reportAnchors);
  });

  function closeFind(): void {
    store.findBarOpen = false;
    store.getEditor()?.focus();
  }

  function runSearch(): void {
    if (editor === null || searchQuery.trim().length === 0) {
      matches = [];
      activeMatchIdx = 0;
      return;
    }
    matches = editor.findMatches(searchQuery);
    activeMatchIdx = 0;
    if (matches.length > 0) {
      editor.selectSearchMatch(matches[0]!);
    }
  }

  function stepMatch(delta: number): void {
    if (editor === null || matches.length === 0) return;
    activeMatchIdx = (activeMatchIdx + delta + matches.length) % matches.length;
    editor.selectSearchMatch(matches[activeMatchIdx]!);
  }

  function replaceCurrent(): void {
    if (editor === null || matches.length === 0) return;
    const match = matches[activeMatchIdx];
    if (!match) return;
    editor.replaceSearchMatch(match, replaceQuery);
    runSearch();
  }

  async function confirmReattach(): Promise<void> {
    if (
      store.reattachingDiscussionId === null ||
      store.selection === null ||
      store.selection.end <= store.selection.start
    ) {
      store.pushToast("info", "Highlight the new target text in the document first.");
      return;
    }
    const ok = await store.reattachDiscussion(
      store.reattachingDiscussionId,
      store.selection,
      reattachReason || "Reattached target after edit",
    );
    if (ok) {
      reattachReason = "";
    }
  }
</script>

<section class="canvas-column">
  {#if store.view !== null}
    <FormatToolbar {store} />
  {/if}

  {#if store.view !== null && store.needsRecovery}
    <div class="alert-banner banner-danger" role="alert">
      <div class="banner-text">
        <ShieldAlert size={16} />
        <span>
          <strong>Integrity issue detected.</strong>
          {store.view.ambiguous
            ? "Ambiguous Teff boundaries make this document read-only until recovered."
            : "Quarantined metadata blocks committing until explicit recovery."}
        </span>
      </div>
      <button
        type="button"
        class="btn btn-danger btn-sm"
        onclick={() => void store.openRecoveryModal()}
      >
        Recover document
      </button>
    </div>
  {/if}

  {#if store.externalChangeDetected}
    <div class="alert-banner banner-info" role="status">
      <div class="banner-text">
        <RefreshCw size={15} />
        <span>This document changed on disk (external editor or MCP agent).</span>
      </div>
      <div class="banner-actions">
        <button
          type="button"
          class="btn btn-primary btn-sm"
          onclick={() => void store.reloadDocument()}
        >
          Reload from disk
        </button>
        <button
          type="button"
          class="btn btn-ghost btn-sm"
          onclick={() => (store.externalChangeDetected = false)}
        >
          Dismiss
        </button>
      </div>
    </div>
  {/if}

  {#if store.reattachingDiscussionId !== null}
    <div class="alert-banner banner-warn">
      <div class="banner-text">
        <AlertTriangle size={15} />
        <span>
          <strong>Reattach mode:</strong> Highlight the new text in the document, add a brief note, and confirm.
        </span>
      </div>
      <form
        class="reattach-form"
        onsubmit={(event) => {
          event.preventDefault();
          void confirmReattach();
        }}
      >
        <input
          type="text"
          class="input reattach-input"
          placeholder="Reason (e.g. paragraph rewritten)"
          bind:value={reattachReason}
        />
        <button
          type="submit"
          class="btn btn-primary btn-sm"
          disabled={store.selection === null || store.selection.end <= store.selection.start}
        >
          Confirm
        </button>
        <button
          type="button"
          class="btn btn-ghost btn-sm"
          onclick={() => {
            store.reattachingDiscussionId = null;
            reattachReason = "";
          }}
        >
          Cancel
        </button>
      </form>
    </div>
  {/if}

  {#if store.view !== null && store.interactionMode === "suggesting" && !store.needsRecovery}
    <div class="mode-strip">
      <Sparkles size={13} />
      <span>
        Suggesting mode — type or delete directly in the document · click away or press <kbd>Ctrl+Enter</kbd> to save · <kbd>Esc</kbd> to cancel
      </span>
    </div>
  {/if}

  {#if store.findBarOpen && store.view !== null}
    <div class="find-bar" role="search">
      <div class="find-row">
        <input
          type="text"
          class="input find-input"
          use:focusOnMount
          placeholder="Find in document..."
          bind:value={searchQuery}
          oninput={runSearch}
          onkeydown={(event) => {
            if (event.key === "Enter") stepMatch(event.shiftKey ? -1 : 1);
            if (event.key === "Escape") {
              event.preventDefault();
              event.stopPropagation();
              closeFind();
            }
          }}
        />
        <span class="match-count">
          {matches.length === 0 ? "0" : `${activeMatchIdx + 1}/${matches.length}`}
        </span>
        <button
          type="button"
          class="icon-btn"
          title="Previous match"
          onclick={() => stepMatch(-1)}
        >
          <ChevronUp size={14} />
        </button>
        <button
          type="button"
          class="icon-btn"
          title="Next match"
          onclick={() => stepMatch(1)}
        >
          <ChevronDown size={14} />
        </button>
        <button
          type="button"
          class="icon-btn"
          title="Close find bar"
          onclick={closeFind}
        >
          <X size={14} />
        </button>
      </div>
      {#if store.interactionMode === "editing"}
        <div class="find-row">
          <input
            type="text"
            class="input find-input"
            placeholder="Replace with..."
            bind:value={replaceQuery}
            onkeydown={(event) => {
              if (event.key === "Enter") replaceCurrent();
              if (event.key === "Escape") {
                event.preventDefault();
                event.stopPropagation();
                closeFind();
              }
            }}
          />
          <button
            type="button"
            class="btn btn-sm"
            disabled={matches.length === 0}
            onclick={replaceCurrent}
          >
            Replace
          </button>
        </div>
      {/if}
    </div>
  {/if}

  <div
    class="canvas-scroll"
    bind:this={scrollEl}
    onscroll={() => {
      if (selectionRect !== null) {
        const next = editor?.getSelectionRect() ?? null;
        selectionRect =
          next !== null && next.bottom > 54 && next.top < window.innerHeight
            ? next
            : null;
      }
    }}
  >
    {#if store.view === null}
      <div class="welcome-shell">
        <div class="welcome-card">
          <div class="welcome-badge">Teff</div>
          <h1>Local-first collaborative Markdown</h1>
          <p>
            Write, comment, suggest edits, and sync signed Git snapshots without
            leaving plain Markdown.
          </p>
          <div class="welcome-actions">
            <button
              type="button"
              class="btn btn-primary"
              onclick={() => void store.pickAndOpenWorkspace()}
            >
              <FolderOpen size={15} />
              <span>Open Project Folder</span>
            </button>
            <button
              type="button"
              class="btn"
              onclick={() => void store.pickAndOpenDocument()}
            >
              <FilePlus size={15} />
              <span>Open Markdown File</span>
            </button>
          </div>
          <p class="welcome-hint">
            Or press <kbd>Ctrl+P</kbd> to jump to any file, or open Settings to enter a path directly.
          </p>
        </div>
      </div>
    {/if}

    <div class="paper-stage" class:is-hidden={store.view === null}>
      <article class="paper-sheet" class:is-source={store.surfaceMode === "source"}>
        <div class="editor-mount" bind:this={editorHost}></div>

        {#if store.view !== null}
          <footer class="paper-footer">
            <span class="stats">
              {wordStats.words} words · {wordStats.mins} min read
            </span>

            <button
              type="button"
              class="integrity-chip"
              class:is-warn={store.view.has_stale && store.view.valid}
              class:is-bad={!store.view.valid}
              onclick={() => {
                store.inspectorTab = "integrity";
                store.inspectorDrawerOpen = true;
              }}
            >
              {#if !store.view.valid}
                <ShieldAlert size={13} />
                <span>Integrity issue</span>
              {:else if store.view.has_stale}
                <AlertTriangle size={13} />
                <span>Desynced target</span>
              {:else}
                <ShieldCheck size={13} />
                <span>Verified</span>
              {/if}
            </button>
          </footer>
        {/if}
      </article>
    </div>
  </div>

  {#if showFloatingBar && selectionRect !== null}
    <div
      class="floating-bar"
      style:top={`${Math.max(58, selectionRect.top - 48)}px`}
      style:left={`${Math.max(120, Math.min(window.innerWidth - 280, selectionRect.left + selectionRect.width / 2))}px`}
      role="toolbar"
      aria-label="Selection actions"
    >
      <button
        type="button"
        class="float-action float-primary"
        onmousedown={(event) => event.preventDefault()}
        onclick={() => {
          store.startDraftComment(store.selection);
          selectionRect = null;
        }}
      >
        <MessageSquarePlus size={14} />
        <span>Comment</span>
      </button>
      <button
        type="button"
        class="float-action"
        onmousedown={(event) => event.preventDefault()}
        onclick={() => {
          store.startDraftSuggestion(null);
          selectionRect = null;
        }}
      >
        <Sparkles size={14} />
        <span>Suggest</span>
      </button>
      {#if store.surfaceMode === "rendered" && store.interactionMode === "editing"}
        <span class="float-sep"></span>
        <button
          type="button"
          class="float-icon"
          title="Bold"
          onmousedown={(event) => event.preventDefault()}
          onclick={() => store.getEditor()?.toggleMark("strong")}
        >
          <Bold size={14} />
        </button>
        <button
          type="button"
          class="float-icon"
          title="Italic"
          onmousedown={(event) => event.preventDefault()}
          onclick={() => store.getEditor()?.toggleMark("em")}
        >
          <Italic size={14} />
        </button>
        <button
          type="button"
          class="float-icon"
          title="Link"
          onmousedown={(event) => event.preventDefault()}
          onclick={() => {
            store.linkPopoverOpen = true;
            selectionRect = null;
          }}
        >
          <Link2 size={14} />
        </button>
      {/if}
    </div>
  {/if}
</section>

<style>
  .canvas-column {
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    position: relative;
    background: var(--bg-canvas);
  }

  .alert-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
    padding: 8px 16px;
    font-size: 13px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .banner-danger {
    background: var(--danger-soft);
    color: var(--danger);
    border-bottom-color: var(--danger-border);
  }

  .banner-warn {
    background: var(--warn-soft);
    color: var(--warn);
    border-bottom-color: var(--warn-border);
  }

  .banner-info {
    background: var(--accent-soft);
    color: var(--accent);
    border-bottom-color: var(--accent-border);
  }

  .banner-text {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .banner-actions,
  .reattach-form {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .reattach-input {
    width: 240px;
    padding: 4px 8px;
    font-size: 12px;
  }

  .mode-strip {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 4px 12px;
    font-size: 12px;
    font-weight: 500;
    background: var(--ok-soft);
    color: var(--ok);
    border-bottom: 1px solid var(--ok-border);
  }

  .find-bar {
    position: absolute;
    top: 48px;
    right: 22px;
    z-index: 35;
    width: 340px;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-md);
  }

  .find-row {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .find-input {
    flex: 1 1 auto;
    padding: 5px 8px;
    font-size: 12.5px;
  }

  .match-count {
    font-size: 11.5px;
    color: var(--text-muted);
    min-width: 34px;
    text-align: center;
  }

  .canvas-scroll {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    padding: clamp(12px, 2vw, 28px) clamp(12px, 2.2vw, 28px) 64px;
  }

  .paper-stage {
    max-width: 800px;
    margin: 0 auto;
  }

  .paper-stage.is-hidden {
    display: none;
  }

  .paper-sheet {
    background: var(--bg-paper);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-paper);
    padding: clamp(24px, 3.2vw, 48px) clamp(20px, 4.2vw, 56px) 28px;
    min-height: calc(100vh - 170px);
    display: flex;
    flex-direction: column;
  }

  .paper-sheet.is-source {
    padding: 28px 34px 20px;
  }

  .editor-mount {
    flex: 1 1 auto;
  }

  .paper-footer {
    margin-top: 36px;
    padding-top: 14px;
    border-top: 1px solid var(--border-subtle);
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12px;
    color: var(--text-muted);
  }

  .integrity-chip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border: none;
    background: transparent;
    padding: 3px 8px;
    border-radius: var(--radius-pill);
    font-size: 12px;
    color: var(--ok);
    transition: background 0.12s ease;
  }

  .integrity-chip:hover {
    background: var(--bg-hover);
  }

  .integrity-chip.is-warn {
    color: var(--warn);
  }

  .integrity-chip.is-bad {
    color: var(--danger);
  }

  /* Floating Google Docs / Notion selection popover */
  .floating-bar {
    position: fixed;
    transform: translateX(-50%);
    z-index: 60;
    display: inline-flex;
    align-items: center;
    gap: 2px;
    padding: 4px;
    border-radius: var(--radius-md);
    background: var(--bg-elevated);
    border: 1px solid var(--border-default);
    box-shadow: var(--shadow-md);
    animation: popIn 0.1s ease-out;
  }

  @keyframes popIn {
    from {
      opacity: 0;
      transform: translateX(-50%) translateY(4px) scale(0.97);
    }
    to {
      opacity: 1;
      transform: translateX(-50%) translateY(0) scale(1);
    }
  }

  .float-action {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 5px 10px;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-primary);
    font-size: 12.5px;
    font-weight: 500;
  }

  .float-action:hover {
    background: var(--bg-hover);
  }

  .float-action.float-primary {
    color: var(--accent);
  }

  .float-sep {
    width: 1px;
    height: 16px;
    background: var(--border-subtle);
    margin: 0 3px;
  }

  .float-icon {
    width: 28px;
    height: 28px;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-secondary);
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }

  .float-icon:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  /* Empty Welcome Screen */
  .welcome-shell {
    min-height: calc(100vh - 150px);
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .welcome-card {
    max-width: 460px;
    text-align: center;
    background: var(--bg-paper);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-lg);
    padding: 40px 36px;
    box-shadow: var(--shadow-paper);
  }

  .welcome-badge {
    display: inline-block;
    padding: 4px 12px;
    border-radius: var(--radius-pill);
    background: var(--accent-soft);
    color: var(--accent);
    font-size: 12px;
    font-weight: 700;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    margin-bottom: 12px;
  }

  .welcome-card h1 {
    margin: 0 0 10px;
    font-size: 22px;
    letter-spacing: -0.02em;
  }

  .welcome-card p {
    margin: 0 0 22px;
    color: var(--text-secondary);
    font-size: 14px;
    line-height: 1.55;
  }

  .welcome-actions {
    display: flex;
    justify-content: center;
    gap: 10px;
    flex-wrap: wrap;
    margin-bottom: 18px;
  }

  .welcome-hint {
    font-size: 12px !important;
    color: var(--text-muted) !important;
    margin-bottom: 0 !important;
  }

  kbd {
    padding: 1px 5px;
    border-radius: 4px;
    border: 1px solid var(--border-default);
    background: var(--bg-subtle);
    font-family: var(--font-mono);
    font-size: 11px;
  }

  @media (max-width: 980px) {
    .paper-sheet {
      padding: 28px 24px 20px;
    }
  }
</style>
