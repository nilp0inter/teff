<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import { X } from "@lucide/svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { isTauriRuntime } from "./api/backend";
  import ConflictModal from "./components/ConflictModal.svelte";
  import DocumentCanvas from "./components/DocumentCanvas.svelte";
  import HostedAccount from "./components/HostedAccount.svelte";
  import HostedConflictModal from "./components/HostedConflictModal.svelte";
  import InspectorDrawer from "./components/InspectorDrawer.svelte";
  import LeftSidebar from "./components/LeftSidebar.svelte";
  import MarginPanel from "./components/MarginPanel.svelte";
  import PublishPopover from "./components/PublishPopover.svelte";
  import QuickSwitcher from "./components/QuickSwitcher.svelte";
  import RecoveryModal from "./components/RecoveryModal.svelte";
  import RepositoryPicker from "./components/RepositoryPicker.svelte";
  import ReviewPreview from "./components/ReviewPreview.svelte";
  import SettingsModal from "./components/SettingsModal.svelte";
  import SyncPopover from "./components/SyncPopover.svelte";
  import TopBar from "./components/TopBar.svelte";
  import type { TeffStore } from "./state/appStore.svelte";

  let { store }: { store: TeffStore } = $props();

  let anchorTops = $state<Record<string, number>>({});

  let reviewPrefix = "";

  async function enterDiscussion(prefix: string, suggestionsOnly: boolean): Promise<void> {
    if (!store.view) return;
    const threads = store.openThreads.filter((d) =>
      d.thread_status !== "resolved" && (!suggestionsOnly || d.proposals.some((p) =>
        p.version.occurrence === d.occurrence && !p.superseded && p.verdict === "pending")),
    );
    const start = (d: (typeof threads)[number]) => d.anchor.marker_endpoint - d.anchor.byte_length;
    threads.sort((a, b) => start(a) - start(b));
    const current = threads.findIndex((d) => d.id === store.selectedDiscussionId);
    const cursor = store.getEditor()?.getSelectionRange()?.start ?? 0;
    let target;
    if (prefix === "e") {
      target = threads[current] ?? threads.find((d) =>
        start(d) <= cursor && d.anchor.marker_endpoint >= cursor);
    } else if (prefix === "n") {
      target = current >= 0 ? threads[current + 1] : threads.find((d) => start(d) >= cursor);
      target ??= threads[0];
    } else {
      if (current >= 0) target = threads.at(current - 1);
      else {
        for (const thread of threads) {
          if (start(thread) > cursor) break;
          target = thread;
        }
        target ??= threads.at(-1);
      }
    }
    if (!target) return;
    store.getEditor()?.commitInlineSuggestDraft();
    store.historyOpen = false;
    store.selectDiscussion(target.id);
    await tick();
    document.querySelector<HTMLElement>(`[data-card-discussion-id="${CSS.escape(target.id)}"]`)
      ?.focus({ preventScroll: true });
  }

  function handleGlobalKeydown(event: KeyboardEvent): void {
    if (event.defaultPrevented || event.isComposing) return;
    if (store.bulkReview) {
      if (event.key === "Escape") store.bulkReview = null;
      return;
    }
    const mod = event.metaKey || event.ctrlKey;
    const key = event.key.toLowerCase();
    if (key === "control" || key === "meta" || key === "alt" || key === "shift") return;
    const inField = event.target instanceof Element && event.target.closest("input, textarea, select");
    const prefix = reviewPrefix;
    reviewPrefix = "";

    if (store.view && !inField && mod && (event.altKey || (event.ctrlKey && event.metaKey))) {
      if (event.shiftKey && event.altKey) {
        const mode = key === "x" ? "suggesting" : key === "z" ? "editing" : key === "c" ? "viewing" : null;
        if (mode && (!store.view.ambiguous || mode === "viewing")) {
          event.preventDefault();
          store.setInteractionMode(mode);
          return;
        }
        if (key === "a") {
          event.preventDefault();
          store.getEditor()?.commitInlineSuggestDraft();
          store.showHistory();
          return;
        }
      } else if (!event.shiftKey) {
        if (key === "m" && event.altKey) {
          event.preventDefault();
          store.startDraftComment();
          return;
        }
        if (key === "n" || key === "p" || key === "e") {
          event.preventDefault();
          reviewPrefix = key;
          return;
        }
        if (prefix && (key === "c" || key === "u")) {
          event.preventDefault();
          void enterDiscussion(prefix, key === "u");
          return;
        }
      }
    }

    if (mod && !event.altKey && key === "k" && !inField && store.view &&
        !store.view.ambiguous && store.surfaceMode === "rendered" && store.interactionMode !== "viewing") {
      event.preventDefault();
      store.getEditor()?.commitInlineSuggestDraft();
      store.linkPopoverOpen = true;
      return;
    }

    if (mod && !event.altKey && key === "p") {
      event.preventDefault();
      store.quickSwitcherOpen = !store.quickSwitcherOpen;
      return;
    }

    if (mod && event.key.toLowerCase() === "f" && store.view !== null) {
      event.preventDefault();
      store.findBarOpen = true;
      return;
    }

    if (mod && event.key === "\\") {
      event.preventDefault();
      store.sidebarOpen = !store.sidebarOpen;
      return;
    }

    if (mod && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "s") {
      event.preventDefault();
      void store.flushDocument().then((ok) => {
        if (ok) store.pushToast("info", "Document saved", 1800);
      });
      return;
    }

    if (event.key === "Escape") {
      if (store.quickSwitcherOpen) {
        store.quickSwitcherOpen = false;
      } else if (store.conflictModalOpen) {
        store.conflictModalOpen = false;
      } else if (store.recoveryModalOpen) {
        store.recoveryModalOpen = false;
      } else if (store.syncPopoverOpen) {
        store.syncPopoverOpen = false;
      } else if (store.inspectorDrawerOpen) {
        store.inspectorDrawerOpen = false;
      } else if (store.settingsModalOpen) {
        store.settingsModalOpen = false;
      } else if (store.linkPopoverOpen) {
        store.linkPopoverOpen = false;
        store.getEditor()?.focus();
      } else if (store.findBarOpen) {
        store.findBarOpen = false;
        store.getEditor()?.focus();
      } else if (store.selectedDiscussionId || store.historyOpen) {
        store.historyOpen = false;
        store.selectDiscussion(null);
        store.getEditor()?.focus();
      }
    }
  }

  onMount(() => {
    if (window.innerWidth < 1080) {
      store.sidebarOpen = false;
    }
    void store.initialize();
    const closeListener = isTauriRuntime()
      ? getCurrentWindow().onCloseRequested(async (event) => {
          if (!(await store.flushDocument())) event.preventDefault();
        })
      : null;
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const onThemeChange = () => {
      if (store.theme === "system") store.applyTheme("system");
    };
    media.addEventListener("change", onThemeChange);
    window.addEventListener("keydown", handleGlobalKeydown);

    return () => {
      void closeListener?.then((off) => off());
      media.removeEventListener("change", onThemeChange);
      window.removeEventListener("keydown", handleGlobalKeydown);
    };
  });

  onDestroy(() => {
    store.destroy();
  });

  const showMargin = $derived(store.view !== null && (store.historyOpen ||
    (store.commentDisplay === "expanded" && (store.openDiscussionCount > 0 || store.draftComment))));
</script>

<div class="shell">
  {#if store.isDemoMode}
    <div class="demo-banner">
      <strong>Teff demo</strong>
      <span>Git is simulated. Reload to reset the sample files.</span>
      <a href="https://github.com/nilp0inter/teff" target="_blank" rel="noopener noreferrer">Get Teff</a>
    </div>
  {/if}
  <TopBar {store} />

  <main class="workspace-body">
    {#if store.sidebarOpen}
      <LeftSidebar {store} />
    {/if}

    <DocumentCanvas
      {store}
      onAnchorPositions={(tops) => (anchorTops = tops)}
    />

    {#if showMargin}
      <MarginPanel {store} {anchorTops} />
    {/if}
  </main>

  {#if store.bulkReview}
    <ReviewPreview {store} />
  {/if}

  {#if store.syncPopoverOpen}
    <SyncPopover {store} />
  {/if}

  {#if store.conflictModalOpen}
    <ConflictModal {store} />
  {/if}

  {#if store.recoveryModalOpen}
    <RecoveryModal {store} />
  {/if}

  {#if store.inspectorDrawerOpen}
    <InspectorDrawer {store} />
  {/if}

  {#if store.quickSwitcherOpen}
    <QuickSwitcher {store} />
  {/if}

  {#if store.settingsModalOpen}
    <SettingsModal {store} />
  {/if}

  {#if store.isHosted && store.hostedOffline}
    <div class="demo-banner">
      <strong>Offline</strong>
      <span>Showing drafts saved in this browser. Sign-in and GitHub publication require connectivity.</span>
    </div>
  {/if}
  {#if store.isHosted && store.hostedStaleRecovery}
    <div class="demo-banner" role="alert">
      <strong>Draft conflict in this browser</strong>
      <span>Another tab updated <code>{store.hostedStaleRecovery.path}</code>. Both bodies are preserved.</span>
      <button type="button" class="btn btn-sm" onclick={() => void store.resolveStaleRecoveryUseSaved()}>Use saved browser version</button>
      <button type="button" class="btn btn-sm btn-primary" onclick={() => void store.resolveStaleRecoveryApplyMine()}>Apply my body</button>
    </div>
  {/if}
  {#if store.hostedRepoModalOpen}
    <RepositoryPicker {store} />
  {/if}

  {#if store.publishModalOpen}
    <PublishPopover {store} />
  {/if}

  {#if store.hostedAccountModalOpen}
    <HostedAccount {store} />
  {/if}

  {#if store.hostedConflictModalOpen}
    <HostedConflictModal {store} />
  {/if}

  {#if store.toasts.length > 0}
    <div class="toast-stack" aria-live="polite">
      {#each store.toasts as toast (toast.id)}
        <div class="toast toast-{toast.kind}" role={toast.kind === "error" ? "alert" : "status"}>
          <span class="toast-msg">{toast.message}</span>
          <button
            type="button"
            class="toast-close"
            aria-label="Dismiss notification"
            onclick={() => store.dismissToast(toast.id)}
          >
            <X size={13} />
          </button>
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .shell {
    height: 100%;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    background: var(--bg-canvas);
  }

  .demo-banner {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    align-items: center;
    gap: 4px 12px;
    padding: 6px 12px;
    background: var(--accent-soft);
    color: var(--text-primary);
    font-size: 13px;
    text-align: center;
  }

  .demo-banner a {
    color: var(--accent);
    text-decoration: underline;
  }

  .workspace-body {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    overflow: hidden;
    position: relative;
  }

  @media (max-width: 960px) {
    .workspace-body :global(.sidebar) {
      position: absolute;
      top: 0;
      bottom: 0;
      left: 0;
      z-index: 40;
      box-shadow: var(--shadow-lg);
    }

    .workspace-body :global(.margin-rail) {
      position: absolute;
      top: 0;
      bottom: 0;
      right: 0;
      z-index: 40;
      width: min(320px, 88vw);
      box-shadow: var(--shadow-lg);
    }
  }

  .toast-stack {
    position: fixed;
    right: 18px;
    bottom: 18px;
    z-index: 120;
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-width: 380px;
  }

  .toast {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 9px 12px;
    border-radius: var(--radius-md);
    border: 1px solid var(--border-default);
    background: var(--bg-elevated);
    color: var(--text-primary);
    font-size: 12.5px;
    box-shadow: var(--shadow-md);
    animation: slideUp 0.14s ease-out;
  }

  @keyframes slideUp {
    from {
      opacity: 0;
      transform: translateY(6px);
    }
    to {
      opacity: 1;
      transform: translateY(0);
    }
  }

  .toast-success {
    border-color: var(--ok-border);
    background: var(--ok-soft);
    color: var(--ok);
  }

  .toast-warn {
    border-color: var(--warn-border);
    background: var(--warn-soft);
    color: var(--warn);
  }

  .toast-error {
    border-color: var(--danger-border);
    background: var(--danger-soft);
    color: var(--danger);
  }

  .toast-msg {
    overflow-wrap: anywhere;
  }

  .toast-close {
    border: none;
    background: transparent;
    padding: 2px;
    color: inherit;
    opacity: 0.75;
    display: inline-flex;
  }

  .toast-close:hover {
    opacity: 1;
  }
</style>
