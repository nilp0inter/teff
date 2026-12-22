<script lang="ts">
  import { Check } from "@lucide/svelte";
  import type { WorkspaceExportBundle } from "../api/hostedTypes";
  import type { TeffStore } from "../state/appStore.svelte";

  type MenuId = "file" | "edit" | "view" | "insert";
  const MENU_ORDER: MenuId[] = ["file", "edit", "view", "insert"];
  const MENU_LABELS: Record<MenuId, string> = {
    file: "File",
    edit: "Edit",
    view: "View",
    insert: "Insert",
  };

  interface Props {
    store: TeffStore;
  }

  let { store }: Props = $props();
  let openMenu = $state<MenuId | null>(null);
  let barEl = $state<HTMLElement | null>(null);
  let importInput = $state<HTMLInputElement | null>(null);

  const hasDoc = $derived(store.view !== null);
  const canEdit = $derived(
    store.view !== null && !store.view.ambiguous && store.interactionMode !== "viewing",
  );
  const canRenderedEdit = $derived(canEdit && store.surfaceMode === "rendered");

  function close(): void {
    openMenu = null;
  }

  function run(action: () => unknown): void {
    close();
    void action();
  }

  function toggleMenu(id: MenuId): void {
    openMenu = openMenu === id ? null : id;
  }

  function handleHover(id: MenuId): void {
    if (openMenu !== null && openMenu !== id) {
      openMenu = id;
    }
  }

  function handleKeydown(event: KeyboardEvent): void {
    if (!openMenu) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close();
      return;
    }
    if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
      event.preventDefault();
      const idx = MENU_ORDER.indexOf(openMenu);
      const delta = event.key === "ArrowRight" ? 1 : -1;
      const next = MENU_ORDER[(idx + delta + MENU_ORDER.length) % MENU_ORDER.length]!;
      openMenu = next;
    }
  }

  function handleWindowPointerDown(event: PointerEvent): void {
    if (!openMenu || !barEl) return;
    if (event.target instanceof Node && !barEl.contains(event.target)) {
      close();
    }
  }

  async function promptNewDocument(): Promise<void> {
    if (!store.workspace) return;
    const raw = window.prompt("New Markdown document path (e.g. notes/draft.md):");
    if (!raw || !raw.trim()) return;
    await store.createNewDocument(raw.trim());
  }

  async function promptRenameDocument(): Promise<void> {
    if (!store.documentPath) return;
    const current = store.currentFileName || store.documentPath;
    const raw = window.prompt("Rename document to:", current);
    if (!raw || !raw.trim()) return;
    await store.renameFile(store.documentPath, raw.trim());
  }

  async function handleImportChange(event: Event): Promise<void> {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    try {
      const parsed = JSON.parse(await file.text()) as WorkspaceExportBundle;
      await store.importHostedWorkspace(parsed);
    } catch (err) {
      store.pushToast(
        "error",
        err instanceof Error ? err.message : "Could not import workspace bundle",
      );
    } finally {
      input.value = "";
    }
  }
</script>

<svelte:window onpointerdown={handleWindowPointerDown} onkeydown={handleKeydown} />

<nav class="menubar" aria-label="Application menu" bind:this={barEl}>
  <input
    bind:this={importInput}
    type="file"
    accept="application/json,.json"
    hidden
    onchange={(e) => void handleImportChange(e)}
  />

  {#each MENU_ORDER as id (id)}
    <div class="menu-wrap">
      <button
        type="button"
        class="menu-trigger"
        class:is-open={openMenu === id}
        aria-haspopup="menu"
        aria-expanded={openMenu === id}
        onclick={() => toggleMenu(id)}
        onmouseenter={() => handleHover(id)}
      >
        {MENU_LABELS[id]}
      </button>

      {#if openMenu === id}
        <div class="menu-panel" role="menu" aria-label={MENU_LABELS[id]}>
          {#if id === "file"}
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              onclick={() =>
                run(() => {
                  if (store.isHosted) store.hostedRepoModalOpen = true;
                  else void store.pickAndOpenWorkspace();
                })}
            >
              <span>{store.isHosted ? "Open repository / drafts..." : "Open folder..."}</span>
            </button>
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              onclick={() => run(() => (store.quickSwitcherOpen = true))}
            >
              <span>Quick switcher...</span>
              <kbd>Ctrl+P</kbd>
            </button>
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              disabled={!store.workspace}
              onclick={() => run(() => promptNewDocument())}
            >
              <span>New document...</span>
            </button>
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              disabled={!hasDoc}
              onclick={() => run(() => promptRenameDocument())}
            >
              <span>Rename...</span>
            </button>
            <div class="menu-sep" role="separator"></div>
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              disabled={!hasDoc}
              onclick={() =>
                run(async () => {
                  if (await store.flushDocument()) {
                    store.pushToast("info", "Document saved", 1800);
                  }
                })}
            >
              <span>Save now</span>
              <kbd>Ctrl+S</kbd>
            </button>
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              disabled={!hasDoc}
              onclick={() => run(() => store.reloadDocument())}
            >
              <span>Reload</span>
            </button>
            {#if store.isHosted}
              <div class="menu-sep" role="separator"></div>
              <button
                type="button"
                class="menu-item"
                role="menuitem"
                onclick={() =>
                  run(() => {
                    importInput?.click();
                  })}
              >
                <span>Import workspace JSON...</span>
              </button>
              <button
                type="button"
                class="menu-item"
                role="menuitem"
                disabled={!store.hostedWorkspace}
                onclick={() => run(() => store.exportHostedWorkspace())}
              >
                <span>Export workspace JSON</span>
              </button>
              <button
                type="button"
                class="menu-item"
                role="menuitem"
                disabled={!hasDoc || !store.hostedWorkspace}
                onclick={() => run(() => store.downloadRawCurrentDocument())}
              >
                <span>Download raw Markdown</span>
              </button>
            {/if}
            <div class="menu-sep" role="separator"></div>
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              onclick={() =>
                run(() => {
                  if (store.isHosted) {
                    if (!store.hostedWorkspace) {
                      store.hostedRepoModalOpen = true;
                      return;
                    }
                    void store.refreshHostedStatus();
                    store.publishModalOpen = true;
                  } else if (store.pendingSemanticConflict !== null) {
                    store.conflictModalOpen = true;
                  } else {
                    store.syncPopoverOpen = true;
                    void store.refreshGitStatus();
                  }
                })}
            >
              <span>{store.isHosted ? "Publish to GitHub..." : "Git sync & snapshots..."}</span>
            </button>
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              disabled={!hasDoc}
              onclick={() => run(() => store.openRecoveryModal())}
            >
              <span>Version history & recovery...</span>
            </button>
            {#if store.isHosted}
              <div class="menu-sep" role="separator"></div>
              <button
                type="button"
                class="menu-item"
                role="menuitem"
                onclick={() => run(() => (store.hostedAccountModalOpen = true))}
              >
                <span>Account & browser data...</span>
              </button>
              {#if store.hostedUser}
                <button
                  type="button"
                  class="menu-item"
                  role="menuitem"
                  onclick={() => run(() => store.logoutHosted())}
                >
                  <span>Sign out (this browser)</span>
                </button>
              {/if}
            {/if}
          {:else if id === "edit"}
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              disabled={!canEdit}
              onclick={() => run(() => store.getEditor()?.undo())}
            >
              <span>Undo</span>
              <kbd>Ctrl+Z</kbd>
            </button>
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              disabled={!canEdit}
              onclick={() => run(() => store.getEditor()?.redo())}
            >
              <span>Redo</span>
              <kbd>Ctrl+Shift+Z</kbd>
            </button>
            <div class="menu-sep" role="separator"></div>
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              disabled={!hasDoc}
              onclick={() => run(() => (store.findBarOpen = true))}
            >
              <span>Find & replace</span>
              <kbd>Ctrl+F</kbd>
            </button>
          {:else if id === "view"}
            <button
              type="button"
              class="menu-item"
              role="menuitemradio"
              aria-checked={store.interactionMode === "editing"}
              disabled={!hasDoc || store.view?.ambiguous}
              onclick={() => run(() => store.setInteractionMode("editing"))}
            >
              <span class="item-check">
                {#if store.interactionMode === "editing"}<Check size={13} />{/if}
                Editing
              </span>
            </button>
            <button
              type="button"
              class="menu-item"
              role="menuitemradio"
              aria-checked={store.interactionMode === "suggesting"}
              disabled={!hasDoc || store.view?.ambiguous}
              onclick={() => run(() => store.setInteractionMode("suggesting"))}
            >
              <span class="item-check">
                {#if store.interactionMode === "suggesting"}<Check size={13} />{/if}
                Suggesting
              </span>
            </button>
            <button
              type="button"
              class="menu-item"
              role="menuitemradio"
              aria-checked={store.interactionMode === "viewing"}
              disabled={!hasDoc}
              onclick={() => run(() => store.setInteractionMode("viewing"))}
            >
              <span class="item-check">
                {#if store.interactionMode === "viewing"}<Check size={13} />{/if}
                Viewing
              </span>
            </button>
            <div class="menu-sep" role="separator"></div>
            <button
              type="button"
              class="menu-item"
              role="menuitemradio"
              aria-checked={store.surfaceMode === "rendered"}
              disabled={!hasDoc}
              onclick={() => run(() => store.setSurfaceMode("rendered"))}
            >
              <span class="item-check">
                {#if store.surfaceMode === "rendered"}<Check size={13} />{/if}
                Rendered view
              </span>
            </button>
            <button
              type="button"
              class="menu-item"
              role="menuitemradio"
              aria-checked={store.surfaceMode === "source"}
              disabled={!hasDoc}
              onclick={() => run(() => store.setSurfaceMode("source"))}
            >
              <span class="item-check">
                {#if store.surfaceMode === "source"}<Check size={13} />{/if}
                Source view
              </span>
            </button>
            <div class="menu-sep" role="separator"></div>
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              onclick={() => run(() => (store.sidebarOpen = !store.sidebarOpen))}
            >
              <span>{store.sidebarOpen ? "Hide sidebar" : "Show sidebar"}</span>
              <kbd>Ctrl+\\</kbd>
            </button>
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              disabled={!hasDoc}
              onclick={() => run(() => store.showHistory())}
            >
              <span>Comment history</span>
            </button>
            <div class="menu-sep" role="separator"></div>
            <button
              type="button"
              class="menu-item"
              role="menuitemradio"
              aria-checked={store.commentDisplay === "expanded"}
              disabled={!hasDoc}
              onclick={() => run(() => store.displayComments("expanded"))}
            >
              <span class="item-check">
                {#if store.commentDisplay === "expanded"}<Check size={13} />{/if}
                Comments: Expanded
              </span>
            </button>
            <button
              type="button"
              class="menu-item"
              role="menuitemradio"
              aria-checked={store.commentDisplay === "minimized"}
              disabled={!hasDoc}
              onclick={() => run(() => store.displayComments("minimized"))}
            >
              <span class="item-check">
                {#if store.commentDisplay === "minimized"}<Check size={13} />{/if}
                Comments: Minimized
              </span>
            </button>
            <button
              type="button"
              class="menu-item"
              role="menuitemradio"
              aria-checked={store.commentDisplay === "hidden"}
              disabled={!hasDoc}
              onclick={() => run(() => store.displayComments("hidden"))}
            >
              <span class="item-check">
                {#if store.commentDisplay === "hidden"}<Check size={13} />{/if}
                Comments: Hidden
              </span>
            </button>
          {:else if id === "insert"}
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              disabled={!hasDoc}
              onclick={() => run(() => store.startDraftComment())}
            >
              <span>Comment</span>
              <kbd>Ctrl+Alt+M</kbd>
            </button>
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              disabled={!canRenderedEdit}
              onclick={() =>
                run(() => {
                  store.getEditor()?.commitInlineSuggestDraft();
                  store.linkPopoverOpen = true;
                })}
            >
              <span>Link</span>
              <kbd>Ctrl+K</kbd>
            </button>
            <div class="menu-sep" role="separator"></div>
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              disabled={!canRenderedEdit}
              onclick={() => run(() => store.getEditor()?.insertTable(3, 3))}
            >
              <span>Table (3×3)</span>
            </button>
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              disabled={!canRenderedEdit}
              onclick={() => run(() => store.getEditor()?.setBlock("code_block"))}
            >
              <span>Code block</span>
            </button>
            <button
              type="button"
              class="menu-item"
              role="menuitem"
              disabled={!canRenderedEdit}
              onclick={() => run(() => store.getEditor()?.insertHorizontalRule())}
            >
              <span>Horizontal rule</span>
            </button>
          {/if}
        </div>
      {/if}
    </div>
  {/each}
</nav>

<style>
  .menubar {
    display: flex;
    align-items: center;
    gap: 1px;
    margin-left: -4px;
  }

  .menu-wrap {
    position: relative;
  }

  .menu-trigger {
    border: none;
    background: transparent;
    color: var(--text-secondary);
    font-size: 12.5px;
    font-weight: 500;
    padding: 2px 7px;
    border-radius: 4px;
    cursor: pointer;
    line-height: 1.3;
  }

  .menu-trigger:hover,
  .menu-trigger.is-open {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .menu-panel {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    min-width: 228px;
    padding: 5px;
    border-radius: var(--radius-md);
    border: 1px solid var(--border-default);
    background: var(--bg-elevated);
    box-shadow: var(--shadow-lg);
    display: flex;
    flex-direction: column;
    gap: 1px;
    z-index: 80;
  }

  .menu-item {
    width: 100%;
    border: none;
    background: transparent;
    color: var(--text-primary);
    font-size: 12.5px;
    padding: 6px 10px;
    border-radius: var(--radius-sm);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    text-align: left;
    cursor: pointer;
    white-space: nowrap;
  }

  .menu-item:hover:not(:disabled) {
    background: var(--bg-hover);
  }

  .menu-item:disabled {
    opacity: 0.42;
    cursor: default;
  }

  .item-check {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .menu-item kbd {
    font-family: inherit;
    font-size: 11px;
    color: var(--text-muted);
  }

  .menu-sep {
    height: 1px;
    background: var(--border-subtle);
    margin: 4px 6px;
  }
</style>
