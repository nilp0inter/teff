<script lang="ts">
  import { X, RefreshCw, AlertTriangle, CheckCircle2 } from "@lucide/svelte";
  import type { TeffStore } from "../state/appStore.svelte";
  import { focusDialog } from "../ui/actions";

  let { store }: { store: TeffStore } = $props();
  // PR publication is the default per PLAN A4.
  let strategy = $state<"pr" | "direct">("pr");
  let headline = $state("");
  let body = $state("");
  let prTitle = $state("");
  let prBody = $state("");

  const ws = $derived(store.hostedWorkspace?.workspace ?? null);
  const allowDirectCommits = $derived(
    store.hostedBackend?.bootstrap.allow_direct_commits === true,
  );
  const effectiveStrategy = $derived<"pr" | "direct">(
    allowDirectCommits ? strategy : "pr",
  );
  const headlineValid = $derived(
    headline.trim().length > 0 && !headline.includes("\n") && !headline.includes("\r"),
  );
  const pendingPubs = $derived(
    store.hostedPublications.filter((p) => p.phase === "uncertain" || p.phase === "commit_pending" || p.phase === "committed" || p.phase === "pr_pending"),
  );

  async function submit(): Promise<void> {
    if (!headlineValid) return;
    const chosen = effectiveStrategy;
    const ok = await store.publishHostedWorkspace({
      strategy: chosen,
      headline: headline.trim(),
      body,
      ...(chosen === "pr"
        ? { pr_title: prTitle.trim() || headline.trim(), pr_body: prBody || body }
        : {}),
    });
    if (ok) {
      headline = "";
      body = "";
      prTitle = "";
      prBody = "";
    }
  }
</script>

{#if store.publishModalOpen && store.isHosted && ws}
  <div class="backdrop">
    <div class="dialog" role="dialog" aria-modal="true" aria-label="Publish to GitHub" use:focusDialog>
      <header>
        <strong>Publish to GitHub</strong>
        <button type="button" class="icon-btn" aria-label="Close" onclick={() => (store.publishModalOpen = false)}>
          <X size={16} />
        </button>
      </header>

      <div class="body">
        <div class="meta">
          <strong>{ws.repository_full_name}</strong> · base branch <code>{ws.ref_name}</code>
          {#if ws.pull_request}
            · following PR #{ws.pull_request.number} ({ws.pull_request.state})
          {/if}
        </div>

        {#if store.hostedRemoteChanged}
          <div class="notice warn">
            <AlertTriangle size={14} /> Upstream branch changed.
            <button type="button" class="btn btn-sm" onclick={() => void store.reconcileHosted()}>Reconcile now</button>
          </div>
        {/if}

        {#if pendingPubs.length > 0}
          <section class="pending-box">
            <h3>Pending / Uncertain Publications</h3>
            {#each pendingPubs as pub (pub.publication_id)}
              <div class="pending-row">
                <div>
                  <strong>{pub.phase}</strong> — {pub.headline}
                  {#if pub.commit_oid && !pub.pull_request && pub.strategy === "pr"}
                    <small>Committed ({pub.commit_oid.slice(0, 7)}) without pull request yet.</small>
                  {/if}
                  {#if pub.error_message}<small>{pub.error_message}</small>{/if}
                </div>
                <button type="button" class="btn btn-sm" disabled={store.busy || store.hostedOffline} onclick={() => void store.recoverHostedPublicationItem(pub)}>
                  <RefreshCw size={12} /> Recover
                </button>
              </div>
            {/each}
          </section>
        {/if}

        <section>
          <h3>Changed Paths ({store.hostedChangedPaths.length})</h3>
          {#if store.hostedChangedPaths.length === 0}
            <p class="hint">No local changes pending publication.</p>
          {:else}
            <ul class="paths">
              {#each store.hostedChangedPaths as p (p)}
                <li><code>{p}</code></li>
              {/each}
            </ul>
          {/if}
        </section>

        {#if allowDirectCommits}
          <fieldset class="strategy">
            <legend>Publication Strategy</legend>
            <label>
              <input type="radio" bind:group={strategy} value="pr" />
              <span>Pull request (default)</span>
            </label>
            <label>
              <input type="radio" bind:group={strategy} value="direct" />
              <span>Direct commit to <code>{ws.ref_name}</code></span>
            </label>
          </fieldset>
        {/if}

        <label class="field">
          <span>Commit headline (single line, required)</span>
          <input type="text" bind:value={headline} placeholder="Update docs" />
        </label>

        <label class="field">
          <span>Commit body (optional)</span>
          <textarea rows="2" bind:value={body}></textarea>
        </label>

        {#if effectiveStrategy === "pr" && !ws.pull_request}
          <label class="field">
            <span>PR title (defaults to headline)</span>
            <input type="text" bind:value={prTitle} placeholder={headline || "PR title"} />
          </label>
          <label class="field">
            <span>PR description</span>
            <textarea rows="2" bind:value={prBody}></textarea>
          </label>
        {/if}

        {#if store.lastPublish}
          <div class="notice ok">
            <CheckCircle2 size={14} /> Last acknowledged commit:
            {#if store.lastPublish.url}
              <a href={store.lastPublish.url} target="_blank" rel="noopener noreferrer">{store.lastPublish.oid.slice(0, 7)}</a>
            {:else}
              <code>{store.lastPublish.oid.slice(0, 7)}</code>
            {/if}
          </div>
        {/if}

        <div class="footer-actions">
          <button type="button" class="btn" disabled={store.busy || store.hostedOffline} onclick={() => void store.reconcileHosted()}>
            Check upstream
          </button>
          <button
            type="button"
            class="btn btn-primary"
            disabled={store.busy || store.hostedOffline || !headlineValid || store.hostedChangedPaths.length === 0 || !!ws.busy_publication_id}
            onclick={() => void submit()}
          >
            {strategy === "pr" ? "Publish Pull Request" : "Commit Directly"}
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}

<style>
  .backdrop { position: fixed; inset: 0; background: rgb(0 0 0 / 35%); display: grid; place-items: center; z-index: 95; }
  .dialog { width: min(560px, 94vw); max-height: 90vh; display: flex; flex-direction: column; background: var(--bg-elevated); border: 1px solid var(--border-default); border-radius: var(--radius-md); box-shadow: var(--shadow-lg); }
  header { display: flex; align-items: center; justify-content: space-between; padding: 14px 18px; border-bottom: 1px solid var(--border-subtle); }
  .body { padding: 16px 18px; overflow: auto; display: flex; flex-direction: column; gap: 12px; }
  .meta { font-size: 12.5px; color: var(--text-muted); }
  h3 { margin: 0 0 4px; font-size: 12px; text-transform: uppercase; color: var(--text-muted); }
  .paths { margin: 0; padding-left: 18px; font-size: 12px; max-height: 90px; overflow: auto; }
  .strategy { border: 1px solid var(--border-subtle); border-radius: var(--radius-sm); padding: 8px 12px; display: flex; gap: 16px; font-size: 12.5px; }
  .strategy label { display: inline-flex; align-items: center; gap: 6px; }
  .field { display: flex; flex-direction: column; gap: 4px; font-size: 12.5px; }
  .field input, .field textarea { border: 1px solid var(--border-default); border-radius: var(--radius-sm); padding: 7px 9px; background: var(--bg-paper); color: var(--text-primary); font: inherit; }
  .notice { display: flex; align-items: center; gap: 8px; padding: 8px 10px; border-radius: var(--radius-sm); font-size: 12px; }
  .notice.warn { background: var(--warn-soft); color: var(--warn); border: 1px solid var(--warn-border); }
  .notice.ok { background: var(--ok-soft); color: var(--ok); border: 1px solid var(--ok-border); }
  .pending-box { border: 1px solid var(--warn-border); background: var(--warn-soft); border-radius: var(--radius-sm); padding: 10px; }
  .pending-row { display: flex; justify-content: space-between; align-items: center; gap: 8px; font-size: 12px; }
  .pending-row small { display: block; color: var(--text-muted); }
  .footer-actions { display: flex; justify-content: flex-end; gap: 8px; margin-top: 6px; }
  .hint { margin: 0; font-size: 12px; color: var(--text-muted); }
  .icon-btn { background: transparent; border: none; color: var(--text-muted); cursor: pointer; padding: 4px; display: inline-flex; }
</style>
