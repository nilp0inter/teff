<script lang="ts">
  import {
    FolderOpen,
    Monitor,
    Moon,
    Sun,
    User,
    X,
  } from "@lucide/svelte";
  import type { TeffStore, ThemePreference } from "../state/appStore.svelte";
  import { focusDialog } from "../ui/actions";

  interface Props {
    store: TeffStore;
  }

  let { store }: Props = $props();

  let actorInput = $state("");
  let manualWorkspacePath = $state("");
  let manualDocPath = $state("");
  let initialized = $state(false);

  $effect(() => {
    if (!initialized) {
      actorInput = store.effectiveActor;
      manualWorkspacePath = store.workspace?.root ?? "";
      manualDocPath = store.documentPath;
      initialized = true;
    }
  });

  const themes: Array<{ id: ThemePreference; label: string }> = [
    { id: "system", label: "System" },
    { id: "light", label: "Light" },
    { id: "dark", label: "Dark" },
  ];

  function saveActor(): void {
    const trimmed = actorInput.trim();
    if (trimmed.length > 0) {
      store.setActor(trimmed, true);
      store.pushToast("success", `Author name set to ${trimmed}`, 2200);
    }
  }

  function useGitIdentity(): void {
    if (store.gitIdentity.name) {
      actorInput = store.gitIdentity.name;
      store.setActor(store.gitIdentity.name, false);
      store.pushToast("info", `Using Git name: ${store.gitIdentity.name}`, 2200);
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="modal-backdrop"
  onclick={() => (store.settingsModalOpen = false)}
>
  <div
    class="settings-modal"
    role="dialog"
    aria-modal="true"
    aria-label="Workspace and identity settings"
    tabindex="-1"
    use:focusDialog={{ focus: ".modal-body input" }}
    onclick={(event) => event.stopPropagation()}
  >
    <header class="modal-header">
      <h2>Settings</h2>
      <button
        type="button"
        class="icon-btn"
        aria-label="Close"
        onclick={() => (store.settingsModalOpen = false)}
      >
        <X size={17} />
      </button>
    </header>

    <div class="modal-body">
      <section class="setting-group">
        <div class="group-title">
          <User size={14} />
          <span>Review Identity</span>
        </div>
        <p class="group-copy">
          Shown as the author on comments, replies, and suggestions. Git commit
          signatures remain managed by your local Git configuration.
        </p>
        {#if store.isHosted}
          <p class="git-hint">
            <span>
              Signed in as <strong>{store.effectiveActor}</strong>. Review
              attribution uses your GitHub login.
            </span>
          </p>
        {:else}
          <form
            class="inline-form"
            onsubmit={(event) => {
              event.preventDefault();
              saveActor();
            }}
          >
            <input
              type="text"
              class="input"
              placeholder="Your display name"
              bind:value={actorInput}
            />
            <button type="submit" class="btn btn-primary">Save</button>
          </form>
        {/if}
        {#if !store.isHosted && store.gitIdentity.name}
          <div class="git-hint">
            <span>
              Git config: <strong>{store.gitIdentity.name}</strong>
              {#if store.gitIdentity.email}
                ({store.gitIdentity.email})
              {/if}
            </span>
            <button type="button" class="link-btn" onclick={useGitIdentity}>
              Use Git name
            </button>
          </div>
        {/if}
      </section>

      <section class="setting-group">
        <div class="group-title">
          <span>Appearance</span>
        </div>
        <div class="theme-grid">
          {#each themes as item (item.id)}
            <button
              type="button"
              class="theme-card"
              class:is-active={store.theme === item.id}
              onclick={() => store.applyTheme(item.id)}
            >
              {#if item.id === "system"}
                <Monitor size={15} />
              {:else if item.id === "light"}
                <Sun size={15} />
              {:else}
                <Moon size={15} />
              {/if}
              <span>{item.label}</span>
            </button>
          {/each}
        </div>
      </section>

      <section class="setting-group">
        <div class="group-title">
          <FolderOpen size={14} />
          <span>Open Folder or Path</span>
        </div>
        <div class="inline-form">
          <input
            type="text"
            class="input mono"
            placeholder="/path/to/project-repo"
            bind:value={manualWorkspacePath}
          />
          <button
            type="button"
            class="btn"
            onclick={async () => {
              const ok = await store.loadWorkspace(manualWorkspacePath, true);
              if (ok) store.settingsModalOpen = false;
            }}
          >
            Open folder
          </button>
        </div>
        <div class="inline-form">
          <input
            type="text"
            class="input mono"
            placeholder="/path/to/document.md"
            bind:value={manualDocPath}
          />
          <button
            type="button"
            class="btn"
            onclick={async () => {
              const ok = await store.openDocument(manualDocPath);
              if (ok) store.settingsModalOpen = false;
            }}
          >
            Open file
          </button>
        </div>
      </section>
    </div>
  </div>
</div>

<style>
  .modal-backdrop {
    position: fixed;
    inset: 0;
    z-index: 95;
    background: var(--bg-backdrop);
    backdrop-filter: blur(3px);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 20px;
  }

  .settings-modal {
    width: min(520px, 100%);
    background: var(--bg-paper);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-lg);
    overflow: hidden;
  }

  .modal-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 14px 18px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .modal-header h2 {
    margin: 0;
    font-size: 16px;
  }

  .modal-body {
    padding: 16px 18px 22px;
    display: flex;
    flex-direction: column;
    gap: 20px;
  }

  .setting-group {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .group-title {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    font-weight: 600;
  }

  .group-copy {
    margin: 0;
    font-size: 12px;
    color: var(--text-muted);
    line-height: 1.45;
  }

  .inline-form {
    display: flex;
    gap: 8px;
  }

  .mono {
    font-family: var(--font-mono);
    font-size: 12px;
  }

  .git-hint {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12px;
    color: var(--text-secondary);
  }

  .link-btn {
    border: none;
    background: transparent;
    color: var(--accent);
    font-size: 12px;
    font-weight: 600;
    padding: 0;
  }

  .link-btn:hover {
    text-decoration: underline;
  }

  .theme-grid {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 8px;
  }

  .theme-card {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 9px 12px;
    border-radius: var(--radius-md);
    border: 1.5px solid var(--border-default);
    background: var(--bg-paper);
    font-size: 13px;
    font-weight: 500;
  }

  .theme-card:hover {
    border-color: var(--accent);
  }

  .theme-card.is-active {
    border-color: var(--accent);
    background: var(--accent-soft);
    color: var(--accent);
    font-weight: 600;
  }
</style>
