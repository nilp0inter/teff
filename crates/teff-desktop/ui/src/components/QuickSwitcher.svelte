<script lang="ts">
  import { onMount } from "svelte";
  import {
    Edit3,
    FileCode2,
    FileText,
    FolderOpen,
    GitBranch,
    Search,
    Settings,
    Sparkles,
  } from "@lucide/svelte";
  import type { TeffStore } from "../state/appStore.svelte";
  import { focusDialog } from "../ui/actions";

  interface Props {
    store: TeffStore;
  }

  let { store }: Props = $props();

  let query = $state("");
  let selectedIdx = $state(0);
  let previousFocus: HTMLElement | null = null;

  onMount(() => {
    const active = document.activeElement;
    previousFocus =
      active instanceof HTMLElement && active !== document.body
        ? active
        : null;
  });

  function restorePreviousFocus(): void {
    const target =
      previousFocus !== null && previousFocus.isConnected
        ? previousFocus
        : store.getEditor()?.view.dom ?? null;
    target?.focus({ preventScroll: true });
  }

  function closePalette(refocus = true): void {
    store.quickSwitcherOpen = false;
    if (refocus) restorePreviousFocus();
  }

  interface PaletteItem {
    id: string;
    kind: "file" | "command";
    label: string;
    detail: string;
    run: () => void;
  }

  const allItems = $derived.by<PaletteItem[]>(() => {
    const files: PaletteItem[] = (store.workspace?.entries ?? [])
      .filter((entry) => !entry.is_dir)
      .map((entry) => ({
        id: `file:${entry.path}`,
        kind: "file",
        label: entry.name,
        detail: entry.relative_path,
        run: () => {
          closePalette(false);
          void store.openDocument(entry.path, true).then((ok) => {
            if (ok) store.getEditor()?.focus();
          });
        },
      }));

    const commands: PaletteItem[] = [
      {
        id: "cmd:open-folder",
        kind: "command",
        label: "Open project folder...",
        detail: "Switch workspace directory",
        run: () => {
          closePalette(true);
          void store.pickAndOpenWorkspace();
        },
      },
      {
        id: "cmd:suggesting",
        kind: "command",
        label: "Switch to Suggesting mode",
        detail: "Edits become proposed changes",
        run: () => {
          closePalette(true);
          store.setInteractionMode("suggesting");
        },
      },
      {
        id: "cmd:editing",
        kind: "command",
        label: "Switch to Editing mode",
        detail: "Direct Markdown editing",
        run: () => {
          closePalette(true);
          store.setInteractionMode("editing");
        },
      },
      {
        id: "cmd:source",
        kind: "command",
        label:
          store.surfaceMode === "rendered"
            ? "Switch to Markdown Source view"
            : "Switch to Visual Editor view",
        detail: "Toggle rendered / source surface",
        run: () => {
          closePalette(true);
          store.setSurfaceMode(
            store.surfaceMode === "rendered" ? "source" : "rendered",
          );
        },
      },
      {
        id: "cmd:sync",
        kind: "command",
        label: "Open Git Sync & Snapshots",
        detail: "Commit, pull & merge, or push",
        run: () => {
          closePalette(true);
          store.syncPopoverOpen = true;
          void store.refreshGitStatus();
        },
      },
      {
        id: "cmd:settings",
        kind: "command",
        label: "Open Settings & Identity",
        detail: "Actor name, theme, open path",
        run: () => {
          closePalette(true);
          store.settingsModalOpen = true;
        },
      },
    ];

    const q = query.trim().toLowerCase();
    const combined = [...files, ...commands];
    if (q.length === 0) return combined.slice(0, 14);
    return combined
      .filter(
        (item) =>
          item.label.toLowerCase().includes(q) ||
          item.detail.toLowerCase().includes(q),
      )
      .slice(0, 14);
  });

  $effect(() => {
    void query;
    selectedIdx = 0;
  });

  function onKeydown(event: KeyboardEvent): void {
    if (event.key === "Escape") {
      event.preventDefault();
      closePalette(true);
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      if (allItems.length > 0) {
        selectedIdx = (selectedIdx + 1) % allItems.length;
      }
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      if (allItems.length > 0) {
        selectedIdx = (selectedIdx - 1 + allItems.length) % allItems.length;
      }
    } else if (event.key === "Enter") {
      event.preventDefault();
      allItems[selectedIdx]?.run();
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="palette-backdrop"
  onclick={() => closePalette(true)}
>
  <div
    class="palette"
    role="dialog"
    aria-modal="true"
    aria-label="Quick switcher"
    tabindex="-1"
    use:focusDialog={{ focus: ".palette-input", restore: false }}
    onclick={(event) => event.stopPropagation()}
  >
    <div class="search-row">
      <Search size={16} class="search-icon" />
      <input
        type="text"
        class="palette-input"
        placeholder="Jump to document or run a command..."
        bind:value={query}
        onkeydown={onKeydown}
      />
    </div>

    <div class="results-list">
      {#if allItems.length === 0}
        <div class="empty-results">No matching documents or commands.</div>
      {:else}
        {#each allItems as item, idx (item.id)}
          <button
            type="button"
            class="result-row"
            class:is-active={idx === selectedIdx}
            onmouseenter={() => (selectedIdx = idx)}
            onclick={() => item.run()}
          >
            <span class="result-icon">
              {#if item.kind === "file"}
                <FileText size={15} />
              {:else if item.id === "cmd:open-folder"}
                <FolderOpen size={15} />
              {:else if item.id === "cmd:suggesting"}
                <Sparkles size={15} />
              {:else if item.id === "cmd:editing"}
                <Edit3 size={15} />
              {:else if item.id === "cmd:source"}
                <FileCode2 size={15} />
              {:else if item.id === "cmd:sync"}
                <GitBranch size={15} />
              {:else}
                <Settings size={15} />
              {/if}
            </span>
            <span class="result-label">{item.label}</span>
            <span class="result-detail">{item.detail}</span>
          </button>
        {/each}
      {/if}
    </div>
  </div>
</div>

<style>
  .palette-backdrop {
    position: fixed;
    inset: 0;
    z-index: 95;
    background: var(--bg-backdrop);
    backdrop-filter: blur(3px);
    display: flex;
    align-items: flex-start;
    justify-content: center;
    padding-top: 12vh;
  }

  .palette {
    width: min(560px, 92vw);
    background: var(--bg-elevated);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-lg);
    overflow: hidden;
  }

  .search-row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 16px;
    border-bottom: 1px solid var(--border-subtle);
  }

  :global(.search-icon) {
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .palette-input {
    flex: 1 1 auto;
    border: none;
    background: transparent;
    font-size: 14.5px;
    color: var(--text-primary);
  }

  .palette-input:focus {
    outline: none;
  }

  .results-list {
    max-height: 360px;
    overflow-y: auto;
    padding: 6px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .result-row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 10px;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-primary);
    text-align: left;
    font-size: 13px;
  }

  .result-row.is-active {
    background: var(--accent-soft);
    color: var(--accent);
  }

  .result-icon {
    color: var(--text-muted);
    display: inline-flex;
  }

  .result-row.is-active .result-icon {
    color: var(--accent);
  }

  .result-label {
    font-weight: 500;
    flex-shrink: 0;
  }

  .result-detail {
    margin-left: auto;
    font-size: 11.5px;
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .empty-results {
    padding: 20px;
    text-align: center;
    color: var(--text-muted);
    font-size: 13px;
  }
</style>
