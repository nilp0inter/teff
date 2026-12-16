<script lang="ts">
  import {
    AlertTriangle,
    MessageSquare,
    MessageSquarePlus,
    Sparkles,
    X,
  } from "@lucide/svelte";
  import type { DiscussionView } from "../api/types";
  import type { MarginFilter, TeffStore } from "../state/appStore.svelte";
  import { focusOnMount } from "../ui/actions";
  import { compactSnippet } from "../ui/format";
  import DiscussionCard from "./DiscussionCard.svelte";

  interface Props {
    store: TeffStore;
    anchorTops: Record<string, number>;
  }

  let { store, anchorTops }: Props = $props();

  let commentDraftText = $state("");
  let lastCommentDraftKey = $state<string | null>(null);
  let suggestionReplacement = $state("");
  let suggestionReason = $state("");
  let suggestionComment = $state("");
  let suggestionTextarea = $state<HTMLTextAreaElement | null>(null);
  let lastPopoverDraftKey = $state<string | null>(null);
  let submitting = $state(false);
  let listHost = $state<HTMLDivElement | null>(null);
  let stackHost = $state<HTMLDivElement | null>(null);
  let cardHeights = $state<Record<string, number>>({});
  let layoutMetrics = $state({
    canvasTop: 0,
    canvasScrollTop: 0,
    marginTop: 0,
    marginScrollTop: 0,
    stackTop: 0,
  });

  // Sync draft suggestion input when a new capture starts or updates inline.
  // Only focus the sidebar textarea ONCE when a popover suggestion opens —
  // never steal focus while typing inline OR while typing in the optional note input.
  $effect(() => {
    const draft = store.draftSuggestion;
    if (draft !== null) {
      suggestionReplacement = draft.replacement;
      suggestionReason = draft.reason;
      suggestionComment = draft.comment;
      if (draft.source === "popover") {
        const key = `${draft.range.start}:${draft.range.end}:${draft.originalText}`;
        if (lastPopoverDraftKey !== key) {
          lastPopoverDraftKey = key;
          requestAnimationFrame(() => suggestionTextarea?.focus());
        }
      } else {
        lastPopoverDraftKey = null;
      }
    } else {
      lastPopoverDraftKey = null;
    }
  });

  // Scroll the selected card cleanly into view inside the right margin.
  $effect(() => {
    const selectedId = store.selectedDiscussionId;
    if (selectedId === null || listHost === null) return;
    const card = listHost.querySelector<HTMLElement>(
      `[data-card-discussion-id="${selectedId}"]`,
    );
    card?.scrollIntoView({ behavior: "smooth", block: "nearest" });
  });

  $effect(() => {
    const draft = store.draftComment;
    if (draft === null) {
      lastCommentDraftKey = null;
      commentDraftText = "";
      return;
    }
    const key = `${draft.range.start}:${draft.range.end}`;
    if (lastCommentDraftKey !== key) {
      lastCommentDraftKey = key;
      commentDraftText = "";
    }
  });

  $effect(() => {
    if (store.draftSuggestion?.source !== "popover") return undefined;
    const handleOutside = (event: MouseEvent): void => {
      if (
        event.target instanceof Element &&
        event.target.closest(".composer-suggestion") !== null
      ) {
        return;
      }
      store.cancelDraftSuggestion();
    };
    window.addEventListener("mousedown", handleOutside);
    return () => window.removeEventListener("mousedown", handleOutside);
  });

  $effect(() => {
    void store.view;
    void store.draftComment;
    void store.draftSuggestion;
    void store.surfaceMode;
    void store.interactionMode;
    void filteredDiscussions;
    if (listHost === null) return undefined;
    const canvasScroller =
      document.querySelector<HTMLElement>(".canvas-scroll");
    const updateMetrics = (): void => {
      if (listHost === null) return;
      const marginRect = listHost.getBoundingClientRect();
      const canvasRect = canvasScroller?.getBoundingClientRect();
      const stackRect = stackHost?.getBoundingClientRect();
      const next = {
        canvasTop: canvasRect?.top ?? 0,
        canvasScrollTop: canvasScroller?.scrollTop ?? 0,
        marginTop: marginRect.top,
        marginScrollTop: listHost.scrollTop,
        stackTop:
          stackRect === undefined
            ? 0
            : stackRect.top - marginRect.top + listHost.scrollTop,
      };
      if (
        next.canvasTop !== layoutMetrics.canvasTop ||
        next.canvasScrollTop !== layoutMetrics.canvasScrollTop ||
        next.marginTop !== layoutMetrics.marginTop ||
        next.marginScrollTop !== layoutMetrics.marginScrollTop ||
        next.stackTop !== layoutMetrics.stackTop
      ) {
        layoutMetrics = next;
      }
    };
    const onScroll = (): void => updateMetrics();
    canvasScroller?.addEventListener("scroll", onScroll, { passive: true });
    listHost.addEventListener("scroll", onScroll, { passive: true });
    window.addEventListener("resize", onScroll);
    const observer =
      typeof ResizeObserver !== "undefined"
        ? new ResizeObserver(onScroll)
        : null;
    observer?.observe(listHost);
    if (stackHost !== null) observer?.observe(stackHost);
    if (canvasScroller !== null) observer?.observe(canvasScroller);
    const raf = requestAnimationFrame(updateMetrics);
    return () => {
      cancelAnimationFrame(raf);
      canvasScroller?.removeEventListener("scroll", onScroll);
      listHost?.removeEventListener("scroll", onScroll);
      window.removeEventListener("resize", onScroll);
      observer?.disconnect();
    };
  });

  $effect(() => {
    void filteredDiscussions;
    void anchorTops;
    void store.draftComment;
    void store.draftSuggestion;
    if (listHost === null) return undefined;
    const raf = requestAnimationFrame(() => {
      if (listHost === null) return;
      const next: Record<string, number> = {};
      let changed = false;
      for (const slot of listHost.querySelectorAll<HTMLElement>(
        ".card-slot",
      )) {
        const id = slot.dataset["cardSlotId"];
        if (id === undefined) continue;
        const target = slot.querySelector<HTMLElement>(".card") ?? slot;
        const height = Math.ceil(target.getBoundingClientRect().height);
        next[id] = height;
        if (cardHeights[id] !== height) changed = true;
      }
      if (
        changed ||
        Object.keys(next).length !== Object.keys(cardHeights).length
      ) {
        cardHeights = next;
      }
    });
    return () => cancelAnimationFrame(raf);
  });

  function needsAttention(d: DiscussionView): boolean {
    return (
      !d.synced ||
      d.health !== "clean" ||
      d.conflict !== null ||
      d.opaque_quarantined ||
      d.proposals.some((p) => p.verdict === "opposed")
    );
  }

  const filteredDiscussions = $derived.by(() => {
    const all = store.view?.discussions ?? [];
    const filtered = all.filter((d) => {
      switch (store.marginFilter) {
        case "open":
          return d.thread_status !== "resolved";
        case "attention":
          return needsAttention(d);
        case "resolved":
          return d.thread_status === "resolved";
        case "all":
          return true;
      }
    });
    // Sort by document top-to-bottom reading position.
    return [...filtered].sort((left, right) => {
      const topL = anchorTops[left.id];
      const topR = anchorTops[right.id];
      if (topL !== undefined && topR !== undefined && topL !== topR) {
        return topL - topR;
      }
      return left.anchor.marker_endpoint - right.anchor.marker_endpoint;
    });
  });

  const slotLayout = $derived.by(() => {
    const tops: Record<string, number> = {};
    let cursor = 0;
    let maxBottom = 0;
    const gap = 10;
    for (const discussion of filteredDiscussions) {
      const anchorDocTop = anchorTops[discussion.id];
      let desired: number | null = null;
      if (anchorDocTop !== undefined) {
        const anchorViewportTop =
          layoutMetrics.canvasTop +
          anchorDocTop -
          layoutMetrics.canvasScrollTop;
        const desiredInScroll =
          anchorViewportTop -
          layoutMetrics.marginTop +
          layoutMetrics.marginScrollTop;
        desired = desiredInScroll - layoutMetrics.stackTop;
      }
      const height = cardHeights[discussion.id] ?? 0;
      const top = Math.max(
        0,
        Math.round(desired === null ? cursor : Math.max(cursor, desired)),
      );
      tops[discussion.id] = top;
      cursor = top + height + (height > 0 ? gap : 0);
      maxBottom = Math.max(maxBottom, top + height);
    }
    return { tops, height: Math.max(0, maxBottom) };
  });

  const filters = $derived.by<Array<{ id: MarginFilter; label: string; count?: number }>>(() => {
    const list: Array<{ id: MarginFilter; label: string; count?: number }> = [
      { id: "open", label: "Open", count: store.openDiscussionCount },
    ];
    if (store.attentionDiscussionCount > 0) {
      list.push({
        id: "attention",
        label: "Attention",
        count: store.attentionDiscussionCount,
      });
    }
    list.push({ id: "resolved", label: "Resolved" });
    list.push({ id: "all", label: "All" });
    return list;
  });

  async function submitComment(): Promise<void> {
    if (commentDraftText.trim().length === 0 || submitting) return;
    submitting = true;
    try {
      const ok = await store.submitComment(commentDraftText);
      if (ok) commentDraftText = "";
    } finally {
      submitting = false;
    }
  }

  async function submitSuggestion(): Promise<void> {
    if (submitting) return;
    submitting = true;
    try {
      const ok = await store.submitSuggestion(
        suggestionReplacement,
        suggestionReason,
        suggestionComment,
      );
      if (ok) {
        suggestionReplacement = "";
        suggestionReason = "";
        suggestionComment = "";
      }
    } finally {
      submitting = false;
    }
  }
</script>

<aside class="margin-rail" aria-label="Comments and suggestions">
  <div class="margin-header">
    <div class="filter-pills" role="tablist">
      {#each filters as item (item.id)}
        <button
          type="button"
          role="tab"
          aria-selected={store.marginFilter === item.id}
          class="filter-pill"
          class:is-active={store.marginFilter === item.id}
          class:is-warn={item.id === "attention"}
          onclick={() => (store.marginFilter = item.id)}
        >
          {#if item.id === "attention"}
            <AlertTriangle size={11} />
          {/if}
          <span>{item.label}</span>
          {#if item.count !== undefined && item.count > 0}
            <span class="pill-count">{item.count}</span>
          {/if}
        </button>
      {/each}
    </div>

    <button
      type="button"
      class="icon-btn mini"
      title="Hide comments panel"
      aria-label="Hide comments panel"
      onclick={() => (store.marginOpen = false)}
    >
      <X size={15} />
    </button>
  </div>

  <div class="margin-scroll" bind:this={listHost}>
    {#if store.draftComment !== null}
      <form
        class="composer-card composer-comment"
        onsubmit={(event) => {
          event.preventDefault();
          void submitComment();
        }}
      >
        <div class="composer-head">
          <MessageSquarePlus size={14} />
          <span>New comment</span>
          <span class="composer-actor">{store.effectiveActor}</span>
        </div>

        {#if store.draftComment.excerpt.length > 0}
          <div class="composer-excerpt">
            {compactSnippet(store.draftComment.excerpt, 110)}
          </div>
        {/if}

        <textarea
          class="textarea"
          rows={3}
          use:focusOnMount
          placeholder="Add a comment... (Ctrl+Enter to post)"
          bind:value={commentDraftText}
          onkeydown={(event) => {
            if ((event.metaKey || event.ctrlKey) && event.key === "Enter") {
              event.preventDefault();
              void submitComment();
            } else if (event.key === "Escape") {
              event.preventDefault();
              commentDraftText = "";
              store.cancelDraftComment();
              store.getEditor()?.focus();
            }
          }}
        ></textarea>

        <div class="composer-actions">
          <button
            type="submit"
            class="btn btn-primary btn-sm"
            disabled={submitting || commentDraftText.trim().length === 0}
          >
            Comment
          </button>
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            onclick={() => {
              commentDraftText = "";
              store.cancelDraftComment();
              store.getEditor()?.focus();
            }}
          >
            Cancel
          </button>
        </div>
      </form>
    {/if}

    {#if store.draftSuggestion !== null}
      <form
        class="composer-card composer-suggestion"
        onsubmit={(event) => {
          event.preventDefault();
          void submitSuggestion();
        }}
      >
        <div class="composer-head suggestion-head">
          <Sparkles size={14} />
          <span>
            {store.draftSuggestion.source === "inline"
              ? "Suggesting inline..."
              : "New suggestion"}
          </span>
          <span class="composer-actor">{store.effectiveActor}</span>
        </div>

        <div class="composer-diff">
          {#if store.draftSuggestion.originalText.length > 0}
            <span class="diff-del-mini">
              {compactSnippet(store.draftSuggestion.originalText, 90)}
            </span>
          {/if}
          {#if store.draftSuggestion.source === "inline"}
            {#if store.draftSuggestion.replacement.length > 0}
              <span class="diff-ins-mini">
                {compactSnippet(store.draftSuggestion.replacement, 120)}
              </span>
            {:else}
              <span class="diff-del-hint">(delete)</span>
            {/if}
          {/if}
        </div>

        {#if store.draftSuggestion.source === "popover"}
          <textarea
            class="textarea"
            rows={2}
            bind:this={suggestionTextarea}
            placeholder="Replacement text (leave empty to delete)"
            bind:value={suggestionReplacement}
            oninput={() =>
              store.updateDraftSuggestionPreview(suggestionReplacement)}
            onkeydown={(event) => {
              if ((event.metaKey || event.ctrlKey) && event.key === "Enter") {
                event.preventDefault();
                void submitSuggestion();
              } else if (event.key === "Escape") {
                store.cancelDraftSuggestion();
                store.getEditor()?.focus();
              }
            }}
          ></textarea>
        {:else}
          <p class="inline-hint">
            Keep typing in the document. Click elsewhere or press
            <kbd>Ctrl+Enter</kbd> to save.
          </p>
        {/if}

        <input
          type="text"
          class="input"
          placeholder="Add optional note..."
          bind:value={suggestionReason}
          oninput={() => {
            if (store.draftSuggestion !== null) {
              store.draftSuggestion = {
                ...store.draftSuggestion,
                reason: suggestionReason,
              };
            }
          }}
          onkeydown={(event) => {
            if ((event.metaKey || event.ctrlKey) && event.key === "Enter") {
              event.preventDefault();
              void submitSuggestion();
            } else if (event.key === "Escape") {
              event.preventDefault();
              store.cancelDraftSuggestion();
              store.getEditor()?.focus();
            }
          }}
        />

        <div class="composer-actions">
          <button
            type="submit"
            class="btn btn-success btn-sm"
            disabled={submitting ||
              suggestionReplacement === store.draftSuggestion.originalText}
          >
            Save suggestion
          </button>
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            onclick={() => {
              store.cancelDraftSuggestion();
              store.getEditor()?.focus();
            }}
          >
            Cancel
          </button>
        </div>
      </form>
    {/if}

    {#if filteredDiscussions.length === 0 && store.draftComment === null && store.draftSuggestion === null}
      <div class="empty-margin">
        <div class="empty-icon">
          <MessageSquare size={22} />
        </div>
        {#if store.marginFilter === "open"}
          <p class="empty-title">No open threads</p>
          <p class="empty-copy">
            Highlight any text in the document to add a comment, or switch to
            <strong>Suggesting</strong> mode to propose edits directly.
          </p>
        {:else if store.marginFilter === "resolved"}
          <p class="empty-title">No resolved threads</p>
        {:else}
          <p class="empty-title">No matching discussions</p>
        {/if}
      </div>
    {:else}
      <div
        class="cards-stack"
        bind:this={stackHost}
        style:min-height={`${slotLayout.height}px`}
      >
        {#each filteredDiscussions as discussion (discussion.id)}
          <div
            class="card-slot"
            data-card-slot-id={discussion.id}
            style:top={`${slotLayout.tops[discussion.id] ?? 0}px`}
          >
            <DiscussionCard
              {store}
              {discussion}
              selected={discussion.id === store.selectedDiscussionId}
            />
          </div>
        {/each}
      </div>
    {/if}
  </div>
</aside>

<style>
  .margin-rail {
    width: 332px;
    flex: 0 0 332px;
    display: flex;
    flex-direction: column;
    min-height: 0;
    background: var(--bg-sidebar);
    border-left: 1px solid var(--border-subtle);
  }

  .margin-header {
    height: 44px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    padding: 0 10px;
    border-bottom: 1px solid var(--border-subtle);
    user-select: none;
  }

  .filter-pills {
    display: flex;
    align-items: center;
    gap: 3px;
    flex-wrap: wrap;
  }

  .filter-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 4px 8px;
    border-radius: var(--radius-pill);
    border: 1px solid transparent;
    background: transparent;
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 500;
    transition: background 0.12s ease, color 0.12s ease;
  }

  .filter-pill:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .filter-pill.is-active {
    background: var(--bg-paper);
    color: var(--text-primary);
    font-weight: 600;
    border-color: var(--border-subtle);
    box-shadow: var(--shadow-xs);
  }

  .filter-pill.is-warn {
    color: var(--warn);
  }

  .pill-count {
    font-size: 10.5px;
    color: var(--text-muted);
  }

  .icon-btn.mini {
    width: 26px;
    height: 26px;
  }

  .margin-scroll {
    flex: 1 1 auto;
    overflow-y: auto;
    padding: 12px 12px 32px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .cards-stack {
    position: relative;
    flex: 0 0 auto;
    min-height: 0;
  }

  .card-slot {
    position: absolute;
    left: 0;
    right: 0;
  }

  .composer-card {
    background: var(--bg-paper);
    border: 1.5px solid var(--accent);
    border-radius: var(--radius-md);
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    box-shadow: var(--shadow-sm);
  }

  .composer-suggestion {
    border-color: var(--ok);
  }

  .composer-head {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--accent);
  }

  .composer-head.suggestion-head {
    color: var(--ok);
  }

  .composer-actor {
    margin-left: auto;
    font-size: 11px;
    font-weight: 500;
    color: var(--text-muted);
  }

  .composer-excerpt {
    border-left: 2.5px solid var(--comment-border);
    padding: 3px 8px;
    font-size: 12px;
    color: var(--text-secondary);
    background: var(--bg-subtle);
    border-radius: 0 var(--radius-sm) var(--radius-sm) 0;
  }

  .composer-diff {
    font-size: 12px;
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    align-items: baseline;
  }

  .diff-del-mini {
    background: var(--suggest-del-bg);
    color: var(--suggest-del-text);
    text-decoration: line-through;
    padding: 2px 6px;
    border-radius: 4px;
    display: inline-block;
  }

  .diff-ins-mini {
    background: var(--suggest-ins-bg);
    color: var(--suggest-ins-text);
    padding: 2px 6px;
    border-radius: 4px;
    font-weight: 500;
    display: inline-block;
  }

  .diff-del-hint {
    font-size: 11.5px;
    font-style: italic;
    color: var(--text-muted);
  }

  .inline-hint {
    margin: 0;
    font-size: 11.5px;
    color: var(--text-muted);
    line-height: 1.4;
  }

  .composer-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .empty-margin {
    padding: 36px 16px;
    text-align: center;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    color: var(--text-muted);
  }

  .empty-icon {
    width: 44px;
    height: 44px;
    border-radius: 999px;
    background: var(--bg-paper);
    border: 1px solid var(--border-subtle);
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-muted);
    margin-bottom: 4px;
  }

  .empty-title {
    margin: 0;
    font-size: 13.5px;
    font-weight: 600;
    color: var(--text-secondary);
  }

  .empty-copy {
    margin: 0;
    font-size: 12.5px;
    line-height: 1.5;
  }
</style>
