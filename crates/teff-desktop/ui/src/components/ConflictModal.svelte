<script lang="ts">
  import { CheckCircle2, FileWarning, GitMerge, X } from "@lucide/svelte";
  import type {
    MergeBodyChoice,
    MergeDiscussionChoice,
  } from "../api/types";
  import type { TeffStore } from "../state/appStore.svelte";
  import { focusDialog } from "../ui/actions";
  import { shortId } from "../ui/format";
  import {
    bodyChoiceKey,
    buildSemanticPlans,
    conflictKindDescription,
    discussionChoiceKey,
    discussionConflictGroups,
    emptySemanticSelections,
    plansComplete,
    type SemanticChoiceSelections,
  } from "../ui/semanticPlan";

  interface Props {
    store: TeffStore;
  }

  let { store }: Props = $props();

  let selections = $state<SemanticChoiceSelections>(emptySemanticSelections());
  let activeDocIndex = $state(0);

  const pending = $derived(store.pendingSemanticConflict);
  const documents = $derived(pending?.view.conflict_report?.documents ?? []);
  const activeDoc = $derived(documents[activeDocIndex] ?? documents[0] ?? null);

  const progress = $derived.by(() => {
    let total = 0;
    let resolved = 0;
    for (const doc of documents) {
      for (let i = 0; i < doc.body.length; i += 1) {
        total += 1;
        if (selections.body.has(bodyChoiceKey(doc.path, i))) resolved += 1;
      }
      for (const group of discussionConflictGroups(doc)) {
        total += 1;
        if (
          selections.discussions.has(
            discussionChoiceKey(doc.path, group.discussionId),
          )
        ) {
          resolved += 1;
        }
      }
    }
    return { total, resolved };
  });

  const canComplete = $derived(
    pending !== null && !store.busy && plansComplete(pending.view, selections),
  );

  function pickBody(path: string, index: number, choice: MergeBodyChoice): void {
    const nextBody = new Map(selections.body);
    nextBody.set(bodyChoiceKey(path, index), choice);
    selections = { body: nextBody, discussions: selections.discussions };
  }

  function pickDiscussion(
    path: string,
    discussionId: string,
    choice: MergeDiscussionChoice,
  ): void {
    const nextDisc = new Map(selections.discussions);
    nextDisc.set(discussionChoiceKey(path, discussionId), choice);
    selections = { body: selections.body, discussions: nextDisc };
  }

  async function completeMerge(): Promise<void> {
    if (pending === null) return;
    const plans = buildSemanticPlans(pending.view, selections);
    if (plans === null) return;
    const ok = await store.resolveSemanticConflicts(plans);
    if (ok) {
      selections = emptySemanticSelections();
    }
  }
</script>

{#if pending !== null}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="modal-backdrop"
    onclick={() => (store.conflictModalOpen = false)}
  >
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="conflict-modal"
      role="dialog"
      aria-modal="true"
      aria-label="Resolve merge conflicts"
      tabindex="-1"
      use:focusDialog={{ focus: ".choice-card, .doc-tab" }}
      onclick={(event) => event.stopPropagation()}
    >
      <header class="modal-header">
        <div class="modal-title-group">
          <div class="title-icon">
            <GitMerge size={18} />
          </div>
          <div>
            <h2>Resolve Merge Conflicts</h2>
            <p class="subtitle">
              Choose how to combine concurrent changes from
              <code>{shortId(pending.view.ours, 7)}</code> (yours) and
              <code>{shortId(pending.view.theirs, 7)}</code> (theirs).
            </p>
          </div>
        </div>
        <button
          type="button"
          class="icon-btn"
          title="Close (keep worktree unchanged)"
          onclick={() => (store.conflictModalOpen = false)}
        >
          <X size={18} />
        </button>
      </header>

      <div class="modal-body">
        <aside class="doc-list">
          <div class="list-heading">Conflicting documents</div>
          {#each documents as doc, idx (doc.path)}
            {@const totalForDoc =
              doc.body.length + discussionConflictGroups(doc).length}
            {@const resolvedForDoc =
              doc.body.filter((_, i) =>
                selections.body.has(bodyChoiceKey(doc.path, i)),
              ).length +
              discussionConflictGroups(doc).filter((g) =>
                selections.discussions.has(
                  discussionChoiceKey(doc.path, g.discussionId),
                ),
              ).length}
            <button
              type="button"
              class="doc-tab"
              class:is-active={idx === activeDocIndex}
              onclick={() => (activeDocIndex = idx)}
            >
              {#if resolvedForDoc === totalForDoc && totalForDoc > 0}
                <CheckCircle2 size={14} class="done-icon" />
              {:else}
                <FileWarning size={14} class="warn-icon" />
              {/if}
              <span class="doc-tab-path">{doc.path}</span>
              <span class="doc-tab-count">{resolvedForDoc}/{totalForDoc}</span>
            </button>
          {/each}
        </aside>

        <div class="conflict-stage">
          {#if activeDoc !== null}
            {#each activeDoc.body as hunk, index}
              {@const current = selections.body.get(
                bodyChoiceKey(activeDoc.path, index),
              )}
              <section class="conflict-block">
                <div class="block-header">
                  <h3>Document Section #{index + 1}</h3>
                  {#if current}
                    <span class="chosen-chip">Selected: {current}</span>
                  {/if}
                </div>
                <div class="choice-grid">
                  {#each [
                    { id: "ours" as const, title: "Keep Ours (Local)", text: hunk.ours },
                    { id: "theirs" as const, title: "Keep Theirs (Remote)", text: hunk.theirs },
                    { id: "base" as const, title: "Revert to Base", text: hunk.base },
                    { id: "delete" as const, title: "Delete Section", text: "(remove this region)" },
                  ] as option (option.id)}
                    <button
                      type="button"
                      class="choice-card"
                      class:is-chosen={current === option.id}
                      onclick={() => pickBody(activeDoc.path, index, option.id)}
                    >
                      <div class="choice-head">
                        <span class="radio-dot" class:is-checked={current === option.id}></span>
                        <span>{option.title}</span>
                      </div>
                      <pre class="choice-code">{option.text === "" ? "(empty)" : option.text}</pre>
                    </button>
                  {/each}
                </div>
              </section>
            {/each}

            {#each discussionConflictGroups(activeDoc) as group (group.discussionId)}
              {@const current = selections.discussions.get(
                discussionChoiceKey(activeDoc.path, group.discussionId),
              )}
              <section class="conflict-block">
                <div class="block-header">
                  <h3>Discussion {shortId(group.discussionId, 10)}</h3>
                  {#if current}
                    <span class="chosen-chip">Selected: {current}</span>
                  {/if}
                </div>
                {#each group.conflicts as detail}
                  <p class="conflict-desc">{conflictKindDescription(detail.kind)}</p>
                {/each}
                <div class="choice-row">
                  {#each [
                    { id: "ours" as const, label: "Keep Ours" },
                    { id: "theirs" as const, label: "Keep Theirs" },
                    { id: "base" as const, label: "Keep Base" },
                    { id: "delete" as const, label: "Delete Thread" },
                  ] as option (option.id)}
                    <button
                      type="button"
                      class="btn"
                      class:btn-primary={current === option.id}
                      onclick={() =>
                        pickDiscussion(
                          activeDoc.path,
                          group.discussionId,
                          option.id,
                        )}
                    >
                      {option.label}
                    </button>
                  {/each}
                </div>
              </section>
            {/each}
          {/if}
        </div>
      </div>

      <footer class="modal-footer">
        <div class="progress-text">
          {progress.resolved} of {progress.total} conflicts resolved
        </div>
        <div class="footer-actions">
          <button
            type="button"
            class="btn btn-ghost"
            onclick={() => {
              selections = emptySemanticSelections();
              store.pendingSemanticConflict = null;
              store.conflictModalOpen = false;
            }}
          >
            Cancel merge
          </button>
          <button
            type="button"
            class="btn btn-primary"
            disabled={!canComplete}
            onclick={() => void completeMerge()}
          >
            Complete Signed Merge
          </button>
        </div>
      </footer>
    </div>
  </div>
{/if}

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
    padding: 24px;
  }

  .conflict-modal {
    width: min(1120px, 100%);
    height: min(84vh, 820px);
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

  .modal-title-group {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .title-icon {
    width: 36px;
    height: 36px;
    border-radius: var(--radius-md);
    background: var(--warn-soft);
    color: var(--warn);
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

  .modal-body {
    flex: 1 1 auto;
    min-height: 0;
    display: grid;
    grid-template-columns: 240px 1fr;
  }

  .doc-list {
    background: var(--bg-sidebar);
    border-right: 1px solid var(--border-subtle);
    padding: 12px 8px;
    display: flex;
    flex-direction: column;
    gap: 4px;
    overflow-y: auto;
  }

  .list-heading {
    font-size: 11px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-muted);
    padding: 4px 8px 6px;
  }

  .doc-tab {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 7px 8px;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-secondary);
    font-size: 12.5px;
    text-align: left;
  }

  .doc-tab:hover {
    background: var(--bg-hover);
  }

  .doc-tab.is-active {
    background: var(--bg-active);
    color: var(--accent);
    font-weight: 600;
  }

  .doc-tab-path {
    flex: 1 1 auto;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .doc-tab-count {
    font-size: 11px;
    color: var(--text-muted);
  }

  :global(.done-icon) { color: var(--ok); flex-shrink: 0; }
  :global(.warn-icon) { color: var(--warn); flex-shrink: 0; }

  .conflict-stage {
    padding: 18px 22px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 18px;
    background: var(--bg-canvas);
  }

  .conflict-block {
    background: var(--bg-paper);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 14px 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .block-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .block-header h3 {
    margin: 0;
    font-size: 14px;
  }

  .chosen-chip {
    font-size: 11.5px;
    font-weight: 600;
    padding: 2px 8px;
    border-radius: 999px;
    background: var(--accent-soft);
    color: var(--accent);
  }

  .choice-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 10px;
  }

  .choice-card {
    border: 1.5px solid var(--border-default);
    border-radius: var(--radius-md);
    background: var(--bg-paper);
    padding: 10px 12px;
    text-align: left;
    display: flex;
    flex-direction: column;
    gap: 7px;
    transition: border-color 0.12s ease, background 0.12s ease;
  }

  .choice-card:hover {
    border-color: var(--accent);
  }

  .choice-card.is-chosen {
    border-color: var(--accent);
    background: var(--accent-soft);
  }

  .choice-head {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 12.5px;
    font-weight: 600;
  }

  .radio-dot {
    width: 14px;
    height: 14px;
    border-radius: 999px;
    border: 2px solid var(--border-strong);
  }

  .radio-dot.is-checked {
    border-color: var(--accent);
    background: var(--accent);
    box-shadow: inset 0 0 0 2.5px var(--bg-paper);
  }

  .choice-code {
    margin: 0;
    padding: 8px;
    border-radius: var(--radius-sm);
    background: var(--bg-code);
    font-family: var(--font-mono);
    font-size: 12px;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    max-height: 160px;
    overflow-y: auto;
  }

  .conflict-desc {
    margin: 0;
    font-size: 12.5px;
    color: var(--text-secondary);
  }

  .choice-row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .modal-footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 20px;
    border-top: 1px solid var(--border-subtle);
    background: var(--bg-paper);
  }

  .progress-text {
    font-size: 13px;
    font-weight: 500;
    color: var(--text-secondary);
  }

  .footer-actions {
    display: flex;
    gap: 8px;
  }
</style>
