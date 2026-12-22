<script lang="ts">
  import { History, MessageSquarePlus, X } from "@lucide/svelte";
  import { tick } from "svelte";
  import type { TeffStore } from "../state/appStore.svelte";
  import { forYou, messages } from "../ui/conversation";
  import { compactSnippet } from "../ui/format";
  import DiscussionCard from "./DiscussionCard.svelte";
  import MentionInput from "./MentionInput.svelte";
  import ReviewText from "./ReviewText.svelte";

  interface Props {
    store: TeffStore;
    anchorTops: Record<string, number>;
  }

  let { store, anchorTops }: Props = $props();

  let commentInput = $state<HTMLTextAreaElement | null>(null);
  let submitting = $state(false);
  let listHost = $state<HTMLDivElement | null>(null);
  let stackHost = $state<HTMLDivElement | null>(null);
  let cardHeights = $state<Record<string, number>>({});
  let layoutMetrics = $state({
    canvasTop: 0,
    canvasScrollTop: 0,
    marginTop: 0,
    stackTop: 0,
  });

  $effect(() => {
    if (!store.commentFocus) return;
    store.commentFocus = false;
    void tick().then(() => commentInput?.focus());
  });

  $effect(() => {
    const id = store.focusReplyId;
    if (!id) return;
    store.focusReplyId = null;
    void tick().then(() => {
      listHost?.querySelector<HTMLElement>(
        `[data-card-discussion-id="${CSS.escape(id)}"] .reply-input`,
      )?.focus();
    });
  });

  $effect(() => {
    const id = store.selectedDiscussionId;
    if (!id || !listHost) return;
    const frame = requestAnimationFrame(() => {
      listHost?.querySelector(`[data-card-discussion-id="${CSS.escape(id)}"]`)
        ?.scrollIntoView({ block: "nearest" });
    });
    return () => cancelAnimationFrame(frame);
  });

  $effect(() => {
    void store.view;
    void store.draftComment;
    void store.historyOpen;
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
        stackTop:
          stackRect === undefined
            ? 0
            : stackRect.top - marginRect.top + listHost.scrollTop,
      };
      if (
        next.canvasTop !== layoutMetrics.canvasTop ||
        next.canvasScrollTop !== layoutMetrics.canvasScrollTop ||
        next.marginTop !== layoutMetrics.marginTop ||
        next.stackTop !== layoutMetrics.stackTop
      ) {
        layoutMetrics = next;
      }
    };
    const onScroll = (): void => updateMetrics();
    canvasScroller?.addEventListener("scroll", onScroll, { passive: true });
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
      window.removeEventListener("resize", onScroll);
      observer?.disconnect();
    };
  });

  const composing = $derived(!store.historyOpen && store.draftComment && store.interactionMode !== "viewing");
  const filteredDiscussions = $derived.by(() => {
    if (store.historyOpen) {
      const query = store.historyQuery.trim().toLowerCase();
      return store.discussions.filter((d) => {
        if (store.marginFilter === "open" && d.thread_status === "resolved") return false;
        if (store.marginFilter === "resolved" && d.thread_status !== "resolved") return false;
        if (store.marginFilter === "mine" && !forYou(d, store.effectiveActor)) return false;
        if (store.marginFilter === "unread" && !store.unread.has(d.id) && store.selectedDiscussionId !== d.id) return false;
        return !query ||
          d.events.some((e) =>
            e.actor?.toLowerCase().includes(query) ||
            store.displayActor(e.actor).toLowerCase().includes(query),
          ) ||
          messages(d).some((m) => m.text.toLowerCase().includes(query)) ||
          store.proposalChoices(d).some((p) => p.version.effect.toLowerCase().includes(query));
      }).sort((a, b) => (b.events.at(-1)?.id ?? "").localeCompare(a.events.at(-1)?.id ?? ""));
    }
    return [...store.openThreads].sort((a, b) => a.anchor.marker_endpoint - b.anchor.marker_endpoint);
  });

  const slotLayout = $derived.by(() => {
    const tops: Record<string, number> = {};
    const viewportOffset = layoutMetrics.canvasTop - layoutMetrics.canvasScrollTop -
      layoutMetrics.marginTop - layoutMetrics.stackTop;
    const gap = 10;
    const composerTop = Math.max(0, (anchorTops["composer"] ?? 0) + viewportOffset);
    let cursor = 0;
    if (composing) {
      // Give the input the quoted line. Shift nearby threads, not the input.
      tops["composer"] = composerTop;
    }
    for (const d of filteredDiscussions) {
      const height = cardHeights[d.id] ?? 0;
      const desired = (anchorTops[d.id] ?? 0) + viewportOffset;
      let top = store.historyOpen ? cursor : Math.max(cursor, desired);
      if (composing && top + height + gap > composerTop) {
        top = Math.max(top, composerTop + (cardHeights["composer"] ?? 0) + gap);
      }
      tops[d.id] = top;
      cursor = top + height + gap;
    }
    return { tops, height: Math.max(cursor, composing ? composerTop + (cardHeights["composer"] ?? 0) : 0) };
  });

  async function submitComment(): Promise<void> {
    if (submitting) return;
    submitting = true;
    try {
      await store.submitComment();
    } finally {
      submitting = false;
    }
  }
</script>

<aside class="margin-rail" aria-label={store.historyOpen ? "Comment history" : "Comments and suggestions"}>
  <div class="margin-header">
    {#if store.historyOpen}
      <strong>Comment history</strong>
    {:else}
      <button type="button" class="btn btn-ghost btn-sm" onclick={() => store.showHistory()}>
        <History size={15} /> Comment history
      </button>
    {/if}
    <button type="button" class="icon-btn mini"
      aria-label={store.historyOpen ? "Close history" : "Hide comments"}
      title={store.historyOpen ? "Close history" : "Hide comments"}
      onclick={() => {
        if (store.historyOpen) {
          store.historyOpen = false;
          store.selectDiscussion(null);
        } else store.displayComments("hidden");
      }}>
      <X size={15} />
    </button>
  </div>
  {#if store.historyOpen}
    <div class="history-tools">
      <input type="search" class="input" placeholder="Search comments or authors"
        aria-label="Search comments or authors" bind:value={store.historyQuery} />
      <select class="input" aria-label="Show comments" bind:value={store.marginFilter}
        onchange={() => store.selectDiscussion(null)}>
        <option value="all">All</option>
        <option value="mine">For you</option>
        <option value="unread">Unread ({store.unread.size})</option>
        <option value="open">Open</option>
        <option value="resolved">Resolved</option>
      </select>
    </div>
  {/if}
  {#if store.pendingCount && store.interactionMode !== "viewing" && !store.view?.ambiguous}
    <div class="history-tools">
      <button class="btn btn-sm" type="button" disabled={store.busy}
        onclick={() => void store.previewAll("accept")}>Preview &amp; accept all</button>
      <button class="btn btn-sm" type="button" disabled={store.busy}
        onclick={() => void store.previewAll("reject")}>Reject all</button>
    </div>
  {/if}
  <div class="margin-scroll" bind:this={listHost}>
    {#if filteredDiscussions.length === 0 && !composing}
      <p class="empty-margin">{store.historyOpen ? "No matching comments" : "No open comments"}</p>
    {/if}
    <div class="cards-stack" bind:this={stackHost} style:min-height={`${slotLayout.height}px`}>
      {#if composing && store.draftComment}
        <form class="card-slot composer-card composer-comment"
          bind:offsetHeight={cardHeights["composer"]}
          style:top={`${slotLayout.tops["composer"] ?? 0}px`}
          onsubmit={(event) => {
            event.preventDefault();
            void submitComment();
          }}>
          <div class="composer-head">
            <MessageSquarePlus size={14} /> New comment
            <span class="composer-actor" title={store.effectiveActor}>{store.displayActor(store.effectiveActor)}</span>
          </div>
          {#if store.draftComment.excerpt}
            <div class="composer-excerpt">
              <ReviewText text={compactSnippet(store.draftComment.excerpt, 110)} />
            </div>
          {/if}
          <MentionInput bind:input={commentInput} bind:value={store.draftComment.text}
            people={store.people} label="New comment" placeholder="Add a comment or @mention"
            rows={3} disabled={submitting} onsubmit={submitComment}
            oncancel={() => store.cancelDraftComment()} />
          <div class="composer-actions">
            <button type="submit" class="btn btn-primary btn-sm" title="Comment (Ctrl+Enter)"
              disabled={submitting || !store.draftComment.text.trim()}>Comment</button>
            <button type="button" class="btn btn-ghost btn-sm" disabled={submitting}
              onclick={() => store.cancelDraftComment()}>Cancel</button>
          </div>
        </form>
      {/if}
      {#each filteredDiscussions as discussion (discussion.id)}
        <div class="card-slot" bind:offsetHeight={cardHeights[discussion.id]}
          style:top={`${slotLayout.tops[discussion.id] ?? 0}px`}>
          {#if store.unread.has(discussion.id)}<span class="unread">Unread</span>{/if}
          <DiscussionCard {store} {discussion} selected={discussion.id === store.selectedDiscussionId} />
        </div>
      {/each}
    </div>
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

  .history-tools {
    display: flex;
    gap: 6px;
    padding: 8px 12px;
  }

  .history-tools input { min-width: 0; }
  .history-tools select { width: auto; }
  .unread { color: var(--accent); font-size: 12px; }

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

  .composer-head {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--accent);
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

</style>
