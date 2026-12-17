<script lang="ts">
  import {
    AlertTriangle,
    Check,
    Copy,
    Eye,
    ShieldAlert,
    ShieldCheck,
    X,
  } from "@lucide/svelte";
  import type { TeffStore } from "../state/appStore.svelte";
  import { focusDialog } from "../ui/actions";
  import { formatSpan, shortId } from "../ui/format";

  interface Props {
    store: TeffStore;
  }

  let { store }: Props = $props();

  let copied = $state(false);

  async function copyPublicMarkdown(): Promise<void> {
    if (!store.view) return;
    try {
      await navigator.clipboard.writeText(store.view.public_markdown);
      copied = true;
      setTimeout(() => (copied = false), 1800);
    } catch {
      store.pushToast("error", "Could not copy to clipboard.");
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="drawer-backdrop"
  onclick={() => (store.inspectorDrawerOpen = false)}
></div>

<aside
  class="drawer"
  aria-label="Document inspector"
  tabindex="-1"
  use:focusDialog={{ focus: ".dtab" }}
>
  <header class="drawer-header">
    <div class="drawer-tabs" role="tablist">
      <button
        type="button"
        role="tab"
        aria-selected={store.inspectorTab === "integrity"}
        class="dtab"
        class:is-active={store.inspectorTab === "integrity"}
        onclick={() => (store.inspectorTab = "integrity")}
      >
        <ShieldCheck size={14} />
        <span>Integrity</span>
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={store.inspectorTab === "public"}
        class="dtab"
        class:is-active={store.inspectorTab === "public"}
        onclick={() => (store.inspectorTab = "public")}
      >
        <Eye size={14} />
        <span>Public Markdown</span>
      </button>
    </div>

    <button
      type="button"
      class="icon-btn"
      aria-label="Close inspector"
      onclick={() => (store.inspectorDrawerOpen = false)}
    >
      <X size={16} />
    </button>
  </header>

  <div class="drawer-body">
    {#if store.view === null}
      <p class="muted">No document is currently open.</p>
    {:else if store.inspectorTab === "integrity"}
      {@const view = store.view}
      <div
        class="health-banner"
        class:is-ok={view.valid && !view.has_stale}
        class:is-warn={view.valid && view.has_stale}
        class:is-bad={!view.valid}
      >
        {#if !view.valid}
          <ShieldAlert size={18} />
          <div>
            <strong>Integrity verification failed</strong>
            <p>Outcome: {view.outcome}. Explicit recovery is required before committing.</p>
          </div>
        {:else if view.has_stale}
          <AlertTriangle size={18} />
          <div>
            <strong>Valid with desynchronized targets</strong>
            <p>Metadata is intact, but one or more anchored passages changed externally.</p>
          </div>
        {:else}
          <ShieldCheck size={18} />
          <div>
            <strong>All discussions verified</strong>
            <p>Structure, anchors, and per-discussion Merkle roots match exact bytes on disk.</p>
          </div>
        {/if}
      </div>

      {#if store.needsRecovery}
        <button
          type="button"
          class="btn btn-danger"
          onclick={() => {
            store.inspectorDrawerOpen = false;
            void store.openRecoveryModal();
          }}
        >
          Open Document Recovery
        </button>
      {/if}

      <div class="meta-table">
        <span>Path</span><code>{view.path}</code>
        <span>Revision</span><code>{view.revision}</code>
        <span>Content Token</span><code>{shortId(view.content_token, 16)}</code>
        <span>Body Size</span><code>{view.body.length} chars</code>
        <span>Raw File</span><code>{view.raw_bytes} bytes</code>
        <span>Threads</span><code>{view.discussions.length}</code>
      </div>

      {#if view.quarantine.spans.length > 0 || view.quarantine.commit_blocked}
        <section class="drawer-section">
          <h3>Quarantine</h3>
          <p class="small">
            Commit blocked: <strong>{view.quarantine.commit_blocked ? "yes" : "no"}</strong> ·
            Ordinary writes disabled: <strong>{view.quarantine.ordinary_writes_disabled ? "yes" : "no"}</strong>
          </p>
          {#if view.quarantine.spans.length > 0}
            <ul class="diag-list">
              {#each view.quarantine.spans as region}
                <li><code>{region.kind}</code> at {formatSpan(region.span)}</li>
              {/each}
            </ul>
          {/if}
        </section>
      {/if}

      {#if view.diagnostics.length > 0}
        <section class="drawer-section">
          <h3>Diagnostics ({view.diagnostics.length})</h3>
          <ul class="diag-list">
            {#each view.diagnostics as diag}
              <li class="diag-{diag.severity}">
                <strong>{diag.kind}:</strong> {diag.message}
                {#if diag.span}
                  <span class="muted"> ({formatSpan(diag.span)})</span>
                {/if}
              </li>
            {/each}
          </ul>
        </section>
      {/if}

      {#each view.discussions as thread (thread.id)}
        <details class="drawer-section">
          <summary>{thread.summary || "Discussion"} ({shortId(thread.id, 8)})</summary>
          <div class="meta-table">
            <span>Discussion</span><code>{thread.id}</code>
            <span>Occurrence</span><code>{thread.occurrence}</code>
            <span>Byte range</span><code>{thread.anchor.marker_endpoint - thread.anchor.byte_length}..{thread.anchor.marker_endpoint}</code>
            <span>Fragment SHA-1</span><code>{thread.anchor.expected_sha1}</code>
            <span>Merkle root</span><code>{thread.root ?? "Unavailable"}</code>
          </div>
          <ul class="diag-list">
            {#each thread.events as event (event.id)}
              <li><code>{event.id}</code> {event.kind} {event.actor ?? ""} {event.decision ?? ""}</li>
            {/each}
          </ul>
        </details>
      {/each}

      {#if view.conflicts.length > 0}
        <section class="drawer-section">
          <h3>Acceptance Conflicts</h3>
          {#each view.conflicts as conflict}
            <div class="conflict-card">
              <div class="muted">Occurrence {shortId(conflict.occurrence, 10)}</div>
              {#each conflict.effects as effect}
                <p>
                  <code>{effect.effect === "" ? "(delete)" : effect.effect}</code>
                  <span class="muted"> — {effect.contributors.join(", ")}</span>
                </p>
              {/each}
            </div>
          {/each}
        </section>
      {/if}
    {:else}
      <div class="public-header">
        <p class="small muted">
          Public view renders accepted Markdown plus human-readable footnote summaries, omitting hidden Teff XML metadata.
        </p>
        <button type="button" class="btn btn-sm" onclick={() => void copyPublicMarkdown()}>
          {#if copied}
            <Check size={13} />
            <span>Copied</span>
          {:else}
            <Copy size={13} />
            <span>Copy</span>
          {/if}
        </button>
      </div>
      <pre class="public-pre">{store.view.public_markdown}</pre>
    {/if}
  </div>
</aside>

<style>
  .drawer-backdrop {
    position: fixed;
    inset: 0;
    z-index: 75;
    background: var(--bg-backdrop);
  }

  .drawer {
    position: fixed;
    top: 0;
    right: 0;
    bottom: 0;
    width: min(500px, 92vw);
    z-index: 80;
    background: var(--bg-paper);
    border-left: 1px solid var(--border-default);
    box-shadow: var(--shadow-lg);
    display: flex;
    flex-direction: column;
  }

  .drawer-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 16px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .drawer-tabs {
    display: flex;
    gap: 6px;
  }

  .dtab {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 11px;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    font-size: 13px;
    font-weight: 500;
  }

  .dtab.is-active {
    background: var(--accent-soft);
    color: var(--accent);
    font-weight: 600;
  }

  .drawer-body {
    flex: 1 1 auto;
    overflow-y: auto;
    padding: 16px 18px 28px;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .health-banner {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 12px 14px;
    border-radius: var(--radius-md);
    font-size: 13px;
  }

  .health-banner p {
    margin: 3px 0 0;
    font-size: 12px;
  }

  .health-banner.is-ok {
    background: var(--ok-soft);
    border: 1px solid var(--ok-border);
    color: var(--ok);
  }

  .health-banner.is-warn {
    background: var(--warn-soft);
    border: 1px solid var(--warn-border);
    color: var(--warn);
  }

  .health-banner.is-bad {
    background: var(--danger-soft);
    border: 1px solid var(--danger-border);
    color: var(--danger);
  }

  .meta-table {
    display: grid;
    grid-template-columns: 110px 1fr;
    gap: 6px 12px;
    font-size: 12.5px;
    padding: 12px;
    border-radius: var(--radius-md);
    background: var(--bg-subtle);
  }

  .meta-table span {
    color: var(--text-muted);
  }

  .meta-table code {
    font-family: var(--font-mono);
    font-size: 11.5px;
    overflow-wrap: anywhere;
  }

  .drawer-section h3 {
    margin: 0 0 8px;
    font-size: 12px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-muted);
  }

  .diag-list {
    margin: 0;
    padding-left: 18px;
    font-size: 12.5px;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .diag-error { color: var(--danger); }
  .diag-warning { color: var(--warn); }

  .conflict-card {
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    background: var(--danger-soft);
    border: 1px solid var(--danger-border);
    font-size: 12px;
  }

  .conflict-card p {
    margin: 4px 0 0;
  }

  .public-header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 10px;
  }

  .public-pre {
    margin: 0;
    padding: 14px;
    border-radius: var(--radius-md);
    background: var(--bg-code);
    border: 1px solid var(--border-subtle);
    font-family: var(--font-mono);
    font-size: 12.5px;
    line-height: 1.55;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .small {
    margin: 0;
    font-size: 12.5px;
  }

  .muted {
    color: var(--text-muted);
  }
</style>
