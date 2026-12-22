<script lang="ts">
  import {
    Bell,
    CheckCircle2,
    ChevronRight,
    Cloud,
    CloudAlert,
    Edit3,
    Eye,
    GitBranch,
    Loader2,
    MessageSquare,
    MessageSquarePlus,
    PanelLeft,
    Search,
    Settings,
  } from "@lucide/svelte";
  import type { InteractionMode } from "../editor/editor";
  import type { TeffStore } from "../state/appStore.svelte";
  import AppMenuBar from "./AppMenuBar.svelte";

  interface Props {
    store: TeffStore;
  }

  let { store }: Props = $props();

  const modes: Array<{
    id: InteractionMode;
    label: string;
    hint: string;
  }> = [
    { id: "editing", label: "Editing", hint: "Edit document directly" },
    { id: "suggesting", label: "Suggesting", hint: "Edits become suggestions" },
    { id: "viewing", label: "Viewing", hint: "Read-only mode" },
  ];

  const actorInitials = $derived.by(() => {
    const label = store.displayActor(store.effectiveActor).replace(/^@/, "").trim();
    const parts = label.split(/\s+/);
    if (parts.length >= 2) {
      return `${parts[0]?.[0] ?? ""}${parts[1]?.[0] ?? ""}`.toUpperCase();
    }
    return label.slice(0, 2).toUpperCase() || "ME";
  });

  const syncBadge = $derived.by(() => {
    if (store.pendingSemanticConflict !== null) {
      return { label: "Conflicts", tone: "danger" as const };
    }
    if (store.isHosted) {
      if (store.hostedOffline) {
        return { label: "Offline", tone: "warn" as const };
      }
      if (store.hostedReconciliation !== null) {
        return { label: "Conflicts", tone: "danger" as const };
      }
      if (!store.hostedWorkspace) {
        return { label: "Pick repo", tone: "muted" as const };
      }
      const changed = store.hostedChangedPaths.length;
      if (store.hostedWorkspace.workspace.busy_publication_id) {
        return { label: "Pending publish", tone: "warn" as const };
      }
      return changed > 0
        ? { label: `${changed} saved in browser`, tone: "accent" as const }
        : { label: "Published to GitHub", tone: "ok" as const };
    }
    if (store.repoPath.length === 0) {
      return { label: "Local", tone: "muted" as const };
    }
    const status = store.gitStatus;
    if (status === null) {
      return { label: "Sync", tone: "neutral" as const };
    }
    if (!status.on_main) {
      return { label: status.branch ?? "detached", tone: "warn" as const };
    }
    const dirtyCount = store.modifiedMarkdownPaths.length;
    if (dirtyCount > 0) {
      return {
        label: `${dirtyCount} unsynced`,
        tone: "accent" as const,
      };
    }
    if ((status.behind ?? 0) > 0) {
      return { label: `${status.behind} behind`, tone: "warn" as const };
    }
    if ((status.ahead ?? 0) > 0) {
      return { label: `${status.ahead} to push`, tone: "accent" as const };
    }
    return { label: "Synced", tone: "ok" as const };
  });
</script>

<header class="topbar">
  <div class="topbar-left">
    <button
      type="button"
      class="icon-btn"
      class:is-active={store.sidebarOpen}
      title="Toggle sidebar (Mod+\\)"
      aria-label="Toggle sidebar"
      onclick={() => (store.sidebarOpen = !store.sidebarOpen)}
    >
      <PanelLeft size={17} />
    </button>

    <div class="brand-mark" title="Teff — Local-first Collaborative Docs">
      <span class="brand-dot"></span>
    </div>

    <div class="doc-chrome">
      <div class="doc-title-row">
        <nav class="breadcrumbs" aria-label="Document location">
          <button
            type="button"
            class="crumb crumb-workspace"
            onclick={() => {
              if (store.isHosted) store.hostedRepoModalOpen = true;
              else store.quickSwitcherOpen = true;
            }}
            title={store.isHosted ? "Switch repository or browser draft" : "Switch file or workspace (Mod+P)"}
          >
            {store.workspace?.name ?? "No workspace"}
          </button>
          {#if store.currentFileName}
            <ChevronRight size={13} class="crumb-sep" />
            <button
              type="button"
              class="crumb crumb-doc"
              onclick={() => (store.quickSwitcherOpen = true)}
              title={store.documentPath}
            >
              {store.currentFileName}
            </button>
          {/if}
        </nav>

        {#if store.view !== null || store.statusActivity.length > 0}
          <div class="save-pill" role="status" aria-live="polite" title="Status">
            {#if store.suggestionError}
              <button type="button" class="btn btn-sm" onclick={() => void store.retrySuggestions()}>
                Not saved. Retry
              </button>
            {:else if store.statusActivity.length > 0}
              <Loader2 size={13} class="spin" />
              <span>{store.statusActivity}</span>
            {:else if store.saveState === "saving"}
              <Loader2 size={13} class="spin" />
              <span>Saving</span>
            {:else if store.suggestionDirty}
              <span class="dot dot-dirty"></span>
              <span>Saving</span>
            {:else if store.saveState === "dirty"}
              <span class="dot dot-dirty"></span>
              <span>Editing</span>
            {:else}
              <CheckCircle2 size={13} class="ok-icon" />
              <span>Saved</span>
            {/if}
          </div>
        {/if}
      </div>
      <AppMenuBar {store} />
    </div>
  </div>

  <div class="topbar-center">
    {#if store.view !== null}
      <div
        class="mode-switcher"
        role="radiogroup"
        aria-label="Document interaction mode"
      >
        {#each modes as item (item.id)}
          <button
            type="button"
            role="radio"
            aria-checked={store.interactionMode === item.id}
            class="mode-btn mode-{item.id}"
            class:is-active={store.interactionMode === item.id}
            title={item.hint}
            disabled={store.view.ambiguous && item.id !== "viewing"}
            onclick={() => store.setInteractionMode(item.id)}
          >
            {#if item.id === "editing"}
              <Edit3 size={13} />
            {:else if item.id === "suggesting"}
              <MessageSquarePlus size={13} />
            {:else}
              <Eye size={13} />
            {/if}
            <span>{item.label}</span>
          </button>
        {/each}
      </div>
    {/if}
  </div>

  <div class="topbar-right">
    <button
      type="button"
      class="icon-btn"
      title="Quick switcher (Mod+P)"
      aria-label="Quick switcher"
      onclick={() => (store.quickSwitcherOpen = true)}
    >
      <Search size={16} />
    </button>

    {#if store.view !== null}
      <button
        type="button"
        class="comments-btn"
        class:is-active={store.historyOpen}
        title="Comment history (Ctrl+Alt+Shift+A)"
        aria-label="Comment history"
        aria-pressed={store.historyOpen}
        onclick={() => {
          if (store.historyOpen) {
            store.historyOpen = false;
            store.selectDiscussion(null);
          } else store.showHistory();
        }}
      >
        <MessageSquare size={15} />
        {#if store.openDiscussionCount > 0}
          <span class="count-chip">{store.openDiscussionCount}</span>
        {/if}
      </button>
      <select class="display-comments" aria-label="Comment display" value={store.commentDisplay}
        onchange={(event) => {
          const mode = event.currentTarget.value;
          if (mode === "expanded" || mode === "minimized" || mode === "hidden") store.displayComments(mode);
        }}>
        <option value="expanded">Expanded</option>
        <option value="minimized">Minimized</option>
        <option value="hidden">Hidden</option>
      </select>
      {#if store.unread.size}
        <button type="button" class="comments-btn" aria-label="Unread notifications"
          title="Mentions, assignments and replies in this document" onclick={() => store.showHistory("unread")}>
          <Bell size={15} />{store.unread.size}
        </button>
      {/if}
    {/if}

  {#if store.isHosted}
    <button
      type="button"
      class="sync-btn tone-muted"
      title="GitHub account and browser storage"
      onclick={() => (store.hostedAccountModalOpen = true)}
    >
      <span>{store.hostedUser ? `@${store.hostedUser.login}` : "Sign in"}</span>
    </button>
    <button
      type="button"
      class="sync-btn tone-{syncBadge.tone}"
      class:is-open={store.publishModalOpen}
      title="Publish browser drafts to GitHub"
      onclick={() => {
        if (!store.hostedWorkspace) {
          store.hostedRepoModalOpen = true;
          return;
        }
        void store.refreshHostedStatus();
        store.publishModalOpen = true;
      }}
    >
      {#if syncBadge.tone === "danger" || syncBadge.tone === "warn"}
        <CloudAlert size={15} />
      {:else if store.hostedWorkspace}
        <GitBranch size={14} />
      {:else}
        <Cloud size={15} />
      {/if}
      <span>{syncBadge.label}</span>
    </button>
  {:else}
    <button
      type="button"
      class="sync-btn tone-{syncBadge.tone}"
      class:is-open={store.syncPopoverOpen}
      title="Git sync, signed snapshots & team merge"
      onclick={() => {
        if (store.pendingSemanticConflict !== null) {
          store.conflictModalOpen = true;
        } else {
          store.syncPopoverOpen = !store.syncPopoverOpen;
          if (store.syncPopoverOpen) void store.refreshGitStatus();
        }
      }}
    >
      {#if syncBadge.tone === "danger" || syncBadge.tone === "warn"}
        <CloudAlert size={15} />
      {:else if store.repoPath.length > 0}
        <GitBranch size={14} />
      {:else}
        <Cloud size={15} />
      {/if}
      <span>{syncBadge.label}</span>
    </button>
  {/if}

    <button
      type="button"
      class="avatar-btn"
      title={`Signed in as ${store.displayActor(store.effectiveActor)} — Settings`}
      aria-label="Identity and settings"
      onclick={() => (store.settingsModalOpen = true)}
    >
      <span class="avatar-circle">{actorInitials}</span>
    </button>

    <button
      type="button"
      class="icon-btn"
      title="Settings"
      aria-label="Settings"
      onclick={() => (store.settingsModalOpen = true)}
    >
      <Settings size={16} />
    </button>
  </div>
</header>

<style>
  .display-comments {
    max-width: 100px;
    background: transparent;
    border: 0;
    color: var(--text-secondary);
    font-size: 12px;
  }
  @media (max-width: 1150px) {
    .display-comments { width: 22px; }
  }

  .topbar {
    height: 54px;
    min-height: 54px;
    flex: 0 0 54px;
    padding: 0 14px;
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    align-items: center;
    gap: 12px;
    background: var(--bg-topbar);
    backdrop-filter: blur(12px);
    border-bottom: 1px solid var(--border-subtle);
    z-index: 30;
    user-select: none;
  }

  .doc-chrome {
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 1px;
    min-width: 0;
  }

  .doc-title-row {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .topbar-left,
  .topbar-center,
  .topbar-right {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .topbar-center {
    justify-content: center;
  }

  .topbar-right {
    justify-content: flex-end;
  }

  .brand-mark {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    border-radius: 7px;
    background: linear-gradient(135deg, var(--accent), #4f46e5);
    flex-shrink: 0;
    box-shadow: var(--shadow-xs);
  }

  .brand-dot {
    width: 8px;
    height: 8px;
    border-radius: 2px;
    background: #ffffff;
    transform: rotate(45deg);
  }

  .breadcrumbs {
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    overflow: hidden;
  }

  .crumb {
    border: none;
    background: transparent;
    padding: 4px 6px;
    border-radius: var(--radius-sm);
    font-size: 13px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 220px;
    transition: background 0.12s ease, color 0.12s ease;
  }

  .crumb:hover {
    background: var(--bg-hover);
  }

  .crumb-workspace {
    color: var(--text-muted);
    font-weight: 500;
  }

  .crumb-doc {
    color: var(--text-primary);
    font-weight: 600;
  }

  :global(.crumb-sep) {
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .save-pill {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 12px;
    color: var(--text-muted);
    padding: 2px 8px;
    border-radius: var(--radius-pill);
    white-space: nowrap;
  }

  .dot {
    width: 6px;
    height: 6px;
    border-radius: 999px;
  }

  .dot-dirty {
    background: var(--warn);
  }

  :global(.ok-icon) {
    color: var(--ok);
  }

  :global(.spin) {
    animation: spin 1s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  /* Google Docs-style segmented mode switcher */
  .mode-switcher {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    padding: 3px;
    border-radius: var(--radius-pill);
    background: var(--bg-subtle);
    border: 1px solid var(--border-subtle);
  }

  .mode-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border: none;
    background: transparent;
    color: var(--text-secondary);
    padding: 4px 11px;
    border-radius: var(--radius-pill);
    font-size: 12.5px;
    font-weight: 500;
    transition: background 0.14s ease, color 0.14s ease, box-shadow 0.14s ease;
  }

  .mode-btn:hover:not(:disabled):not(.is-active) {
    color: var(--text-primary);
    background: var(--bg-hover);
  }

  .mode-btn.is-active {
    background: var(--bg-paper);
    color: var(--text-primary);
    box-shadow: var(--shadow-xs);
  }

  .mode-btn.mode-editing.is-active {
    color: var(--mode-edit);
  }

  .mode-btn.mode-suggesting.is-active {
    background: var(--mode-suggest-soft);
    color: var(--mode-suggest);
  }

  .mode-btn:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }

  .comments-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 30px;
    padding: 0 9px;
    border-radius: var(--radius-sm);
    border: 1px solid transparent;
    background: transparent;
    color: var(--text-secondary);
    font-size: 12px;
    font-weight: 600;
    transition: background 0.12s ease, color 0.12s ease;
  }

  .comments-btn:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .comments-btn.is-active {
    background: var(--accent-soft);
    color: var(--accent);
    border-color: var(--accent-border);
  }

  .count-chip {
    background: var(--accent-btn);
    color: #ffffff;
    font-size: 10.5px;
    line-height: 1;
    padding: 2px 5px;
    border-radius: 999px;
  }

  .sync-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 30px;
    padding: 0 11px;
    border-radius: var(--radius-pill);
    border: 1px solid var(--border-default);
    background: var(--bg-paper);
    color: var(--text-primary);
    font-size: 12.5px;
    font-weight: 500;
    transition: background 0.12s ease, border-color 0.12s ease;
  }

  .sync-btn:hover {
    background: var(--bg-hover);
  }

  .sync-btn.tone-accent {
    background: var(--accent-btn);
    border-color: var(--accent-btn);
    color: #ffffff;
  }

  .sync-btn.tone-accent:hover {
    background: var(--accent-hover);
  }

  .sync-btn.tone-ok {
    background: var(--ok-soft);
    border-color: var(--ok-border);
    color: var(--ok);
  }

  .sync-btn.tone-warn {
    background: var(--warn-soft);
    border-color: var(--warn-border);
    color: var(--warn);
  }

  .sync-btn.tone-danger {
    background: var(--danger-soft);
    border-color: var(--danger-border);
    color: var(--danger);
  }

  .avatar-btn {
    border: none;
    background: transparent;
    padding: 0;
    display: inline-flex;
    align-items: center;
    border-radius: 999px;
  }

  .avatar-circle {
    width: 28px;
    height: 28px;
    border-radius: 999px;
    background: linear-gradient(135deg, #3b82f6, #6366f1);
    color: #ffffff;
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.02em;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    box-shadow: var(--shadow-xs);
  }

  @media (max-width: 920px) {
    .topbar {
      padding: 0 8px;
      gap: 6px;
    }

    .crumb-workspace,
    :global(.crumb-sep),
    .save-pill span {
      display: none;
    }

    .mode-btn {
      padding: 4px 8px;
      font-size: 12px;
    }
  }
</style>
