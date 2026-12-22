<script lang="ts">
  import { X, LogOut, Unlink, Trash2, Download, ShieldAlert } from "@lucide/svelte";
  import type { TeffStore } from "../state/appStore.svelte";
  import { focusDialog } from "../ui/actions";

  let { store }: { store: TeffStore } = $props();
  let confirmDisconnect = $state(false);
  let confirmForget = $state(false);
  let working = $state(false);

  async function doSignOut(): Promise<void> {
    working = true;
    try {
      if (await store.logoutHosted()) store.hostedAccountModalOpen = false;
    } finally {
      working = false;
    }
  }

  async function doDisconnect(): Promise<void> {
    if (!confirmDisconnect) return;
    working = true;
    try {
      if (await store.disconnectHosted()) {
        confirmDisconnect = false;
        store.hostedAccountModalOpen = false;
      }
    } finally {
      working = false;
    }
  }

  async function doForget(): Promise<void> {
    if (!confirmForget) return;
    working = true;
    try {
      if (await store.forgetHostedLocalData()) {
        confirmForget = false;
        store.hostedAccountModalOpen = false;
      }
    } finally {
      working = false;
    }
  }
</script>

{#if store.hostedAccountModalOpen && store.isHosted}
  <div class="backdrop">
    <div class="dialog" role="dialog" aria-modal="true" aria-label="GitHub Account & Browser Data" use:focusDialog>
      <header>
        <strong>Account & Browser Data</strong>
        <button type="button" class="icon-btn" aria-label="Close" onclick={() => (store.hostedAccountModalOpen = false)}>
          <X size={16} />
        </button>
      </header>

      <div class="body">
        {#if store.hostedOffline}
          <div class="notice warn">Offline mode. Sign-in, GitHub downloads, and publication require connectivity.</div>
        {/if}

        <section>
          <h3>GitHub Session</h3>
          {#if store.hostedUser}
            <p class="muted">Signed in as <strong>@{store.hostedUser.login}</strong> ({store.hostedUser.actor}).</p>
            <div class="actions">
              <button type="button" class="btn" disabled={working} onclick={() => void doSignOut()}>
                <LogOut size={14} /> Sign out (this browser)
              </button>
            </div>
            <p class="hint">Sign out removes only this browser's session cookies. Local drafts stay saved. GitHub authorization remains active.</p>
          {:else}
            <p class="muted">Not signed in to GitHub.</p>
            <button type="button" class="btn btn-primary" disabled={store.hostedOffline} onclick={() => void store.hostedBackend?.startLogin()}>
              Sign in with GitHub
            </button>
          {/if}
        </section>

        {#if store.hostedUser}
          <section>
            <h3>Disconnect GitHub (All Devices)</h3>
            <label class="checkbox-row">
              <input type="checkbox" bind:checked={confirmDisconnect} />
              <span>I understand this revokes the Teff GitHub App authorization across all devices.</span>
            </label>
            <div class="actions">
              <button type="button" class="btn btn-danger" disabled={!confirmDisconnect || working || store.hostedOffline} onclick={() => void doDisconnect()}>
                <Unlink size={14} /> Disconnect GitHub
              </button>
            </div>
          </section>
        {/if}

        <section>
          <h3>Browser Storage</h3>
          <p class="hint">
            {#if !store.hostedPersistence.supported}
              <ShieldAlert size={13} /> Browser does not expose persistent-storage status. Eviction is possible; export drafts regularly.
            {:else if store.hostedPersistence.persisted}
              Persistent storage granted. Export backups for device loss or manual clearing protection.
            {:else}
              <ShieldAlert size={13} /> Best-effort storage (eviction risk). Export drafts regularly.
            {/if}
          </p>
          {#if store.hostedWorkspace}
            <div class="actions">
              <button type="button" class="btn" onclick={() => void store.exportHostedWorkspace()}>
                <Download size={14} /> Export active workspace
              </button>
              <button type="button" class="btn" disabled={!store.documentPath} onclick={() => void store.downloadRawCurrentDocument()}>
                <Download size={14} /> Download raw Markdown
              </button>
            </div>
          {/if}
          <label class="checkbox-row danger-row">
            <input type="checkbox" bind:checked={confirmForget} />
            <span>Delete all local drafts, journals, and pending publications for this account in this browser.</span>
          </label>
          <div class="actions">
            <button type="button" class="btn btn-danger" disabled={!confirmForget || working} onclick={() => void doForget()}>
              <Trash2 size={14} /> Forget local data
            </button>
          </div>
          <p class="hint">Does not delete GitHub repositories or revoke GitHub credentials.</p>
        </section>
      </div>
    </div>
  </div>
{/if}

<style>
  .backdrop { position: fixed; inset: 0; background: rgb(0 0 0 / 35%); display: grid; place-items: center; z-index: 95; }
  .dialog { width: min(500px, 94vw); max-height: 90vh; display: flex; flex-direction: column; background: var(--bg-elevated); border: 1px solid var(--border-default); border-radius: var(--radius-md); box-shadow: var(--shadow-lg); }
  header { display: flex; align-items: center; justify-content: space-between; padding: 14px 18px; border-bottom: 1px solid var(--border-subtle); }
  .body { padding: 16px 18px; overflow: auto; display: flex; flex-direction: column; gap: 18px; }
  section { display: flex; flex-direction: column; gap: 8px; }
  h3 { margin: 0; font-size: 13px; text-transform: uppercase; letter-spacing: 0.04em; color: var(--text-muted); }
  .muted { margin: 0; font-size: 13px; color: var(--text-primary); }
  .hint { margin: 0; font-size: 12px; color: var(--text-muted); display: flex; align-items: center; gap: 5px; }
  .notice { padding: 8px 10px; border-radius: var(--radius-sm); font-size: 12.5px; }
  .notice.warn { background: var(--warn-soft); color: var(--warn); border: 1px solid var(--warn-border); }
  .actions { display: flex; gap: 8px; flex-wrap: wrap; }
  .checkbox-row { display: flex; align-items: flex-start; gap: 8px; font-size: 12.5px; color: var(--text-primary); }
  .danger-row { color: var(--danger); }
  .btn-danger { border-color: var(--danger-border); color: var(--danger); background: var(--danger-soft); }
  .icon-btn { background: transparent; border: none; color: var(--text-muted); cursor: pointer; padding: 4px; display: inline-flex; }
</style>
