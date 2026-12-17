<script module lang="ts">
  let nextMentionListId = 0;
</script>

<script lang="ts">
  import { tick } from "svelte";
  import type { MentionQuery } from "../ui/conversation";
  import { applyMention, filterMentionPeople, mentionQueryAt } from "../ui/conversation";

  interface Props {
    value?: string;
    input?: HTMLTextAreaElement | null;
    people?: string[];
    label?: string;
    placeholder?: string;
    rows?: number;
    disabled?: boolean;
    onsubmit?: () => void | Promise<void>;
    oncancel?: () => void;
    oninput?: (value: string) => void;
    autofocus?: boolean;
    class?: string;
  }

  let {
    value = $bindable(""),
    input = $bindable<HTMLTextAreaElement | null>(null),
    people = [],
    label = "",
    placeholder = "",
    rows = 3,
    disabled = false,
    onsubmit,
    oncancel,
    oninput,
    autofocus = false,
    class: className = "",
  }: Props = $props();

  const listId = `mention-list-${++nextMentionListId}`;
  let mention = $state<MentionQuery | null>(null);
  let activeIndex = $state(0);

  const matches = $derived(
    mention === null
      ? []
      : filterMentionPeople(mention.query, people).slice(0, 6),
  );
  const popupOpen = $derived(!disabled && mention !== null && matches.length > 0);
  const selectedIndex = $derived(
    matches.length === 0
      ? 0
      : Math.max(0, Math.min(activeIndex, matches.length - 1)),
  );

  $effect(() => {
    if (!autofocus || input === null) return;
    const frame = requestAnimationFrame(() => {
      input?.focus();
      const end = input?.value.length ?? 0;
      input?.setSelectionRange(end, end);
    });
    return () => cancelAnimationFrame(frame);
  });

  function syncMention(element: HTMLTextAreaElement): void {
    if (disabled) {
      mention = null;
      return;
    }
    mention = mentionQueryAt(
      element.value,
      element.selectionStart ?? element.value.length,
    );
    activeIndex = 0;
  }

  function handleInput(event: Event): void {
    const element = event.currentTarget as HTMLTextAreaElement;
    value = element.value;
    oninput?.(value);
    syncMention(element);
  }

  function handleClick(event: MouseEvent): void {
    syncMention(event.currentTarget as HTMLTextAreaElement);
  }

  function handleKeyup(event: KeyboardEvent): void {
    if (
      event.key === "ArrowDown" || event.key === "ArrowUp" ||
      event.key === "Enter" || event.key === "Escape" || event.key === "Tab"
    ) {
      return;
    }
    syncMention(event.currentTarget as HTMLTextAreaElement);
  }

  async function chooseMatch(name: string): Promise<void> {
    const element = input;
    if (element === null || mention === null || disabled) return;
    const caret = element.selectionStart ?? value.length;
    const result = applyMention(value, mention, caret, name);
    value = result.text;
    oninput?.(value);
    mention = null;
    activeIndex = 0;
    await tick();
    element.focus();
    element.setSelectionRange(result.caret, result.caret);
  }

  function handleKeydown(event: KeyboardEvent): void {
    if (disabled || event.isComposing) return;
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      if (onsubmit !== undefined) void onsubmit();
      else (event.currentTarget as HTMLTextAreaElement).form?.requestSubmit();
      return;
    }
    if (popupOpen) {
      if (event.key === "ArrowDown") {
        event.preventDefault();
        activeIndex = (selectedIndex + 1) % matches.length;
        return;
      }
      if (event.key === "ArrowUp") {
        event.preventDefault();
        activeIndex = (selectedIndex - 1 + matches.length) % matches.length;
        return;
      }
      if (event.key === "Tab" && !event.shiftKey) {
        const name = matches[selectedIndex];
        if (name !== undefined) {
          event.preventDefault();
          void chooseMatch(name);
          return;
        }
      }
    }
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      if (popupOpen) {
        mention = null;
        return;
      }
      oncancel?.();
    }
  }
</script>

<div class="mention-field">
  <textarea
    bind:this={input}
    class="textarea mention-textarea {className}"
    rows={rows}
    {placeholder}
    role="combobox"
    aria-label={label.length > 0 ? label : placeholder}
    aria-haspopup="listbox"
    aria-autocomplete="list"
    aria-expanded={popupOpen}
    aria-controls={listId}
    aria-activedescendant={popupOpen ? `${listId}-option-${selectedIndex}` : undefined}
    {disabled}
    value={value}
    oninput={handleInput}
    onclick={handleClick}
    onkeydown={handleKeydown}
    onkeyup={handleKeyup}
    onblur={() => {
      mention = null;
    }}
  ></textarea>

  {#if popupOpen}
    <div class="mention-popup" role="listbox" id={listId} aria-label="Mention suggestions">
      {#each matches as name, index (name)}
        <button
          type="button"
          role="option"
          tabindex="-1"
          id={`${listId}-option-${index}`}
          class="mention-option"
          class:is-active={index === selectedIndex}
          aria-selected={index === selectedIndex}
          onmousedown={(event) => event.preventDefault()}
          onclick={() => void chooseMatch(name)}
        >
          <span class="mention-at">@</span>
          <span class="mention-name">{name}</span>
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .mention-field {
    position: relative;
    display: flex;
    flex-direction: column;
    min-width: 0;
    width: 100%;
  }

  .mention-popup {
    position: absolute;
    left: 0;
    right: 0;
    top: calc(100% + 4px);
    z-index: 80;
    max-height: 196px;
    overflow-y: auto;
    padding: 4px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-md);
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .mention-option {
    display: flex;
    align-items: center;
    gap: 4px;
    width: 100%;
    border: none;
    background: transparent;
    border-radius: var(--radius-sm);
    padding: 6px 8px;
    font-size: 12.5px;
    color: var(--text-primary);
    text-align: left;
    cursor: pointer;
  }

  .mention-option:hover,
  .mention-option.is-active {
    background: var(--accent-soft);
    color: var(--accent);
  }

  .mention-at {
    font-weight: 600;
    color: var(--text-muted);
  }

  .mention-option.is-active .mention-at {
    color: var(--accent);
  }

  .mention-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
