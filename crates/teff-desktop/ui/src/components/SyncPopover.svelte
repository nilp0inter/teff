<script lang="ts">
  import {
    AlertTriangle,
    ArrowDownToLine,
    ArrowUpFromLine,
    CheckCircle2,
    GitBranch,
    GitCommitHorizontal,
    RefreshCw,
    X,
  } from "@lucide/svelte";
  import type { TeffStore } from "../state/appStore.svelte";
  import { shortId } from "../ui/format";

  interface Props {
    store: TeffStore;
  }

  let { store }: Props = $props();

  let commitMessage = $state("");
  let selectedPaths = $state<Set<string>>(new Set());
  let showAdvanced = $state(false);

  const candidatePaths = $derived.by(() => {
    const set = new Set<string>();
    for (const path of store.modifiedMarkdownPaths) {
      set.add(path);
    }
    if (store.currentRelativePath) {
      set.add(store.currentRelativePath);
    }
    return Array.from(set).sort();
  });

  // Auto-select modified Markdown paths whenever status refreshes.
  $effect(() => {
    const modified = store.modifiedMarkdownPaths;
    if (modified.length > 0) {
      selectedPaths = new Set(modified);
    } else if (store.currentRelativePath) {
      selectedPaths = new Set([store.currentRelativePath]);
    }
  });

  function togglePath(path: string): void {
    const next = new Set(selectedPaths);
    if (next.has(path)) next.delete(path);
    else next.add(path);
    selectedPaths = next;
  }

  async function handleCommit(andSync: boolean): Promise<void> {
    const paths = Array.from(selectedPaths);
    const ok = await store.commitDocuments(commitMessage, paths, andSync);
    if (ok) {
      commitMessage = "";
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="popover-backdrop"
  onclick={() => (store.syncPopoverOpen = false)}
></div>

<section class="sync-popover" aria-label="Git sync and signed snapshots">
  <header class="pop-header">
    <div class="pop-title">
      <GitBranch size={15} />
      <span>Sync & Versions</span>
      {#if store.gitStatus}
        <span
          class="branch-chip"
          class:is-warn={!store.gitStatus.on_main}
        >
          {store.gitStatus.branch ?? (store.gitStatus.detached ? "detached" : "no branch")}
        </span>
      {/if}
    </div>
    <div class="pop-actions">
      <button
        type="button"
        class="icon-btn mini"
        title="Refresh status"
        disabled={store.busy || store.repoPath.length === 0}
        onclick={() => void store.refreshGitStatus()}
      >
        <RefreshCw size={14} />
      </button>
      <button
        type="button"
        class="icon-btn mini"
        title="Close"
        onclick={() => (store.syncPopoverOpen = false)}
      >
        <X size={15} />
      </button>
    </div>
  </header>

  {#if store.repoPath.length === 0}
    <div class="pop-empty">
      <p>This folder is not inside a Git repository.</p>
      <p class="muted">
        Open a Git-backed project folder to create signed snapshots and merge with teammates.
      </p>
    </div>
  {:else}
    {#if store.gitStatusError}
      <div class="pop-alert alert-danger">{store.gitStatusError}</div>
    {/if}

    {#if store.gitStatus && !store.gitStatus.on_main}
      <div class="pop-alert alert-warn">
        <AlertTriangle size={14} />
        <span>
          Teff signed commits and sync require the <code>main</code> branch.
        </span>
      </div>
    {/if}

    <div class="status-strip">
      {#if store.gitStatus}
        <span>
          HEAD <code>{shortId(store.gitStatus.commit ?? "unborn", 7)}</code>
        </span>
        {#if store.gitStatus.ahead !== null || store.gitStatus.behind !== null}
          <span>
            {store.gitStatus.ahead ?? 0} ahead · {store.gitStatus.behind ?? 0} behind
          </span>
        {:else if store.remotes.length === 0}
          <span class="muted">No remote configured</span>
        {/if}
      {/if}
    </div>

    <form
      class="commit-box"
      onsubmit={(event) => {
        event.preventDefault();
        void handleCommit(false);
      }}
    >
      <div class="section-label">
        <span>Documents to snapshot</span>
        <span class="muted">{selectedPaths.size} selected</span>
      </div>

      {#if candidatePaths.length === 0}
        <p class="muted small-copy">No modified Markdown documents detected.</p>
      {:else}
        <div class="doc-checklist">
          {#each candidatePaths as path (path)}
            {@const isDirty = store.modifiedMarkdownPaths.includes(path)}
            <label class="doc-check-row">
              <input
                type="checkbox"
                checked={selectedPaths.has(path)}
                onchange={() => togglePath(path)}
              />
              <span class="doc-path">{path}</span>
              {#if isDirty}
                <span class="mod-pill">modified</span>
              {/if}
            </label>
          {/each}
        </div>
      {/if}

      <input
        type="text"
        class="input"
        placeholder="Summary of changes (signed commit message)..."
        bind:value={commitMessage}
        disabled={store.busy}
      />

      <div class="btn-row">
        <button
          type="submit"
          class="btn btn-primary"
          disabled={store.busy ||
            commitMessage.trim().length === 0 ||
            selectedPaths.size === 0 ||
            (store.gitStatus !== null && !store.gitStatus.on_main)}
        >
          <GitCommitHorizontal size={14} />
          <span>Save Snapshot</span>
        </button>

        {#if store.remotes.length > 0}
          <button
            type="button"
            class="btn"
            disabled={store.busy ||
              commitMessage.trim().length === 0 ||
              selectedPaths.size === 0 ||
              (store.gitStatus !== null && !store.gitStatus.on_main)}
            onclick={() => void handleCommit(true)}
          >
            <span>Save & Sync</span>
          </button>
        {/if}
      </div>
    </form>

    {#if store.remotes.length > 0}
      <div class="remote-box">
        <div class="section-label">
          <span>Team sync ({store.selectedRemote}/main)</span>
        </div>
        <div class="btn-row">
          <button
            type="button"
            class="btn"
            disabled={store.busy ||
              (store.gitStatus !== null && !store.gitStatus.on_main)}
            onclick={() => void store.syncWithTeam(Array.from(selectedPaths))}
          >
            <ArrowDownToLine size={14} />
            <span>Pull & Merge</span>
          </button>
          <button
            type="button"
            class="btn"
            disabled={store.busy ||
              (store.gitStatus !== null && !store.gitStatus.on_main)}
            onclick={() => void store.pushToRemote()}
          >
            <ArrowUpFromLine size={14} />
            <span>Push</span>
          </button>
        </div>
      </div>
    {/if}

    {#if store.lastCommit}
      <div class="last-result">
        <CheckCircle2 size={13} />
        <span>
          Last commit <code>{shortId(store.lastCommit.commit, 7)}</code>:
          {store.lastCommit.message}
        </span>
      </div>
    {/if}

    <button
      type="button"
      class="advanced-toggle"
      onclick={() => (showAdvanced = !showAdvanced)}
    >
      {showAdvanced ? "Hide repository settings" : "Repository settings"}
    </button>

    {#if showAdvanced}
      <div class="advanced-box">
        <div class="adv-row">
          <span class="muted">Repo</span>
          <code>{store.repoPath}</code>
        </div>
        {#if store.remotes.length > 0}
          <label class="adv-row">
            <span class="muted">Remote</span>
            <select
              class="select"
              bind:value={store.selectedRemote}
            >
              {#each store.remotes as remote (remote)}
                <option value={remote}>{remote}</option>
              {/each}
            </select>
          </label>
        {/if}
      </div>
    {/if}
  {/if}
</section>

<style>
  .popover-backdrop {
    position: fixed;
    inset: 0;
    z-index: 65;
  }

  .sync-popover {
    position: fixed;
    top: 56px;
    right: 16px;
    z-index: 70;
    width: 376px;
    max-width: calc(100vw - 32px);
    background: var(--bg-elevated);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-lg);
    padding: 14px 16px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .pop-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .pop-title {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 13.5px;
    font-weight: 600;
  }

  .branch-chip {
    font-size: 11px;
    font-weight: 600;
    padding: 1px 7px;
    border-radius: 999px;
    background: var(--ok-soft);
    color: var(--ok);
  }

  .branch-chip.is-warn {
    background: var(--warn-soft);
    color: var(--warn);
  }

  .pop-actions {
    display: flex;
    align-items: center;
    gap: 2px;
  }

  .icon-btn.mini {
    width: 26px;
    height: 26px;
  }

  .pop-empty {
    font-size: 13px;
    color: var(--text-secondary);
  }

  .pop-empty p {
    margin: 0 0 6px;
  }

  .pop-alert {
    display: flex;
    align-items: flex-start;
    gap: 7px;
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    font-size: 12px;
  }

  .alert-warn {
    background: var(--warn-soft);
    border: 1px solid var(--warn-border);
    color: var(--warn);
  }

  .alert-danger {
    background: var(--danger-soft);
    border: 1px solid var(--danger-border);
    color: var(--danger);
  }

  .status-strip {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12px;
    color: var(--text-secondary);
    padding: 6px 10px;
    border-radius: var(--radius-sm);
    background: var(--bg-subtle);
  }

  .commit-box,
  .remote-box {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .remote-box {
    border-top: 1px solid var(--border-subtle);
    padding-top: 10px;
  }

  .section-label {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12px;
    font-weight: 600;
    color: var(--text-secondary);
  }

  .doc-checklist {
    max-height: 140px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 6px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-subtle);
    background: var(--bg-paper);
  }

  .doc-check-row {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 12.5px;
    padding: 3px 4px;
    border-radius: 4px;
    cursor: pointer;
  }

  .doc-check-row:hover {
    background: var(--bg-hover);
  }

  .doc-path {
    flex: 1 1 auto;
    font-family: var(--font-mono);
    font-size: 11.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .mod-pill {
    font-size: 10px;
    font-weight: 600;
    padding: 1px 5px;
    border-radius: 999px;
    background: var(--accent-soft);
    color: var(--accent);
  }

  .btn-row {
    display: flex;
    gap: 8px;
  }

  .btn-row .btn {
    flex: 1 1 0;
  }

  .last-result {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--ok);
    background: var(--ok-soft);
    padding: 6px 9px;
    border-radius: var(--radius-sm);
  }

  .advanced-toggle {
    border: none;
    background: transparent;
    padding: 0;
    color: var(--text-muted);
    font-size: 12px;
    text-align: left;
  }

  .advanced-toggle:hover {
    color: var(--text-primary);
  }

  .advanced-box {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 11.5px;
    padding-top: 6px;
    border-top: 1px solid var(--border-subtle);
  }

  .adv-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .adv-row code {
    font-family: var(--font-mono);
    font-size: 11px;
    overflow-wrap: anywhere;
  }

  .muted {
    color: var(--text-muted);
  }

  .small-copy {
    margin: 0;
    font-size: 12px;
  }
</style>
