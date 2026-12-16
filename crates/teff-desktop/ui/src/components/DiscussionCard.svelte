<script lang="ts">
  import {
    AlertTriangle,
    Check,
    CheckCheck,
    CornerDownLeft,
    Link2,
    MoreHorizontal,
    RotateCcw,
    Send,
    ShieldAlert,
    Sparkles,
    X,
  } from "@lucide/svelte";
  import type { DiscussionView, EventView, ProposalView } from "../api/types";
  import { bodyFragmentFromAnchor, isProposalApplied } from "../editor/offsets";
  import type { TeffStore } from "../state/appStore.svelte";
  import { compactSnippet, formatSpan, shortHash, shortId } from "../ui/format";

  interface Props {
    store: TeffStore;
    discussion: DiscussionView;
    selected: boolean;
  }

  let { store, discussion, selected }: Props = $props();

  let menuOpen = $state(false);
  let menuWrap = $state<HTMLDivElement | null>(null);
  let showDetails = $state(false);
  let showReviseForm = $state(false);
  let replyText = $state("");
  let reviseReplacement = $state("");
  let reviseReason = $state("");
  let submitting = $state(false);

  $effect(() => {
    if (!menuOpen) return;
    const onPointerDown = (event: MouseEvent): void => {
      if (
        menuWrap !== null &&
        event.target instanceof Node &&
        !menuWrap.contains(event.target)
      ) {
        menuOpen = false;
      }
    };
    const onKey = (event: KeyboardEvent): void => {
      if (event.key === "Escape") menuOpen = false;
    };
    window.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onKey);
    };
  });

  const anchorExcerpt = $derived(
    store.view !== null
      ? bodyFragmentFromAnchor(store.view.body, discussion.anchor)
      : null,
  );

  const primaryActor = $derived.by(() => {
    const first = discussion.events.find((e) => e.actor !== null);
    return first?.actor ?? "Reviewer";
  });

  const actorInitials = $derived(
    primaryActor
      .trim()
      .split(/\s+/)
      .slice(0, 2)
      .map((part) => part[0] ?? "")
      .join("")
      .toUpperCase() || "R",
  );

  const activeProposals = $derived(
    discussion.proposals.filter(
      (p) =>
        !p.superseded &&
        p.verdict !== "withdrawn" &&
        p.version.occurrence === discussion.occurrence,
    ),
  );

  const pendingProposals = $derived(
    activeProposals.filter((p) => p.verdict === "pending"),
  );

  const acceptedProposals = $derived(
    activeProposals.filter((p) => p.verdict === "accepted"),
  );

  const conversationEvents = $derived(
    discussion.events.filter(
      (event) => event.kind === "comment" || event.kind === "reply",
    ),
  );

  const hasSuggestions = $derived(discussion.proposals.length > 0);
  const isResolved = $derived(discussion.thread_status === "resolved");
  const isUnresolvedAnchor = $derived(
    store.unresolvedDiscussionIds.has(discussion.id),
  );

  function proposalLabel(proposal: ProposalView): string {
    const orig = anchorExcerpt ?? "";
    if (orig.length === 0 && proposal.version.effect.length > 0) {
      return "Insert";
    }
    if (proposal.version.effect.length === 0) {
      return "Delete";
    }
    return "Replace";
  }

  function eventReasonForProposal(proposal: ProposalView): string | null {
    const match = discussion.events.find(
      (e) => e.kind === "propose" && e.version?.id === proposal.version.id,
    );
    return match?.reason && match.reason.trim().length > 0 ? match.reason : null;
  }

  function eventActorForProposal(proposal: ProposalView): string {
    const match = discussion.events.find(
      (e) => e.kind === "propose" && e.version?.id === proposal.version.id,
    );
    return match?.actor ?? primaryActor;
  }

  function summarizeSystemEvent(event: EventView): string {
    const actor = event.actor ?? "unknown";
    switch (event.kind) {
      case "propose":
        return `${actor} suggested "${compactSnippet(event.version?.effect ?? "(delete)", 48)}"`;
      case "decide":
        return `${actor} recorded ${event.decision ?? "decision"}`;
      case "resolve":
        return `${actor} resolved this thread`;
      case "reattach":
        return `${actor} reattached target${event.reason ? `: ${event.reason}` : ""}`;
      case "recover":
        return `${actor} recovered metadata${event.reason ? `: ${event.reason}` : ""}`;
      default:
        return `${event.kind} by ${actor}`;
    }
  }

  async function sendReply(): Promise<void> {
    const text = replyText.trim();
    if (text.length === 0 || submitting) return;
    submitting = true;
    try {
      const ok = await store.replyToDiscussion(discussion.id, text);
      if (ok) replyText = "";
    } finally {
      submitting = false;
    }
  }

  async function submitRevision(): Promise<void> {
    if (submitting) return;
    submitting = true;
    try {
      const ok = await store.addProposalRevision(
        discussion.id,
        reviseReplacement,
        reviseReason,
      );
      if (ok) {
        showReviseForm = false;
        reviseReplacement = "";
        reviseReason = "";
      }
    } finally {
      submitting = false;
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<article
  class="card"
  class:is-selected={selected}
  class:is-resolved={isResolved}
  class:is-desync={!discussion.synced}
  class:is-bad={discussion.health === "bad" || discussion.opaque_quarantined}
  data-card-discussion-id={discussion.id}
  onclick={() => {
    if (!selected) store.selectDiscussion(discussion.id, true);
  }}
>
  <header class="card-header">
    <div class="author-row">
      <span
        class="mini-avatar"
        class:is-suggestion={hasSuggestions && pendingProposals.length > 0}
      >
        {actorInitials}
      </span>
      <div class="author-meta">
        <span class="author-name">{primaryActor}</span>
        <span class="thread-kind">
          {#if isResolved}
            Resolved
          {:else if pendingProposals.length > 0}
            Suggestion
          {:else if acceptedProposals.length > 0}
            Accepted
          {:else if discussion.thread_status === "reopened"}
            Reopened
          {:else}
            Comment
          {/if}
        </span>
      </div>
    </div>

    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="header-actions" onclick={(event) => event.stopPropagation()}>
      {#if !isResolved && pendingProposals.length === 0 && acceptedProposals.length === 0}
        <button
          type="button"
          class="icon-btn card-icon"
          title="Resolve discussion"
          aria-label="Resolve discussion"
          disabled={store.busy}
          onclick={() => void store.resolveDiscussion(discussion.id)}
        >
          <Check size={15} />
        </button>
      {/if}

      <div class="menu-wrap" bind:this={menuWrap}>
        <button
          type="button"
          class="icon-btn card-icon"
          title="More actions"
          aria-label="More discussion actions"
          onclick={() => (menuOpen = !menuOpen)}
        >
          <MoreHorizontal size={15} />
        </button>

        {#if menuOpen}
          <div class="dropdown-menu" role="menu">
            {#if !isResolved}
              <button
                type="button"
                class="menu-item"
                onclick={() => {
                  menuOpen = false;
                  void store.resolveDiscussion(discussion.id);
                }}
              >
                <Check size={13} />
                <span>Resolve thread</span>
              </button>
            {/if}
            {#if discussion.synced && discussion.health === "clean"}
              <button
                type="button"
                class="menu-item"
                onclick={() => {
                  menuOpen = false;
                  reviseReplacement = anchorExcerpt ?? "";
                  showReviseForm = true;
                }}
              >
                <Sparkles size={13} />
                <span>Suggest edit revision</span>
              </button>
            {/if}
            <button
              type="button"
              class="menu-item"
              onclick={() => {
                menuOpen = false;
                store.reattachingDiscussionId = discussion.id;
              }}
            >
              <Link2 size={13} />
              <span>Reattach to new text</span>
            </button>
            {#if pendingProposals.length > 0}
              <button
                type="button"
                class="menu-item"
                onclick={() => {
                  menuOpen = false;
                  const target = pendingProposals[0]!;
                  void store.decideProposal(discussion, target.version.id, "accept");
                }}
              >
                <CheckCheck size={13} />
                <span>Approve without applying</span>
              </button>
              <button
                type="button"
                class="menu-item"
                onclick={() => {
                  menuOpen = false;
                  const target = pendingProposals[0]!;
                  void store.decideProposal(discussion, target.version.id, "withdraw");
                }}
              >
                <RotateCcw size={13} />
                <span>Withdraw suggestion</span>
              </button>
            {/if}
            <div class="menu-sep"></div>
            <button
              type="button"
              class="menu-item"
              onclick={() => {
                menuOpen = false;
                showDetails = !showDetails;
              }}
            >
              <span>{showDetails ? "Hide technical details" : "Inspect technical details"}</span>
            </button>
          </div>
        {/if}
      </div>
    </div>
  </header>

  {#if anchorExcerpt !== null && anchorExcerpt.length > 0 && pendingProposals.length === 0}
    <button
      type="button"
      class="quoted-excerpt"
      title="Jump to anchored text"
      onclick={(event) => {
        event.stopPropagation();
        store.selectDiscussion(discussion.id, true);
      }}
    >
      {compactSnippet(anchorExcerpt, 110)}
    </button>
  {/if}

  {#if !discussion.synced}
    <div class="inline-callout callout-warn">
      <div class="callout-head">
        <AlertTriangle size={13} />
        <span>Target text changed externally</span>
      </div>
      <p>Reattach this thread to the updated text before applying suggestions.</p>
      <button
        type="button"
        class="btn btn-sm"
        onclick={(event) => {
          event.stopPropagation();
          store.reattachingDiscussionId = discussion.id;
        }}
      >
        <Link2 size={12} />
        <span>Reattach target</span>
      </button>
    </div>
  {/if}

  {#if discussion.health === "bad" || discussion.opaque_quarantined}
    <div class="inline-callout callout-danger">
      <div class="callout-head">
        <ShieldAlert size={13} />
        <span>Corrupt or quarantined metadata</span>
      </div>
      <p>Original bytes are preserved safely. Run explicit recovery to repair.</p>
      <button
        type="button"
        class="btn btn-danger btn-sm"
        onclick={(event) => {
          event.stopPropagation();
          void store.openRecoveryModal();
        }}
      >
        Open recovery
      </button>
    </div>
  {/if}

  {#if isUnresolvedAnchor && store.surfaceMode === "rendered"}
    <div class="inline-callout callout-warn">
      <div class="callout-head">
        <AlertTriangle size={13} />
        <span>Anchor targets raw Markdown syntax</span>
      </div>
      <button
        type="button"
        class="btn btn-sm"
        onclick={(event) => {
          event.stopPropagation();
          store.setSurfaceMode("source");
        }}
      >
        View in Source mode
      </button>
    </div>
  {/if}

  {#if discussion.conflict !== null}
    <div class="inline-callout callout-danger">
      <div class="callout-head">
        <AlertTriangle size={13} />
        <span>Conflicting offline acceptances</span>
      </div>
      <p>Two reviewers accepted incompatible edits for this same span:</p>
      {#each discussion.conflict.effects as effect}
        <div class="conflict-effect">
          <code>{effect.effect === "" ? "(delete)" : effect.effect}</code>
          <span class="muted">by {effect.contributors.join(", ") || "unknown"}</span>
        </div>
      {/each}
    </div>
  {/if}

  {#if activeProposals.length > 0}
    <div class="proposals-stack">
      {#each activeProposals as proposal (proposal.version.id)}
        {@const reason = eventReasonForProposal(proposal)}
        {@const applied =
          store.view !== null &&
          isProposalApplied(store.view.body, discussion, proposal)}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="proposal-box verdict-{proposal.verdict}"
          onclick={(event) => event.stopPropagation()}
        >
          <div class="proposal-top">
            <span class="proposal-verb">{applied ? "Applied" : proposalLabel(proposal)}</span>
            <span class="proposal-by">by {eventActorForProposal(proposal)}</span>
            {#if applied}
              <span class="verdict-pill verdict-accepted">applied</span>
            {:else if proposal.verdict !== "pending"}
              <span class="verdict-pill verdict-{proposal.verdict}">
                {proposal.verdict}
              </span>
            {/if}
          </div>

          <div class="diff-preview">
            {#if !applied && anchorExcerpt && anchorExcerpt.length > 0}
              <span class="diff-del">{compactSnippet(anchorExcerpt, 120)}</span>
            {/if}
            {#if proposal.version.effect.length > 0}
              <span class="diff-ins">{compactSnippet(proposal.version.effect, 140)}</span>
            {:else}
              <span class="diff-empty">{applied ? "(text deleted)" : "(delete text)"}</span>
            {/if}
          </div>

          {#if reason}
            <p class="proposal-reason">{reason}</p>
          {/if}

          {#if proposal.accept_contributors.length > 0}
            <p class="accepted-by">
              Approved by {proposal.accept_contributors.join(", ")}
            </p>
          {/if}

          {#if proposal.verdict === "pending" && !isResolved}
            <div class="proposal-actions">
              <button
                type="button"
                class="btn btn-success btn-sm"
                disabled={store.busy || !discussion.synced || discussion.health !== "clean"}
                title="Accept and apply this change to the document"
                onclick={() =>
                  void store.acceptAndApplySuggestion(
                    discussion,
                    proposal.version.id,
                  )}
              >
                <Check size={13} />
                <span>Accept</span>
              </button>
              <button
                type="button"
                class="btn btn-sm"
                disabled={store.busy}
                title="Reject this suggestion"
                onclick={() =>
                  void store.decideProposal(
                    discussion,
                    proposal.version.id,
                    "reject",
                  )}
              >
                <X size={13} />
                <span>Reject</span>
              </button>
            </div>
          {:else if proposal.verdict === "accepted" && !applied && !isResolved && discussion.conflict === null}
            <div class="proposal-actions">
              <button
                type="button"
                class="btn btn-primary btn-sm"
                disabled={store.busy || !discussion.synced || discussion.health !== "clean"}
                onclick={() => void store.applyAccepted(discussion.id)}
              >
                <CheckCheck size={13} />
                <span>Apply accepted edit</span>
              </button>
            </div>
          {/if}
        </div>
      {/each}
    </div>
  {/if}

  {#if conversationEvents.length > 0}
    <div class="thread-messages">
      {#each conversationEvents as message, idx (message.id)}
        <div class="message" class:is-reply={idx > 0}>
          {#if idx > 0}
            <div class="message-author">{message.actor ?? "Reviewer"}</div>
          {/if}
          <p class="message-body">{message.text}</p>
        </div>
      {/each}
    </div>
  {/if}

  {#if showReviseForm}
    <form
      class="revise-form"
      onclick={(event) => event.stopPropagation()}
      onsubmit={(event) => {
        event.preventDefault();
        void submitRevision();
      }}
    >
      <label class="field-label">
        <span>Proposed replacement</span>
        <textarea
          class="textarea"
          rows={2}
          placeholder="Replacement text (empty to delete)"
          bind:value={reviseReplacement}
        ></textarea>
      </label>
      <input
        type="text"
        class="input"
        placeholder="Reason (optional)"
        bind:value={reviseReason}
      />
      <div class="revise-actions">
        <button type="submit" class="btn btn-primary btn-sm" disabled={submitting}>
          Suggest revision
        </button>
        <button
          type="button"
          class="btn btn-ghost btn-sm"
          onclick={() => (showReviseForm = false)}
        >
          Cancel
        </button>
      </div>
    </form>
  {/if}

  {#if discussion.health !== "bad" && !discussion.opaque_quarantined}
    <form
      class="reply-bar"
      onclick={(event) => event.stopPropagation()}
      onsubmit={(event) => {
        event.preventDefault();
        void sendReply();
      }}
    >
      <input
        type="text"
        class="reply-input"
        placeholder={isResolved ? "Reply to reopen..." : "Reply..."}
        bind:value={replyText}
        disabled={submitting || store.busy}
      />
      {#if replyText.trim().length > 0}
        <button
          type="submit"
          class="icon-btn send-btn"
          title="Send reply"
          disabled={submitting || store.busy}
        >
          {#if isResolved}
            <CornerDownLeft size={14} />
          {:else}
            <Send size={13} />
          {/if}
        </button>
      {/if}
    </form>
  {/if}

  {#if showDetails}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="tech-details" onclick={(event) => event.stopPropagation()}>
      <div class="tech-grid">
        <span>ID</span><code>{shortId(discussion.id, 12)}</code>
        <span>Occurrence</span><code>{shortId(discussion.occurrence, 12)}</code>
        <span>Anchor</span>
        <code>
          {discussion.anchor.marker_endpoint - discussion.anchor.byte_length}..{discussion.anchor.marker_endpoint}
          ({discussion.anchor.byte_length}B)
        </code>
        <span>Fragment SHA-1</span><code>{shortHash(discussion.anchor.expected_sha1)}</code>
        {#if discussion.root}
          <span>Merkle root</span><code>{shortHash(discussion.root)}</code>
        {/if}
        {#if discussion.marker_span}
          <span>Marker span</span><code>{formatSpan(discussion.marker_span)}</code>
        {/if}
      </div>
      {#if discussion.events.length > 0}
        <div class="tech-log">
          {#each discussion.events as event (event.id)}
            <div class="tech-log-item">{summarizeSystemEvent(event)}</div>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</article>

<style>
  .card {
    background: var(--bg-paper);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 12px 13px;
    display: flex;
    flex-direction: column;
    gap: 9px;
    box-shadow: var(--shadow-xs);
    cursor: pointer;
    transition: border-color 0.14s ease, box-shadow 0.14s ease, transform 0.14s ease;
  }

  .card:hover {
    border-color: var(--border-default);
    box-shadow: var(--shadow-sm);
  }

  .card.is-selected {
    border-color: var(--accent);
    box-shadow: 0 0 0 2px var(--accent-soft), var(--shadow-sm);
  }

  .card.is-desync {
    border-left: 3px solid var(--warn);
  }

  .card.is-bad {
    border-left: 3px solid var(--danger);
  }

  .card.is-resolved {
    opacity: 0.78;
  }

  .card-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .author-row {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .mini-avatar {
    width: 24px;
    height: 24px;
    border-radius: 999px;
    background: var(--accent-soft);
    color: var(--accent);
    font-size: 10px;
    font-weight: 700;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
  }

  .mini-avatar.is-suggestion {
    background: var(--ok-soft);
    color: var(--ok);
  }

  .author-meta {
    display: flex;
    flex-direction: column;
    min-width: 0;
    line-height: 1.2;
  }

  .author-name {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--text-primary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .thread-kind {
    font-size: 11px;
    color: var(--text-muted);
  }

  .header-actions {
    display: flex;
    align-items: center;
    gap: 2px;
    flex-shrink: 0;
  }

  .card-icon {
    width: 26px;
    height: 26px;
  }

  .menu-wrap {
    position: relative;
  }

  .dropdown-menu {
    position: absolute;
    right: 0;
    top: calc(100% + 4px);
    z-index: 50;
    min-width: 196px;
    padding: 4px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-md);
    display: flex;
    flex-direction: column;
  }

  .menu-item {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    border: none;
    background: transparent;
    padding: 6px 9px;
    border-radius: var(--radius-sm);
    font-size: 12.5px;
    color: var(--text-primary);
    text-align: left;
  }

  .menu-item:hover {
    background: var(--bg-hover);
  }

  .menu-sep {
    height: 1px;
    background: var(--border-subtle);
    margin: 4px 0;
  }

  .quoted-excerpt {
    border: none;
    border-left: 2.5px solid var(--comment-border);
    background: var(--bg-subtle);
    border-radius: 0 var(--radius-sm) var(--radius-sm) 0;
    padding: 4px 8px;
    font-size: 12px;
    color: var(--text-secondary);
    text-align: left;
    line-height: 1.4;
    overflow-wrap: anywhere;
  }

  .quoted-excerpt:hover {
    background: var(--bg-hover);
  }

  .inline-callout {
    border-radius: var(--radius-sm);
    padding: 8px 10px;
    font-size: 12px;
    display: flex;
    flex-direction: column;
    gap: 5px;
    align-items: flex-start;
  }

  .inline-callout p {
    margin: 0;
    line-height: 1.4;
  }

  .callout-warn {
    background: var(--warn-soft);
    border: 1px solid var(--warn-border);
    color: var(--warn);
  }

  .callout-danger {
    background: var(--danger-soft);
    border: 1px solid var(--danger-border);
    color: var(--danger);
  }

  .callout-head {
    display: flex;
    align-items: center;
    gap: 5px;
    font-weight: 600;
  }

  .conflict-effect {
    display: flex;
    align-items: baseline;
    gap: 6px;
    font-size: 11.5px;
  }

  .proposals-stack {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .proposal-box {
    background: var(--bg-subtle);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 9px 10px;
    display: flex;
    flex-direction: column;
    gap: 7px;
  }

  .proposal-top {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 11.5px;
  }

  .proposal-verb {
    font-weight: 700;
    color: var(--text-primary);
  }

  .proposal-by {
    color: var(--text-muted);
  }

  .verdict-pill {
    margin-left: auto;
    font-size: 10.5px;
    font-weight: 600;
    padding: 1px 6px;
    border-radius: 999px;
    text-transform: capitalize;
  }

  .verdict-pill.verdict-accepted {
    background: var(--ok-soft);
    color: var(--ok);
  }

  .verdict-pill.verdict-rejected,
  .verdict-pill.verdict-opposed {
    background: var(--danger-soft);
    color: var(--danger);
  }

  .diff-preview {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 5px;
    font-size: 13px;
    line-height: 1.45;
    overflow-wrap: anywhere;
  }

  .diff-del {
    background: var(--suggest-del-bg);
    color: var(--suggest-del-text);
    text-decoration: line-through;
    padding: 1px 5px;
    border-radius: 4px;
  }

  .diff-ins {
    background: var(--suggest-ins-bg);
    color: var(--suggest-ins-text);
    padding: 1px 6px;
    border-radius: 4px;
    font-weight: 500;
  }

  .diff-empty {
    font-size: 12px;
    font-style: italic;
    color: var(--text-muted);
  }

  .proposal-reason {
    margin: 0;
    font-size: 12px;
    color: var(--text-secondary);
  }

  .accepted-by {
    margin: 0;
    font-size: 11.5px;
    color: var(--ok);
  }

  .proposal-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    padding-top: 2px;
  }

  .thread-messages {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .message.is-reply {
    padding-top: 7px;
    border-top: 1px solid var(--border-subtle);
  }

  .message-author {
    font-size: 11.5px;
    font-weight: 600;
    color: var(--text-secondary);
    margin-bottom: 2px;
  }

  .message-body {
    margin: 0;
    font-size: 13px;
    line-height: 1.48;
    color: var(--text-primary);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .revise-form {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px;
    border-radius: var(--radius-sm);
    background: var(--bg-subtle);
  }

  .field-label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 11.5px;
    color: var(--text-muted);
  }

  .revise-actions {
    display: flex;
    gap: 6px;
  }

  .reply-bar {
    display: flex;
    align-items: center;
    gap: 4px;
    border-top: 1px solid var(--border-subtle);
    padding-top: 7px;
  }

  .reply-input {
    flex: 1 1 auto;
    border: none;
    background: transparent;
    padding: 4px 2px;
    font-size: 12.5px;
    color: var(--text-primary);
  }

  .reply-input:focus {
    outline: none;
  }

  .reply-input::placeholder {
    color: var(--text-muted);
  }

  .send-btn {
    width: 24px;
    height: 24px;
    color: var(--accent);
  }

  .tech-details {
    border-top: 1px dashed var(--border-default);
    padding-top: 8px;
    font-size: 11px;
    color: var(--text-muted);
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .tech-grid {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 3px 10px;
    align-items: baseline;
  }

  .tech-grid code {
    font-family: var(--font-mono);
    font-size: 10.5px;
    color: var(--text-secondary);
    overflow-wrap: anywhere;
  }

  .tech-log {
    display: flex;
    flex-direction: column;
    gap: 2px;
    border-top: 1px solid var(--border-subtle);
    padding-top: 5px;
  }

  .tech-log-item {
    font-size: 11px;
    color: var(--text-muted);
  }

  .muted {
    color: var(--text-muted);
  }
</style>
