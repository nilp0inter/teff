<script lang="ts">
  import { X } from "@lucide/svelte";
  import type { WholeFileChoice } from "../api/hostedTypes";
  import type { SemanticConflictPlan } from "../api/types";
  import type { TeffStore } from "../state/appStore.svelte";
  import { focusDialog } from "../ui/actions";

  let { store }: { store: TeffStore } = $props();
  let wholeChoices = $state<Record<string, WholeFileChoice>>({});
  let bodyChoices = $state<Record<string, "ours" | "theirs">>({});

  const rec = $derived(store.hostedReconciliation);

  const allChosen = $derived.by(() => {
    if (!rec) return false;
    return rec.conflicts.every((c) =>
      c.kind === "semantic" ? !!bodyChoices[c.path] : !!wholeChoices[c.path],
    );
  });

  async function apply(): Promise<void> {
    if (!rec || !allChosen) return;
    const semantic: Record<string, SemanticConflictPlan> = {};
    const whole_file: Record<string, WholeFileChoice> = {};
    for (const c of rec.conflicts) {
      if (c.kind === "semantic") {
        const side = bodyChoices[c.path]!;
        const report = c.conflict_report;
        semantic[c.path] = {
          body: (report?.body ?? []).map((_b, index) => ({
            index,
            choice: side,
          })),
          discussions: (report?.definitions ?? []).map((d) => ({
            discussion_id: d.discussion_id,
            choice: side,
          })),
        };
      } else {
        whole_file[c.path] = wholeChoices[c.path]!;
      }
    }
    await store.applyHostedReconciliation({ semantic, whole_file });
  }
</script>

{#if store.hostedConflictModalOpen && rec}
  <div class="backdrop">
    <div class="dialog" role="dialog" aria-modal="true" aria-label="Reconcile Draft Conflicts" use:focusDialog>
      <header>
        <strong>Reconcile Draft Conflicts</strong>
        <button type="button" class="icon-btn" aria-label="Close" onclick={() => (store.hostedConflictModalOpen = false)}>
          <X size={16} />
        </button>
      </header>

      <div class="body">
        <p class="hint">
          Remote head <code>{rec.remote_head_oid.slice(0, 7)}</code> conflicts with your local draft (rev {rec.expected_draft_revision}). Choose a resolution for every file below.
        </p>

        {#each rec.conflicts as conflict (conflict.path)}
          <div class="conflict-card">
            <div class="title">
              <code>{conflict.path}</code>
              <span class="badge">{conflict.kind.replace("_", " / ")}</span>
            </div>
            {#if conflict.kind === "semantic"}
              <div class="choices">
                <label><input type="radio" name={`sem-${conflict.path}`} value="ours" bind:group={bodyChoices[conflict.path]} /> Keep my browser draft</label>
                <label><input type="radio" name={`sem-${conflict.path}`} value="theirs" bind:group={bodyChoices[conflict.path]} /> Take GitHub version</label>
              </div>
            {:else}
              <div class="choices">
                <label><input type="radio" name={`wf-${conflict.path}`} value="ours" bind:group={wholeChoices[conflict.path]} /> Keep mine (ours)</label>
                <label><input type="radio" name={`wf-${conflict.path}`} value="theirs" bind:group={wholeChoices[conflict.path]} /> Take GitHub (theirs)</label>
              </div>
            {/if}
          </div>
        {/each}

        <div class="footer-actions">
          <button type="button" class="btn" onclick={() => (store.hostedConflictModalOpen = false)}>Cancel</button>
          <button type="button" class="btn btn-primary" disabled={!allChosen || store.busy} onclick={() => void apply()}>
            Apply Reconciliation
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}

<style>
  .backdrop { position: fixed; inset: 0; background: rgb(0 0 0 / 35%); display: grid; place-items: center; z-index: 96; }
  .dialog { width: min(560px, 94vw); max-height: 88vh; display: flex; flex-direction: column; background: var(--bg-elevated); border: 1px solid var(--border-default); border-radius: var(--radius-md); box-shadow: var(--shadow-lg); }
  header { display: flex; align-items: center; justify-content: space-between; padding: 14px 18px; border-bottom: 1px solid var(--border-subtle); }
  .body { padding: 16px 18px; overflow: auto; display: flex; flex-direction: column; gap: 12px; }
  .hint { margin: 0; font-size: 12.5px; color: var(--text-muted); }
  .conflict-card { border: 1px solid var(--border-subtle); border-radius: var(--radius-sm); padding: 10px; display: flex; flex-direction: column; gap: 8px; }
  .title { display: flex; align-items: center; justify-content: space-between; gap: 8px; font-size: 12.5px; }
  .badge { font-size: 11px; padding: 2px 6px; border-radius: 4px; background: var(--warn-soft); color: var(--warn); }
  .choices { display: flex; gap: 16px; font-size: 12.5px; }
  .choices label { display: inline-flex; align-items: center; gap: 6px; }
  .footer-actions { display: flex; justify-content: flex-end; gap: 8px; }
  .icon-btn { background: transparent; border: none; color: var(--text-muted); cursor: pointer; padding: 4px; display: inline-flex; }
</style>
