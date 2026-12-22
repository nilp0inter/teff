<script lang="ts">
  import {
    AlertTriangle,
    ChevronDown,
    ChevronRight,
    ChevronsUpDown,
    FilePlus,
    FileText,
    Folder,
    FolderOpen,
    FolderPlus,
    ListTree,
    Loader2,
    Pencil,
    RefreshCw,
    ShieldAlert,
  } from "@lucide/svelte";
  import type { WorkspaceFileEntry } from "../api/types";
  import type { TeffStore } from "../state/appStore.svelte";
  import { focusOnMount } from "../ui/actions";
  import { normalizePath } from "../ui/format";

  interface Props {
    store: TeffStore;
  }

  let { store }: Props = $props();

  let collapsedDirs = $state<Set<string>>(new Set());
  let creatingKind = $state<"file" | "folder" | null>(null);
  let createName = $state("");
  let renamingPath = $state<string | null>(null);
  let renamingOriginalName = $state("");
  let renameValue = $state("");
  let filterText = $state("");
  let createTrigger = $state<HTMLButtonElement | null>(null);
  let renameTrigger = $state<HTMLButtonElement | null>(null);

  function restoreSidebarFocus(trigger: HTMLElement | null): void {
    requestAnimationFrame(() => {
      if (trigger !== null && trigger.isConnected) {
        trigger.focus({ preventScroll: true });
        return;
      }
      const label =
        trigger?.getAttribute("aria-label") ?? trigger?.getAttribute("title");
      const replacement =
        label !== null && label !== undefined
          ? document.querySelector<HTMLElement>(
              `button[aria-label="${CSS.escape(label)}"]`,
            )
          : null;
      if (replacement !== null) {
        replacement.focus({ preventScroll: true });
      } else {
        store.getEditor()?.focus();
      }
    });
  }

  function cancelCreate(): void {
    const trigger = createTrigger;
    creatingKind = null;
    createName = "";
    createTrigger = null;
    restoreSidebarFocus(trigger);
  }

  function cancelRename(): void {
    const trigger = renameTrigger;
    renamingPath = null;
    renamingOriginalName = "";
    renameTrigger = null;
    restoreSidebarFocus(trigger);
  }

  const dirtySet = $derived(
    new Set(store.gitStatus?.entries.map((entry) => entry.path) ?? []),
  );

  function depthOf(relativePath: string): number {
    return relativePath.split("/").length - 1;
  }

  function isDirCollapsed(relativePath: string): boolean {
    return store.isHosted
      ? !store.isHostedDirExpanded(relativePath)
      : collapsedDirs.has(relativePath);
  }

  function isHiddenByCollapse(entry: WorkspaceFileEntry): boolean {
    const parts = entry.relative_path.split("/");
    let prefix = "";
    for (let index = 0; index < parts.length - 1; index += 1) {
      prefix = prefix.length === 0 ? parts[index]! : `${prefix}/${parts[index]!}`;
      if (isDirCollapsed(prefix)) return true;
    }
    return false;
  }

  const visibleEntries = $derived.by(() => {
    const entries = store.workspace?.entries ?? [];
    const q = filterText.trim().toLowerCase();
    if (q.length > 0) {
      return entries.filter(
        (entry) =>
          !entry.is_dir && entry.relative_path.toLowerCase().includes(q),
      );
    }
    return entries.filter((entry) => !isHiddenByCollapse(entry));
  });

  function toggleDir(relativePath: string): void {
    if (store.isHosted) {
      void store.toggleHostedDir(relativePath);
      return;
    }
    const next = new Set(collapsedDirs);
    if (next.has(relativePath)) next.delete(relativePath);
    else next.add(relativePath);
    collapsedDirs = next;
  }

  async function submitCreate(): Promise<void> {
    const name = createName.trim();
    if (name.length === 0) {
      cancelCreate();
      return;
    }
    const trigger = createTrigger;
    const ok =
      creatingKind === "file"
        ? await store.createNewDocument(name)
        : await store.createNewFolder(name);
    if (ok) {
      creatingKind = null;
      createName = "";
      createTrigger = null;
      restoreSidebarFocus(trigger);
    }
  }

  function beginRename(
    entry: WorkspaceFileEntry,
    trigger: HTMLButtonElement,
  ): void {
    renameTrigger = trigger;
    renamingPath = entry.path;
    renamingOriginalName = entry.name;
    renameValue = entry.name;
  }

  async function submitRename(restoreFocusAfter: boolean): Promise<void> {
    if (renamingPath === null) return;
    const from = renamingPath;
    const original = renamingOriginalName;
    const nextName = renameValue.trim();
    const trigger = renameTrigger;
    renamingPath = null;
    renamingOriginalName = "";
    renameTrigger = null;
    if (nextName.length === 0 || nextName === original) {
      if (restoreFocusAfter) restoreSidebarFocus(trigger);
      return;
    }
    await store.renameFile(from, nextName);
    if (restoreFocusAfter) restoreSidebarFocus(trigger);
  }
</script>

<aside class="sidebar" aria-label="Project explorer and outline">
  <div class="sidebar-tabs" role="tablist">
    <button
      type="button"
      role="tab"
      aria-selected={store.sidebarTab === "files"}
      class="stab"
      class:is-active={store.sidebarTab === "files"}
      onclick={() => (store.sidebarTab = "files")}
    >
      <Folder size={14} />
      <span>Files</span>
    </button>
    <button
      type="button"
      role="tab"
      aria-selected={store.sidebarTab === "outline"}
      class="stab"
      class:is-active={store.sidebarTab === "outline"}
      onclick={() => (store.sidebarTab = "outline")}
    >
      <ListTree size={14} />
      <span>Outline</span>
    </button>
  </div>

  {#if store.sidebarTab === "files"}
    <div class="files-header">
      <button
        type="button"
        class="workspace-title"
        title={store.workspace?.root ?? (store.isHosted ? "Open GitHub repository" : "Open project folder")}
        onclick={() => {
          if (store.isHosted) store.hostedRepoModalOpen = true;
          else void store.pickAndOpenWorkspace();
        }}
      >
        <FolderOpen size={14} />
        <span>{store.workspace?.name ?? (store.isHosted ? "Open repository..." : "Open folder...")}</span>
        <ChevronsUpDown size={12} />
      </button>

      <div class="files-actions">
        <button
          type="button"
          class="icon-btn mini"
          title="New Markdown document"
          aria-label="New document"
          disabled={store.workspace === null}
          onclick={(event) => {
            createTrigger = event.currentTarget;
            creatingKind = "file";
            createName = "";
          }}
        >
          <FilePlus size={14} />
        </button>
        {#if !store.isHosted}
          <button
            type="button"
            class="icon-btn mini"
            title="New folder"
            aria-label="New folder"
            disabled={store.workspace === null}
            onclick={(event) => {
              createTrigger = event.currentTarget;
              creatingKind = "folder";
              createName = "";
            }}
          >
            <FolderPlus size={14} />
          </button>
        {/if}
        <button
          type="button"
          class="icon-btn mini"
          title="Refresh files"
          aria-label="Refresh files"
          disabled={store.workspace === null}
          onclick={() => void store.refreshWorkspace()}
        >
          <RefreshCw size={13} />
        </button>
      </div>
    </div>

    {#if store.workspace !== null}
      <div class="filter-box">
        <input
          type="text"
          class="filter-input"
          placeholder="Filter docs..."
          bind:value={filterText}
        />
      </div>
    {/if}

    {#if creatingKind !== null}
      <form
        class="inline-create"
        onsubmit={(event) => {
          event.preventDefault();
          void submitCreate();
        }}
      >
        <input
          type="text"
          class="input"
          use:focusOnMount
          placeholder={creatingKind === "file"
            ? "docs/new-spec.md"
            : "docs/rfcs"}
          bind:value={createName}
          onkeydown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              event.stopPropagation();
              cancelCreate();
            }
          }}
        />
        <div class="inline-create-actions">
          <button type="submit" class="btn btn-primary btn-sm">Create</button>
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            onclick={cancelCreate}
          >
            Cancel
          </button>
        </div>
      </form>
    {/if}

    <div class="tree-scroll">
      {#if store.workspace === null}
        <div class="empty-rail">
          <p>{store.isHosted
            ? "Open one of your GitHub repositories to edit and review Markdown docs."
            : "Open a project folder to browse and collaborate on Markdown docs."}</p>
          <button
            type="button"
            class="btn btn-primary btn-sm"
            onclick={() => {
              if (store.isHosted) store.hostedRepoModalOpen = true;
              else void store.pickAndOpenWorkspace();
            }}
          >
            {store.isHosted ? "Open Repository" : "Open Folder"}
          </button>
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            onclick={() => (store.settingsModalOpen = true)}
          >
            Enter path manually
          </button>
        </div>
      {:else if store.isHosted && store.hostedTreeLoading && visibleEntries.length === 0}
        <div class="empty-rail" role="status" aria-live="polite">
          <p class="loading-row"><Loader2 size={13} class="spin" /> Fetching repository files...</p>
        </div>
      {:else if visibleEntries.length === 0}
        <div class="empty-rail">
          <p>No Markdown files found.</p>
          <button
            type="button"
            class="btn btn-primary btn-sm"
            onclick={(event) => {
              createTrigger = event.currentTarget;
              creatingKind = "file";
              createName = "README.md";
            }}
          >
            Create first document
          </button>
        </div>
      {:else}
        <ul class="file-tree">
          {#each visibleEntries as entry (entry.path)}
            {@const depth = filterText.trim().length > 0 ? 0 : depthOf(entry.relative_path)}
            {@const active =
              !entry.is_dir &&
              normalizePath(store.documentPath) === normalizePath(entry.path)}
            {@const dirty = dirtySet.has(entry.relative_path)}
            <li>
              {#if renamingPath === entry.path}
                <form
                  class="rename-row"
                  style:padding-left={`${10 + depth * 14}px`}
                  onsubmit={(event) => {
                    event.preventDefault();
                    void submitRename(true);
                  }}
                >
                  <input
                    type="text"
                    class="input rename-input"
                    use:focusOnMount
                    bind:value={renameValue}
                    onblur={() => void submitRename(false)}
                    onkeydown={(event) => {
                      if (event.key === "Escape") {
                        event.preventDefault();
                        event.stopPropagation();
                        cancelRename();
                      }
                    }}
                  />
                </form>
              {:else if entry.is_dir}
                {@const collapsed = isDirCollapsed(entry.relative_path)}
                {@const loadingDir = store.isHosted && store.isHostedDirLoading(entry.relative_path)}
                <button
                  type="button"
                  class="tree-row tree-dir"
                  style:padding-left={`${10 + depth * 14}px`}
                  aria-expanded={!collapsed}
                  aria-busy={loadingDir}
                  onclick={() => toggleDir(entry.relative_path)}
                >
                  {#if loadingDir}
                    <Loader2 size={13} class="spin" />
                    <FolderOpen size={14} class="dir-icon" />
                  {:else if collapsed}
                    <ChevronRight size={13} />
                    <Folder size={14} class="dir-icon" />
                  {:else}
                    <ChevronDown size={13} />
                    <FolderOpen size={14} class="dir-icon" />
                  {/if}
                  <span class="row-label">{entry.name}</span>
                </button>
              {:else}
                <div class="tree-file-wrap" class:is-active={active}>
                  <button
                    type="button"
                    class="tree-row tree-file"
                    class:is-active={active}
                    style:padding-left={`${12 + depth * 14}px`}
                    title={entry.relative_path}
                    onclick={() => void store.openDocument(entry.path, true)}
                  >
                    <FileText size={14} class="file-icon" />
                    <span class="row-label">{entry.name}</span>
                    <span class="row-badges">
                      {#if entry.inspected === false}
                        <span
                          class="status-icon unknown"
                          title="Not inspected (workspace scan limit)"
                        >
                          ?
                        </span>
                      {:else if !entry.valid || entry.ambiguous}
                        <span class="status-icon danger" title="Needs recovery">
                          <ShieldAlert size={13} />
                        </span>
                      {:else if entry.has_desync}
                        <span class="status-icon warn" title="Commented text changed">
                          <AlertTriangle size={12} />
                        </span>
                      {/if}
                      {#if entry.open_discussions > 0}
                        <span
                          class="thread-pill"
                          title={`${entry.open_discussions} open discussion(s)`}
                        >
                          {entry.open_discussions}
                        </span>
                      {/if}
                      {#if dirty}
                        <span class="dirty-dot" title="Modified in Git"></span>
                      {/if}
                    </span>
                  </button>
                  <button
                    type="button"
                    class="row-action"
                    title="Rename document"
                    aria-label={`Rename ${entry.name}`}
                    onclick={(event) => beginRename(entry, event.currentTarget)}
                  >
                    <Pencil size={11} />
                  </button>
                </div>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  {:else}
    <div class="outline-scroll">
      {#if store.outline.length === 0}
        <div class="empty-rail">
          <p>Add headings (<code>#</code>, <code>##</code>) to build a clickable document outline.</p>
        </div>
      {:else}
        <ul class="outline-list">
          {#each store.outline as heading (heading.id)}
            <li>
              <button
                type="button"
                class="outline-item level-{heading.level}"
                style:padding-left={`${10 + (heading.level - 1) * 12}px`}
                onclick={() => store.getEditor()?.scrollToHeading(heading)}
              >
                {heading.text}
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  {/if}
</aside>

<style>
  .sidebar {
    width: 252px;
    flex: 0 0 252px;
    display: flex;
    flex-direction: column;
    min-height: 0;
    background: var(--bg-sidebar);
    border-right: 1px solid var(--border-subtle);
    user-select: none;
  }

  .sidebar-tabs {
    height: 44px;
    display: grid;
    grid-template-columns: 1fr 1fr;
    align-items: center;
    gap: 4px;
    padding: 0 10px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .stab {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 5px 8px;
    border-radius: var(--radius-sm);
    border: none;
    background: transparent;
    color: var(--text-muted);
    font-size: 12.5px;
    font-weight: 500;
    transition: background 0.12s ease, color 0.12s ease;
  }

  .stab:hover {
    color: var(--text-primary);
    background: var(--bg-hover);
  }

  .stab.is-active {
    background: var(--bg-paper);
    color: var(--text-primary);
    font-weight: 600;
    box-shadow: var(--shadow-xs);
  }

  .files-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 4px;
    padding: 8px 10px 4px;
  }

  .workspace-title {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    border: 1px solid transparent;
    background: transparent;
    padding: 3px 6px;
    border-radius: var(--radius-sm);
    color: var(--text-secondary);
    font-size: 12px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    min-width: 0;
    overflow: hidden;
    cursor: pointer;
  }

  .workspace-title span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .workspace-title:hover {
    border-color: var(--border-subtle);
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .files-actions {
    display: flex;
    align-items: center;
    gap: 2px;
    flex-shrink: 0;
  }

  .icon-btn.mini {
    width: 24px;
    height: 24px;
  }

  .filter-box {
    padding: 4px 10px 6px;
  }

  .filter-input {
    width: 100%;
    padding: 5px 9px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-subtle);
    background: var(--bg-paper);
    font-size: 12px;
    color: var(--text-primary);
  }

  .filter-input:focus {
    outline: none;
    border-color: var(--accent);
  }

  .inline-create {
    padding: 6px 10px 8px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-subtle);
  }

  .inline-create-actions {
    display: flex;
    gap: 6px;
  }

  .tree-scroll,
  .outline-scroll {
    flex: 1 1 auto;
    overflow-y: auto;
    padding: 4px 6px 20px;
  }

  .file-tree,
  .outline-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .tree-file-wrap {
    position: relative;
    display: flex;
    align-items: center;
    border-radius: var(--radius-sm);
  }

  .tree-file-wrap:hover .row-action {
    opacity: 1;
  }

  .tree-row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 8px;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-secondary);
    font-size: 13px;
    text-align: left;
    min-width: 0;
    transition: background 0.1s ease, color 0.1s ease;
  }

  .tree-row:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .tree-row.is-active {
    background: var(--bg-active);
    color: var(--accent);
    font-weight: 600;
  }

  .tree-dir {
    font-weight: 500;
    color: var(--text-secondary);
  }

  :global(.dir-icon) {
    color: var(--text-muted);
    flex-shrink: 0;
  }

  :global(.file-icon) {
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .tree-row.is-active :global(.file-icon) {
    color: var(--accent);
  }

  .row-label {
    flex: 1 1 auto;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .row-badges {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    flex-shrink: 0;
  }

  .thread-pill {
    font-size: 10.5px;
    font-weight: 600;
    padding: 1px 5px;
    border-radius: 999px;
    background: var(--bg-subtle);
    color: var(--text-muted);
  }

  .tree-row.is-active .thread-pill {
    background: var(--accent-soft);
    color: var(--accent);
  }

  .dirty-dot {
    width: 6px;
    height: 6px;
    border-radius: 999px;
    background: var(--accent);
  }

  .status-icon.warn {
    color: var(--warn);
    display: inline-flex;
  }

  .status-icon.danger {
    color: var(--danger);
    display: inline-flex;
  }

  .status-icon.unknown {
    color: var(--text-muted);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 13px;
    height: 13px;
    border: 1px solid currentColor;
    border-radius: 999px;
    font-size: 9px;
    font-weight: 700;
    line-height: 1;
  }

  .row-action {
    position: absolute;
    right: 4px;
    opacity: 0;
    border: none;
    background: var(--bg-elevated);
    color: var(--text-muted);
    width: 20px;
    height: 20px;
    border-radius: 4px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    box-shadow: var(--shadow-xs);
    transition: opacity 0.1s ease, color 0.1s ease;
  }

  .row-action:hover {
    color: var(--text-primary);
  }

  .rename-row {
    padding: 2px 6px;
  }

  .rename-input {
    padding: 3px 6px;
    font-size: 12.5px;
  }

  .outline-item {
    width: 100%;
    border: none;
    background: transparent;
    border-radius: var(--radius-sm);
    padding: 5px 8px;
    text-align: left;
    font-size: 12.5px;
    color: var(--text-secondary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    transition: background 0.1s ease, color 0.1s ease;
  }

  .outline-item:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .outline-item.level-1 {
    font-weight: 600;
    color: var(--text-primary);
  }

  .empty-rail {
    padding: 20px 12px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    align-items: flex-start;
    color: var(--text-muted);
    font-size: 12.5px;
    line-height: 1.5;
  }

  .empty-rail p {
    margin: 0;
  }

  .empty-rail .loading-row {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
</style>
