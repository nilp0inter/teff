<script lang="ts">
  import {
    Bold,
    CheckSquare,
    Code,
    FileCode2,
    FileText,
    Italic,
    Link2,
    List,
    ListOrdered,
    MessageSquarePlus,
    Minus,
    Quote,
    Redo2,
    Search,
    ShieldCheck,
    SquareCode,
    Strikethrough,
    Table,
    Trash2,
    Undo2,
    Unlink,
  } from "@lucide/svelte";
  import type { TeffStore } from "../state/appStore.svelte";
  import { focusOnMount } from "../ui/actions";

  interface Props {
    store: TeffStore;
  }

  let { store }: Props = $props();

  let linkUrl = $state("");
  let linkPopoverHost = $state<HTMLDivElement | null>(null);

  const fmt = $derived(store.formatState);
  const canUndoRedo = $derived(
    store.view !== null &&
      !store.view.ambiguous &&
      store.interactionMode !== "viewing",
  );
  const canFormat = $derived(
    store.view !== null &&
      !store.view.ambiguous &&
      store.surfaceMode === "rendered" &&
      store.interactionMode !== "viewing",
  );

  $effect(() => {
    if (store.linkPopoverOpen) {
      linkUrl = fmt.linkHref ?? "";
      const handleOutside = (event: MouseEvent): void => {
        if (
          linkPopoverHost !== null &&
          event.target instanceof Node &&
          !linkPopoverHost.contains(event.target)
        ) {
          store.linkPopoverOpen = false;
        }
      };
      window.addEventListener("mousedown", handleOutside);
      return () => window.removeEventListener("mousedown", handleOutside);
    }
    return undefined;
  });

  const currentBlockValue = $derived.by(() => {
    if (fmt.blockType === "heading" && fmt.headingLevel !== null) {
      return `h${fmt.headingLevel}`;
    }
    if (fmt.blockType === "code_block") return "code";
    return "p";
  });

  function runAndFocus(action: () => void): void {
    action();
    store.getEditor()?.focus();
  }

  function handleBlockChange(value: string): void {
    const editor = store.getEditor();
    if (!editor) return;
    if (value === "p") {
      editor.setBlock("paragraph");
    } else if (value === "code") {
      editor.setBlock("code_block", { params: "" });
    } else if (value.startsWith("h")) {
      const level = Number(value.slice(1));
      editor.setBlock("heading", { level });
    }
    editor.focus();
  }

  function openLinkPopover(): void {
    linkUrl = fmt.linkHref ?? "";
    store.linkPopoverOpen = !store.linkPopoverOpen;
  }

  function applyLink(): void {
    store.getEditor()?.setLink(linkUrl);
    store.getEditor()?.focus();
    store.linkPopoverOpen = false;
  }

  function removeLink(): void {
    store.getEditor()?.setLink(null);
    store.getEditor()?.focus();
    store.linkPopoverOpen = false;
  }
</script>

<div class="format-bar" role="toolbar" aria-label="Document formatting">
  <div class="bar-group">
    <button
      type="button"
      class="icon-btn"
      title="Undo (Mod+Z)"
      data-history-command
      disabled={!canUndoRedo}
      onclick={() => runAndFocus(() => store.getEditor()?.undo())}
    >
      <Undo2 size={15} />
    </button>
    <button
      type="button"
      class="icon-btn"
      title="Redo (Mod+Shift+Z)"
      data-history-command
      disabled={!canUndoRedo}
      onclick={() => runAndFocus(() => store.getEditor()?.redo())}
    >
      <Redo2 size={15} />
    </button>
  </div>

  <span class="sep"></span>

  <div class="bar-group">
    <select
      class="block-select"
      aria-label="Text style"
      disabled={!canFormat}
      value={currentBlockValue}
      onchange={(event) =>
        handleBlockChange((event.currentTarget as HTMLSelectElement).value)}
    >
      <option value="p">Normal text</option>
      <option value="h1">Heading 1</option>
      <option value="h2">Heading 2</option>
      <option value="h3">Heading 3</option>
      <option value="h4">Heading 4</option>
      <option value="code">Code block</option>
    </select>
  </div>

  <span class="sep"></span>

  <div class="bar-group">
    <button
      type="button"
      class="icon-btn"
      class:is-active={fmt.strong}
      title="Bold (Mod+B)"
      disabled={!canFormat}
      onclick={() => runAndFocus(() => store.getEditor()?.toggleMark("strong"))}
    >
      <Bold size={15} />
    </button>
    <button
      type="button"
      class="icon-btn"
      class:is-active={fmt.em}
      title="Italic (Mod+I)"
      disabled={!canFormat}
      onclick={() => runAndFocus(() => store.getEditor()?.toggleMark("em"))}
    >
      <Italic size={15} />
    </button>
    <button
      type="button"
      class="icon-btn"
      class:is-active={fmt.strikethrough}
      title="Strikethrough (Mod+Shift+S)"
      disabled={!canFormat}
      onclick={() =>
        runAndFocus(() => store.getEditor()?.toggleMark("strikethrough"))}
    >
      <Strikethrough size={15} />
    </button>
    <button
      type="button"
      class="icon-btn"
      class:is-active={fmt.code}
      title="Inline code (Mod+E)"
      disabled={!canFormat}
      onclick={() => runAndFocus(() => store.getEditor()?.toggleMark("code"))}
    >
      <Code size={15} />
    </button>

    <div class="popover-anchor" bind:this={linkPopoverHost}>
      <button
        type="button"
        class="icon-btn"
        class:is-active={fmt.linkHref !== null || store.linkPopoverOpen}
        title="Insert or edit link (Mod+K)"
        disabled={!canFormat}
        onclick={openLinkPopover}
      >
        <Link2 size={15} />
      </button>

      {#if store.linkPopoverOpen}
        <form
          class="link-popover"
          onsubmit={(event) => {
            event.preventDefault();
            applyLink();
          }}
        >
          <input
            type="text"
            class="input"
            use:focusOnMount
            placeholder="https://example.com"
            bind:value={linkUrl}
            onkeydown={(event) => {
              if (event.key === "Escape") {
                event.preventDefault();
                event.stopPropagation();
                store.linkPopoverOpen = false;
                store.getEditor()?.focus();
              }
            }}
          />
          <button type="submit" class="btn btn-primary btn-sm">Apply</button>
          {#if fmt.linkHref !== null}
            <button
              type="button"
              class="icon-btn"
              title="Remove link"
              onclick={removeLink}
            >
              <Unlink size={14} />
            </button>
          {/if}
        </form>
      {/if}
    </div>
  </div>

  <span class="sep"></span>

  <div class="bar-group">
    <button
      type="button"
      class="icon-btn"
      class:is-active={fmt.bulletList}
      title="Bullet list"
      disabled={!canFormat}
      onclick={() =>
        runAndFocus(() => store.getEditor()?.toggleList("bullet_list"))}
    >
      <List size={15} />
    </button>
    <button
      type="button"
      class="icon-btn"
      class:is-active={fmt.orderedList}
      title="Numbered list"
      disabled={!canFormat}
      onclick={() =>
        runAndFocus(() => store.getEditor()?.toggleList("ordered_list"))}
    >
      <ListOrdered size={15} />
    </button>
    <button
      type="button"
      class="icon-btn"
      class:is-active={fmt.taskList}
      title="Task checklist"
      disabled={!canFormat}
      onclick={() => runAndFocus(() => store.getEditor()?.toggleTaskList())}
    >
      <CheckSquare size={15} />
    </button>
    <button
      type="button"
      class="icon-btn"
      class:is-active={fmt.blockquote}
      title="Quote"
      disabled={!canFormat}
      onclick={() => runAndFocus(() => store.getEditor()?.toggleBlockquote())}
    >
      <Quote size={15} />
    </button>
    <button
      type="button"
      class="icon-btn"
      class:is-active={fmt.blockType === "code_block"}
      title="Code block"
      disabled={!canFormat}
      onclick={() =>
        runAndFocus(() =>
          store.getEditor()?.setBlock("code_block", { params: "" }),
        )}
    >
      <SquareCode size={15} />
    </button>
    <button
      type="button"
      class="icon-btn"
      title="Insert table"
      disabled={!canFormat}
      onclick={() => runAndFocus(() => store.getEditor()?.insertTable(3, 3))}
    >
      <Table size={15} />
    </button>
    <button
      type="button"
      class="icon-btn"
      title="Horizontal divider"
      disabled={!canFormat}
      onclick={() =>
        runAndFocus(() => store.getEditor()?.insertHorizontalRule())}
    >
      <Minus size={15} />
    </button>
  </div>

  {#if fmt.blockType === "code_block" && canFormat}
    <span class="sep"></span>
    <input
      type="text"
      class="lang-input"
      placeholder="language (e.g. rust)"
      aria-label="Code block language"
      value={fmt.codeLanguage}
      onchange={(event) =>
        store
          .getEditor()
          ?.setCodeBlockLanguage(
            (event.currentTarget as HTMLInputElement).value,
          )}
    />
  {/if}

  {#if fmt.inTable && canFormat}
    <span class="sep"></span>
    <div class="bar-group table-tools">
      <button
        type="button"
        class="btn btn-ghost btn-sm"
        onclick={() => runAndFocus(() => store.getEditor()?.tableAction("addRow"))}
      >
        +Row
      </button>
      <button
        type="button"
        class="btn btn-ghost btn-sm"
        onclick={() =>
          runAndFocus(() => store.getEditor()?.tableAction("addColumn"))}
      >
        +Col
      </button>
      <button
        type="button"
        class="btn btn-ghost btn-sm"
        onclick={() =>
          runAndFocus(() => store.getEditor()?.tableAction("deleteRow"))}
      >
        -Row
      </button>
      <button
        type="button"
        class="btn btn-ghost btn-sm"
        onclick={() =>
          runAndFocus(() => store.getEditor()?.tableAction("deleteColumn"))}
      >
        -Col
      </button>
      <button
        type="button"
        class="icon-btn"
        title="Delete table"
        onclick={() =>
          runAndFocus(() => store.getEditor()?.tableAction("deleteTable"))}
      >
        <Trash2 size={14} />
      </button>
    </div>
  {/if}

  <div class="bar-spacer"></div>

  <button
    type="button"
    class="icon-btn"
    data-add-comment
    title="Add comment (Ctrl+Alt+M)"
    aria-label="Add comment"
    disabled={!store.view || store.view.ambiguous || store.interactionMode === "viewing"}
    onmousedown={(event) => event.preventDefault()}
    onclick={() => store.startDraftComment()}
  >
    <MessageSquarePlus size={15} />
  </button>

  <div class="bar-group">
    <button
      type="button"
      class="icon-btn"
      class:is-active={store.findBarOpen}
      title="Find & Replace (Mod+F)"
      onclick={() => (store.findBarOpen = !store.findBarOpen)}
    >
      <Search size={15} />
    </button>

    <button
      type="button"
      class="icon-btn"
      class:is-active={store.inspectorDrawerOpen}
      title="Integrity & Public Markdown view"
      onclick={() => (store.inspectorDrawerOpen = !store.inspectorDrawerOpen)}
    >
      <ShieldCheck size={15} />
    </button>

    <button
      type="button"
      class="surface-toggle"
      class:is-source={store.surfaceMode === "source"}
      title="Toggle between visual editor and raw Markdown source"
      onclick={() =>
        store.setSurfaceMode(
          store.surfaceMode === "rendered" ? "source" : "rendered",
        )}
    >
      {#if store.surfaceMode === "rendered"}
        <FileCode2 size={14} />
        <span>Source</span>
      {:else}
        <FileText size={14} />
        <span>Visual</span>
      {/if}
    </button>
  </div>
</div>

<style>
  .format-bar {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 0 14px;
    background: var(--bg-paper);
    border-bottom: 1px solid var(--border-subtle);
    flex-wrap: wrap;
    min-height: 44px;
    user-select: none;
    z-index: 20;
  }

  .bar-group {
    display: flex;
    align-items: center;
    gap: 2px;
  }

  .bar-spacer {
    flex: 1 1 auto;
  }

  .sep {
    width: 1px;
    height: 18px;
    background: var(--border-subtle);
    margin: 0 4px;
  }

  .block-select {
    height: 28px;
    padding: 0 8px;
    border-radius: var(--radius-sm);
    border: 1px solid transparent;
    background: transparent;
    color: var(--text-primary);
    font-size: 12.5px;
    font-weight: 500;
    cursor: pointer;
  }

  .block-select:hover:not(:disabled) {
    background: var(--bg-hover);
  }

  .lang-input {
    width: 124px;
    height: 26px;
    padding: 2px 8px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-default);
    background: var(--bg-subtle);
    font-family: var(--font-mono);
    font-size: 11.5px;
  }

  .popover-anchor {
    position: relative;
  }

  .link-popover {
    position: absolute;
    top: calc(100% + 6px);
    left: 0;
    z-index: 40;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px;
    width: 310px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-md);
  }

  .surface-toggle {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 28px;
    padding: 0 10px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-subtle);
    background: var(--bg-subtle);
    color: var(--text-secondary);
    font-size: 12px;
    font-weight: 500;
    transition: background 0.12s ease, color 0.12s ease, border-color 0.12s ease;
  }

  .surface-toggle:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .surface-toggle.is-source {
    background: var(--accent-soft);
    border-color: var(--accent-border);
    color: var(--accent);
  }
</style>
