<script lang="ts">
  import {
    CheckCircle2,
    History,
    ShieldAlert,
    ShieldCheck,
    Trash2,
    X,
  } from "@lucide/svelte";
  import type { TeffStore } from "../state/appStore.svelte";
  import { focusDialog } from "../ui/actions";
  import { shortId } from "../ui/format";
  import {
    buildRecoveryRequest,
    describeRecoveryMode,
    describeRemainingQuarantine,
    type RecoveryModeKind,
  } from "../ui/recoveryForm";

  interface Props {
    store: TeffStore;
  }

  let { store }: Props = $props();

  let mode = $state<RecoveryModeKind>("");
  let commitSha = $state("");
  let discussionId = $state("");
  let actor = $state("");
  let reason = $state("");
  let validationError = $state("");

  $effect(() => {
    if (actor === "") actor = store.effectiveActor;
  });

  const modes: Array<{
    id: Exclude<RecoveryModeKind, "">;
    title: string;
    desc: string;
  }> = [
    {
      id: "restore_from_commit",
      title: "Restore from Git commit",
      desc: "Replace the document with a verified historical snapshot from Git.",
    },
    {
      id: "remove_discussion",
      title: "Remove corrupt thread",
      desc: "Delete only the damaged discussion metadata while preserving body text.",
    },
    {
      id: "accept_current_bytes",
      title: "Accept current bytes",
      desc: "Record an explicit recovery audit event and recompute the thread root.",
    },
  ];

  async function handleSubmit(): Promise<void> {
    const check = buildRecoveryRequest({
      mode,
      commit: commitSha,
      discussionId,
      actor,
      reason,
    });
    if (!check.ok) {
      validationError = check.error.message;
      return;
    }
    validationError = "";
    const ok = await store.submitRecovery(check.request);
    if (ok) {
      mode = "";
      commitSha = "";
      discussionId = "";
      reason = "";
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="modal-backdrop"
  onclick={() => (store.recoveryModalOpen = false)}
>
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="recovery-modal"
    role="dialog"
    aria-modal="true"
    aria-label="Document recovery"
    tabindex="-1"
    use:focusDialog={{ focus: ".mode-card" }}
    onclick={(event) => event.stopPropagation()}
  >
    <header class="modal-header">
      <div class="title-group">
        <div class="title-icon">
          <ShieldAlert size={18} />
        </div>
        <div>
          <h2>Document Recovery</h2>
          <p class="subtitle">
            Teff never repairs corrupted metadata silently. Choose an explicit recovery action.
          </p>
        </div>
      </div>
      <button
        type="button"
        class="icon-btn"
        aria-label="Close"
        onclick={() => (store.recoveryModalOpen = false)}
      >
        <X size={18} />
      </button>
    </header>

    <div class="modal-content">
      {#if store.lastRecoveryReceipt !== null}
        <div class="receipt-box">
          <div class="receipt-head">
            <CheckCircle2 size={15} />
            <span>Recovery complete</span>
          </div>
          <p>
            <strong>Action:</strong> {describeRecoveryMode(store.lastRecoveryReceipt.mode)}
          </p>
          <p>
            <strong>Remaining quarantine:</strong>
            {describeRemainingQuarantine(store.lastRecoveryReceipt.remaining_quarantine)}
          </p>
        </div>
      {/if}

      <div class="mode-grid">
        {#each modes as item (item.id)}
          <button
            type="button"
            class="mode-card"
            class:is-selected={mode === item.id}
            onclick={() => {
              mode = item.id;
              validationError = "";
            }}
          >
            <div class="mode-card-head">
              {#if item.id === "restore_from_commit"}
                <History size={15} />
              {:else if item.id === "remove_discussion"}
                <Trash2 size={15} />
              {:else}
                <ShieldCheck size={15} />
              {/if}
              <span>{item.title}</span>
            </div>
            <p>{item.desc}</p>
          </button>
        {/each}
      </div>

      {#if mode === "restore_from_commit"}
        <div class="target-section">
          <label class="field">
            <span>Target Git commit SHA</span>
            <input
              type="text"
              class="input mono"
              placeholder="Paste commit SHA or pick below"
              bind:value={commitSha}
            />
          </label>
          {#if store.recentCommits.length > 0}
            <div class="commit-picker">
              {#each store.recentCommits as commit (commit.sha)}
                <button
                  type="button"
                  class="commit-row"
                  class:is-picked={commitSha === commit.sha}
                  onclick={() => (commitSha = commit.sha)}
                >
                  <code>{commit.short_sha}</code>
                  <span class="commit-subject">{commit.subject}</span>
                  <span class="commit-meta">{commit.author} · {commit.relative_date}</span>
                </button>
              {/each}
            </div>
          {/if}
        </div>
      {:else if mode === "remove_discussion" || mode === "accept_current_bytes"}
        <div class="target-section">
          <label class="field">
            <span>Target discussion</span>
            <select class="select" bind:value={discussionId}>
              <option value="">Choose a discussion...</option>
              {#each store.view?.discussions ?? [] as discussion (discussion.id)}
                <option value={discussion.id}>
                  [{discussion.health}] {shortId(discussion.id, 10)} — {discussion.summary}
                </option>
              {/each}
            </select>
          </label>
        </div>
      {/if}

      <div class="audit-fields">
        <label class="field">
          <span>Actor (recorded in audit trail)</span>
          <input type="text" class="input" bind:value={actor} />
        </label>
        <label class="field">
          <span>Reason for recovery</span>
          <textarea
            class="textarea"
            rows={2}
            placeholder="Explain why this recovery is being performed..."
            bind:value={reason}
          ></textarea>
        </label>
      </div>

      {#if validationError}
        <div class="error-line" role="alert">{validationError}</div>
      {/if}
    </div>

    <footer class="modal-footer">
      <button
        type="button"
        class="btn btn-ghost"
        onclick={() => (store.recoveryModalOpen = false)}
      >
        Close
      </button>
      <button
        type="button"
        class="btn btn-danger"
        disabled={store.busy || mode === ""}
        onclick={() => void handleSubmit()}
      >
        Run Explicit Recovery
      </button>
    </footer>
  </div>
</div>

<style>
  .modal-backdrop {
    position: fixed;
    inset: 0;
    z-index: 90;
    background: var(--bg-backdrop);
    backdrop-filter: blur(4px);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 20px;
  }

  .recovery-modal {
    width: min(680px, 100%);
    max-height: 88vh;
    background: var(--bg-paper);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-lg);
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .modal-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 16px 20px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .title-group {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .title-icon {
    width: 36px;
    height: 36px;
    border-radius: var(--radius-md);
    background: var(--danger-soft);
    color: var(--danger);
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .modal-header h2 {
    margin: 0;
    font-size: 16px;
  }

  .subtitle {
    margin: 2px 0 0;
    font-size: 12.5px;
    color: var(--text-muted);
  }

  .modal-content {
    padding: 16px 20px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .receipt-box {
    background: var(--ok-soft);
    border: 1px solid var(--ok-border);
    border-radius: var(--radius-md);
    padding: 10px 12px;
    font-size: 12.5px;
    color: var(--ok);
  }

  .receipt-head {
    display: flex;
    align-items: center;
    gap: 6px;
    font-weight: 700;
    margin-bottom: 4px;
  }

  .receipt-box p {
    margin: 3px 0;
  }

  .mode-grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 10px;
  }

  .mode-card {
    border: 1.5px solid var(--border-default);
    border-radius: var(--radius-md);
    background: var(--bg-paper);
    padding: 11px 12px;
    text-align: left;
    display: flex;
    flex-direction: column;
    gap: 6px;
    transition: border-color 0.12s ease, background 0.12s ease;
  }

  .mode-card:hover {
    border-color: var(--accent);
  }

  .mode-card.is-selected {
    border-color: var(--accent);
    background: var(--accent-soft);
  }

  .mode-card-head {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    font-weight: 600;
  }

  .mode-card p {
    margin: 0;
    font-size: 11.5px;
    color: var(--text-secondary);
    line-height: 1.4;
  }

  .target-section,
  .audit-fields {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-size: 12px;
    font-weight: 500;
    color: var(--text-secondary);
  }

  .mono {
    font-family: var(--font-mono);
    font-size: 12px;
  }

  .commit-picker {
    max-height: 165px;
    overflow-y: auto;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    display: flex;
    flex-direction: column;
  }

  .commit-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 10px;
    border: none;
    border-bottom: 1px solid var(--border-subtle);
    background: transparent;
    text-align: left;
    font-size: 12px;
  }

  .commit-row:last-child {
    border-bottom: none;
  }

  .commit-row:hover {
    background: var(--bg-hover);
  }

  .commit-row.is-picked {
    background: var(--accent-soft);
  }

  .commit-row code {
    font-family: var(--font-mono);
    font-size: 11px;
    color: var(--accent);
    flex-shrink: 0;
  }

  .commit-subject {
    flex: 1 1 auto;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-primary);
  }

  .commit-meta {
    font-size: 11px;
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .error-line {
    font-size: 12.5px;
    color: var(--danger);
  }

  .modal-footer {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    padding: 12px 20px;
    border-top: 1px solid var(--border-subtle);
  }
</style>
