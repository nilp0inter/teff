<script lang="ts">
  import { X, Upload, GitBranch, FolderGit2, Search } from "@lucide/svelte";
  import type { HostedBranch, HostedRepository, WorkspaceExportBundle } from "../api/hostedTypes";
  import type { TeffStore } from "../state/appStore.svelte";
  import { focusDialog, focusOnMount } from "../ui/actions";

  let { store }: { store: TeffStore } = $props();
  let loading = $state(false);
  let error = $state<string | null>(null);
  let searchQuery = $state("");
  let repos = $state<
    {
      node_id: string;
      name: string;
      full_name: string;
      owner: { login: string };
      default_branch: string;
      archived: boolean;
      disabled: boolean;
    }[]
  >([]);
  let selectedRepo = $state<HostedRepository | null>(null);
  let branches = $state<HostedBranch[]>([]);
  let selectedBranch = $state<string>("");
  let loadedOnce = $state(false);

  const normalizedQuery = $derived(searchQuery.trim().toLowerCase());
  const filteredRepos = $derived.by(() => {
    if (!normalizedQuery) return repos;
    return repos.filter((r) => r.full_name.toLowerCase().includes(normalizedQuery));
  });
  const directLookupPair = $derived.by(() => {
    const trimmed = searchQuery.trim();
    const match = /^([^/\s]+)\/([^/\s]+)$/.exec(trimmed);
    return match ? { owner: match[1]!, name: match[2]! } : null;
  });

  async function loadInstalledRepos(): Promise<void> {
    const hb = store.hostedBackend;
    if (!hb || !store.hostedUser || store.hostedOffline) return;
    loading = true;
    error = null;
    try {
      const installations = await hb.listInstallations();
      const byId = new Map<string, (typeof repos)[number]>();
      for (const inst of installations) {
        const list = await hb.listInstallationRepos(inst.id);
        for (const repo of list) {
          byId.set(repo.node_id, repo);
        }
      }
      repos = [...byId.values()].sort((a, b) =>
        a.full_name.localeCompare(b.full_name, undefined, { sensitivity: "base" }),
      );
      loadedOnce = true;
    } catch (err) {
      error = err instanceof Error ? err.message : "Could not load repositories";
    } finally {
      loading = false;
    }
  }

  async function chooseRepo(owner: string, name: string): Promise<void> {
    const hb = store.hostedBackend;
    if (!hb) return;
    loading = true;
    error = null;
    try {
      const meta = await hb.getRepository({ owner, name });
      selectedRepo = meta;
      if (meta.is_empty) {
        branches = [];
        selectedBranch = "";
        return;
      }
      const res = await hb.listBranches(meta.repository_id);
      branches = res.branches;
      selectedBranch = meta.default_branch ?? res.branches[0]?.name ?? "";
    } catch (err) {
      error = err instanceof Error ? err.message : "Could not inspect repository";
    } finally {
      loading = false;
    }
  }

  async function openNewDraft(): Promise<void> {
    if (!selectedRepo) return;
    const branch = branches.find((b) => b.name === selectedBranch);
    if (!branch) return;
    loading = true;
    try {
      const ok = await store.createAndSelectHostedWorkspace(selectedRepo, branch);
      if (ok) store.hostedRepoModalOpen = false;
    } finally {
      loading = false;
    }
  }

  async function handleImport(event: Event): Promise<void> {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    try {
      const parsed = JSON.parse(await file.text()) as WorkspaceExportBundle;
      if (await store.importHostedWorkspace(parsed)) {
        store.hostedRepoModalOpen = false;
      }
    } catch (err) {
      error = err instanceof Error ? err.message : "Invalid export bundle";
    } finally {
      input.value = "";
    }
  }

  $effect(() => {
    if (store.hostedRepoModalOpen && !loadedOnce && !store.hostedOffline && store.hostedUser) {
      void loadInstalledRepos();
    }
  });
</script>

{#if store.hostedRepoModalOpen && store.isHosted}
  <div class="backdrop">
    <div class="dialog" role="dialog" aria-modal="true" aria-label="Repositories & Local Drafts" use:focusDialog>
      <header>
        <strong>Repositories & Browser Drafts</strong>
        <button type="button" class="icon-btn" aria-label="Close" onclick={() => (store.hostedRepoModalOpen = false)}>
          <X size={16} />
        </button>
      </header>

      <div class="body">
        {#if store.hostedWorkspaces.length > 0}
          <section>
            <h3>Existing Local Drafts</h3>
            <ul class="list">
              {#each store.hostedWorkspaces as ws (ws.workspace_id)}
                <li>
                  <button
                    type="button"
                    class="row-btn"
                    onclick={async () => {
                      await store.selectHostedWorkspace(ws);
                      store.hostedRepoModalOpen = false;
                    }}
                  >
                    <FolderGit2 size={14} />
                    <span>
                      <strong>{ws.repository_full_name}</strong>
                      <small>
                        <GitBranch size={11} /> {ws.ref_name}
                        · rev {ws.draft_revision}
                        {#if ws.imported_from_other_owner} · imported copy{/if}
                        {#if ws.busy_publication_id} · publication pending{/if}
                      </small>
                    </span>
                  </button>
                </li>
              {/each}
            </ul>
          </section>
        {/if}

        <section>
          <h3>New Draft from GitHub</h3>
          {#if store.hostedOffline}
            <p class="hint">Offline mode: open an existing local draft or import a bundle.</p>
          {:else if !store.hostedUser}
            <p class="hint">Sign in with GitHub to browse installed repositories.</p>
          {:else if loading && repos.length === 0}
            <p class="hint">Loading accessible repositories...</p>
          {:else if repos.length === 0}
            <p class="hint">
              No repositories installed yet.
              <a href={store.hostedBackend?.bootstrap.github_install_url} target="_blank" rel="noopener noreferrer">Install the GitHub App</a>.
            </p>
          {:else}
            <div class="search-row">
              <Search size={14} />
              <input
                type="search"
                bind:value={searchQuery}
                placeholder="Filter repositories or enter owner/repo..."
                aria-label="Search repositories"
                use:focusOnMount
              />
              <span class="count">
                {normalizedQuery ? `${filteredRepos.length} of ${repos.length}` : `${repos.length}`}
              </span>
            </div>

            {#if filteredRepos.length > 0}
              <ul class="list">
                {#each filteredRepos as r (r.node_id)}
                  <li>
                    <button
                      type="button"
                      class="row-btn"
                      class:selected={selectedRepo?.repository_id === r.node_id}
                      onclick={() => void chooseRepo(r.owner.login, r.name)}
                    >
                      <strong>{r.full_name}</strong>
                      {#if r.archived}<small>archived</small>{/if}
                      {#if r.disabled}<small>disabled</small>{/if}
                    </button>
                  </li>
                {/each}
              </ul>
            {:else}
              <p class="hint">No loaded repositories match "{searchQuery}".</p>
            {/if}

            {#if directLookupPair && !filteredRepos.some((r) => r.full_name.toLowerCase() === normalizedQuery)}
              <button
                type="button"
                class="btn"
                disabled={loading}
                onclick={() => void chooseRepo(directLookupPair.owner, directLookupPair.name)}
              >
                Open {directLookupPair.owner}/{directLookupPair.name}
              </button>
            {/if}
          {/if}

          {#if selectedRepo}
            <div class="branch-box">
              {#if selectedRepo.is_empty}
                <p class="warn">This repository is empty. Initialize it on GitHub with an initial commit first.</p>
              {:else}
                {#if !selectedRepo.can_push}
                  <p class="warn">Read-only access ({selectedRepo.viewer_permission}). You can edit locally and export, but not publish.</p>
                {/if}
                <label>
                  <span>Branch</span>
                  <select bind:value={selectedBranch}>
                    {#each branches as b (b.ref_id)}
                      <option value={b.name}>{b.name}</option>
                    {/each}
                  </select>
                </label>
                <button type="button" class="btn btn-primary" disabled={!selectedBranch || loading} onclick={() => void openNewDraft()}>
                  Start new draft
                </button>
              {/if}
            </div>
          {/if}
        </section>

        <section>
          <h3>Import Local Export</h3>
          <label class="btn import-btn">
            <Upload size={14} /> Import workspace JSON
            <input type="file" accept="application/json,.json" hidden onchange={(e) => void handleImport(e)} />
          </label>
        </section>

        {#if error}
          <p class="error">{error}</p>
        {/if}
      </div>
    </div>
  </div>
{/if}

<style>
  .backdrop { position: fixed; inset: 0; background: rgb(0 0 0 / 35%); display: grid; place-items: center; z-index: 95; }
  .dialog { width: min(560px, 94vw); max-height: 88vh; display: flex; flex-direction: column; background: var(--bg-elevated); border: 1px solid var(--border-default); border-radius: var(--radius-md); box-shadow: var(--shadow-lg); }
  header { display: flex; align-items: center; justify-content: space-between; padding: 14px 18px; border-bottom: 1px solid var(--border-subtle); }
  .body { padding: 16px 18px; overflow: auto; display: flex; flex-direction: column; gap: 16px; }
  section { display: flex; flex-direction: column; gap: 8px; }
  h3 { margin: 0; font-size: 12px; text-transform: uppercase; letter-spacing: 0.04em; color: var(--text-muted); }
  .search-row { display: flex; align-items: center; gap: 8px; padding: 6px 10px; border: 1px solid var(--border-default); border-radius: var(--radius-sm); background: var(--bg-paper); color: var(--text-muted); }
  .search-row input { flex: 1 1 auto; border: none; background: transparent; color: var(--text-primary); font: inherit; font-size: 13px; outline: none; }
  .count { font-size: 11.5px; color: var(--text-muted); white-space: nowrap; }
  .list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; max-height: 220px; overflow: auto; }
  .row-btn { width: 100%; text-align: left; display: flex; align-items: center; gap: 8px; padding: 8px 10px; border: 1px solid var(--border-subtle); border-radius: var(--radius-sm); background: var(--bg-paper); color: var(--text-primary); cursor: pointer; }
  .row-btn.selected { border-color: var(--accent); background: var(--accent-soft); }
  .row-btn small { display: inline-flex; align-items: center; gap: 4px; color: var(--text-muted); margin-left: 6px; font-size: 11.5px; }
  .branch-box { display: flex; flex-direction: column; gap: 8px; padding: 10px; border: 1px solid var(--border-subtle); border-radius: var(--radius-sm); background: var(--bg-canvas); }
  .branch-box label { display: flex; flex-direction: column; gap: 4px; font-size: 12.5px; }
  .import-btn { display: inline-flex; align-items: center; gap: 6px; width: fit-content; cursor: pointer; }
  .hint { margin: 0; font-size: 12.5px; color: var(--text-muted); }
  .warn { margin: 0; font-size: 12.5px; color: var(--warn); }
  .error { margin: 0; font-size: 12.5px; color: var(--danger); }
  .icon-btn { background: transparent; border: none; color: var(--text-muted); cursor: pointer; padding: 4px; display: inline-flex; }
</style>
