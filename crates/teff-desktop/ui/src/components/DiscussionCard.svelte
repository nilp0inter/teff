<script lang="ts">
  import {
    AlertTriangle,
    Check,
    CornerDownLeft,
    Link2,
    MoreHorizontal,
    Pencil,
    RotateCcw,
    Send,
    SmilePlus,
    Sparkles,
    Trash,
    UserCheck,
    UserPlus,
    X,
  } from "@lucide/svelte";
  import { tick } from "svelte";
  import type { DiscussionView, ProposalView } from "../api/types";
  import { bodyFragmentFromAnchor, isProposalApplied } from "../editor/offsets";
  import { canResolve, needsAttention, type TeffStore } from "../state/appStore.svelte";
  import { compactSnippet } from "../ui/format";
  import {
    formatTimestamp,
    messages,
    sameActor,
    type ConversationMessage,
    type MessageActionKind,
  } from "../ui/conversation";
  import MentionInput from "./MentionInput.svelte";
  import ReviewText from "./ReviewText.svelte";

  interface Props {
    store: TeffStore;
    discussion: DiscussionView;
    selected: boolean;
  }

  let { store, discussion, selected }: Props = $props();

  const quickReactions = ["👍", "❤️", "🎉", "👀"] as const;

  let menuOpen = $state(false);
  let messagePopover = $state<{ id: string; kind: "react" | "assign" } | null>(null);
  let replyInput = $state<HTMLTextAreaElement | null>(null);
  let editInput = $state<HTMLTextAreaElement | null>(null);
  let confirmDeleteButton = $state<HTMLButtonElement | null>(null);
  let editingId = $state<string | null>(null);
  let assignee = $state("");
  let editText = $state("");
  let deletingId = $state<string | null>(null);
  let messageBusyId = $state<string | null>(null);
  let submitting = $state(false);
  let card: HTMLElement;

  const replyText = $derived(store.replyDrafts[discussion.id] ?? "");
  const readOnly = $derived(
    store.interactionMode === "viewing" || store.view?.ambiguous === true ||
      discussion.health === "bad" || discussion.opaque_quarantined,
  );
  const resolvable = $derived(
    store.view !== null && canResolve(store.view.body, discussion),
  );
  const anchorExcerpt = $derived(
    store.view !== null
      ? bodyFragmentFromAnchor(store.view.body, discussion.anchor)
      : null,
  );
  const conversationMessages = $derived(messages(discussion));
  const proposalChoices = $derived(store.proposalChoices(discussion));
  const focusedProposal = $derived(store.activeProposal(discussion));
  const pendingProposals = $derived(
    proposalChoices.filter((proposal) => proposal.verdict === "pending"),
  );
  const isResolved = $derived(discussion.thread_status === "resolved");
  const hasSuggestions = $derived(discussion.proposals.length > 0);
  const canEditSuggestion = $derived(
    !readOnly && !isResolved && discussion.synced &&
      discussion.health === "clean" && discussion.conflict === null &&
      (pendingProposals.length > 0 || focusedProposal?.verdict === "opposed" ||
        (proposalChoices.length === 0 && conversationMessages.length > 0)),
  );
  const actionsDisabled = $derived(store.busy || messageBusyId !== null);

  $effect(() => {
    if (!menuOpen && messagePopover === null) return;
    const onPointerDown = (event: MouseEvent): void => {
      if (
        event.target instanceof Element &&
        event.target.closest("[data-card-menu]") !== null
      ) {
        return;
      }
      menuOpen = false;
      messagePopover = null;
    };
    const onKey = (event: KeyboardEvent): void => {
      if (event.key !== "Escape") return;
      menuOpen = false;
      messagePopover = null;
    };
    window.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onKey);
    };
  });

  const primaryActor = $derived.by(() => {
    const first = discussion.events.find((event) => event.actor !== null);
    return first?.actor ?? "Reviewer";
  });

  const primaryActorDisplay = $derived(store.displayActor(primaryActor));

  const actorInitials = $derived(
    primaryActorDisplay
      .trim()
      .replace(/^@/, "")
      .split(/\s+/)
      .slice(0, 2)
      .map((part) => part[0] ?? "")
      .join("")
      .toUpperCase() || "R",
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
      (event) => event.kind === "propose" && event.version?.id === proposal.version.id,
    );
    return match?.reason && match.reason.trim().length > 0 ? match.reason : null;
  }

  function eventActorForProposal(proposal: ProposalView): string {
    const match = discussion.events.find(
      (event) => event.kind === "propose" && event.version?.id === proposal.version.id,
    );
    return match?.actor ?? primaryActor;
  }

  function isoTime(ms: number | null): string {
    if (ms === null) return "";
    const date = new Date(ms);
    return Number.isNaN(date.getTime()) ? "" : date.toISOString();
  }

  async function selectCard(): Promise<void> {
    store.selectDiscussion(discussion.id);
    if (!readOnly) {
      await tick();
      replyInput?.focus({ preventScroll: true });
    } else {
      card.focus({ preventScroll: true });
    }
  }

  function handleCardKey(event: KeyboardEvent): void {
    if (event.isComposing || event.altKey || event.metaKey || event.ctrlKey) return;
    if (event.target !== card) return;
    switch (event.key.toLowerCase()) {
      case "r":
      case "enter":
        void selectCard();
        break;
      case "e":
        if (resolvable && !readOnly && !store.busy) {
          void store.resolveDiscussion(discussion.id);
        }
        break;
      case "u":
      case "escape":
        store.selectDiscussion(null);
        store.getEditor()?.focus();
        break;
      case "j":
      case "k": {
        const cards = Array.from(
          card.closest(".cards-stack")!.querySelectorAll<HTMLElement>(".card"),
        );
        const next = cards[cards.indexOf(card) + (event.key.toLowerCase() === "j" ? 1 : -1)];
        const id = next?.dataset["cardDiscussionId"];
        if (next && id) {
          store.selectDiscussion(id);
          next.focus({ preventScroll: true });
        }
        break;
      }
      default:
        return;
    }
    event.preventDefault();
  }

  async function sendReply(): Promise<void> {
    const text = replyText.trim();
    if (text.length === 0 || submitting) return;
    submitting = true;
    try {
      const ok = await store.replyToDiscussion(discussion.id, text);
      if (ok) card?.focus({ preventScroll: true });
    } finally {
      submitting = false;
    }
  }

  async function runMessageAction(
    messageId: string,
    kind: MessageActionKind,
    value: string,
  ): Promise<boolean> {
    if (messageBusyId !== null || store.busy) return false;
    messageBusyId = messageId;
    try {
      return await store.messageAction(discussion.id, messageId, kind, value);
    } finally {
      messageBusyId = null;
    }
  }

  async function toggleReaction(
    message: ConversationMessage,
    name: string,
  ): Promise<void> {
    await runMessageAction(message.id, "react", name);
  }

  async function addReaction(
    message: ConversationMessage,
    name: string,
  ): Promise<void> {
    const ok = await runMessageAction(message.id, "react", name);
    if (ok) {
      messagePopover = null;
      await tick();
      card?.focus({ preventScroll: true });
    }
  }

  async function assignMessage(
    message: ConversationMessage,
    person: string,
  ): Promise<void> {
    const ok = await runMessageAction(message.id, "assign", person);
    if (ok) {
      messagePopover = null;
      await tick();
      card?.focus({ preventScroll: true });
    }
  }

  function toggleMessagePopover(messageId: string, kind: "react" | "assign"): void {
    menuOpen = false;
    if (
      messagePopover !== null && messagePopover.id === messageId &&
      messagePopover.kind === kind
    ) {
      messagePopover = null;
      return;
    }
    assignee = "";
    messagePopover = { id: messageId, kind };
  }

  async function startEdit(message: ConversationMessage): Promise<void> {
    messagePopover = null;
    deletingId = null;
    editingId = message.id;
    editText = message.text;
    await tick();
    editInput?.focus({ preventScroll: true });
  }

  function cancelEdit(): void {
    editingId = null;
    editText = "";
    void tick().then(() => card?.focus({ preventScroll: true }));
  }

  async function saveEdit(message: ConversationMessage): Promise<void> {
    const text = editText.trim();
    if (text.length === 0 || text === message.text.trim() || messageBusyId !== null) {
      return;
    }
    const ok = await runMessageAction(message.id, "edit", text);
    if (ok) {
      editingId = null;
      editText = "";
      await tick();
      card?.focus({ preventScroll: true });
    }
  }

  async function askDelete(message: ConversationMessage): Promise<void> {
    messagePopover = null;
    editingId = null;
    deletingId = message.id;
    await tick();
    confirmDeleteButton?.focus();
  }

  function cancelDelete(): void {
    deletingId = null;
    void tick().then(() => card?.focus({ preventScroll: true }));
  }

  async function confirmDelete(message: ConversationMessage): Promise<void> {
    if (deletingId !== message.id) return;
    const ok = await runMessageAction(message.id, "delete", "");
    if (ok) {
      deletingId = null;
      await tick();
      card?.focus({ preventScroll: true });
    }
  }

  function startReattach(): void {
    store.reattachingDiscussionId = discussion.id;
  }

  function startSuggestionEdit(): void {
    menuOpen = false;
    store.selectDiscussion(discussion.id);
    const target = focusedProposal?.verdict === "pending"
      ? focusedProposal
      : pendingProposals[0] ?? undefined;
    void store.editSuggestion(discussion, target);
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<article
  bind:this={card}
  tabindex="-1"
  class="card"
  class:is-selected={selected}
  class:is-resolved={isResolved}
  class:is-desync={!discussion.synced}
  data-card-discussion-id={discussion.id}
  onkeydown={handleCardKey}
  onclick={(event) => {
    if (event.target instanceof Element &&
        event.target.closest("button, form, input, textarea, select, a, [data-card-menu]")) return;
    void selectCard();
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
        <span class="author-name" title={primaryActor}>{primaryActorDisplay}</span>
        <span class="thread-kind">
          {#if isResolved}
            Resolved
          {:else if pendingProposals.length > 0}
            Suggestion
          {:else if proposalChoices.length}
            Suggestion
          {:else if discussion.thread_status === "reopened"}
            Reopened
          {:else}
            Comment
          {/if}
        </span>
      </div>
    </div>

    <div class="header-actions">
      {#if isResolved && !readOnly}
        <button
          type="button"
          class="icon-btn card-icon"
          title="Reopen discussion"
          aria-label="Reopen discussion"
          disabled={store.busy}
          onclick={() => void store.replyToDiscussion(discussion.id, "")}
        >
          <RotateCcw size={15} />
        </button>
      {:else if resolvable && !readOnly}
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

      {#if canEditSuggestion}
      <div class="menu-wrap" data-card-menu>
        <button
          type="button"
          class="icon-btn card-icon"
          title="More actions"
          aria-label="More discussion actions"
          onclick={() => {
            messagePopover = null;
            menuOpen = !menuOpen;
          }}
        >
          <MoreHorizontal size={15} />
        </button>

        {#if menuOpen}
          <div class="dropdown-menu" role="menu">
            <button type="button" class="menu-item" role="menuitem" onclick={startSuggestionEdit}>
              <Sparkles size={13} />
              <span>{pendingProposals.length > 0 ? "Edit suggestion" : "Suggest edit"}</span>
            </button>
          </div>
        {/if}
      </div>
      {/if}
    </div>
  </header>

  {#if anchorExcerpt !== null && anchorExcerpt.length > 0 && pendingProposals.length === 0}
    <button
      type="button"
      class="quoted-excerpt"
      title="Jump to anchored text"
      onclick={(event) => {
        event.stopPropagation();
        void selectCard();
      }}
    >
      <ReviewText inline text={compactSnippet(anchorExcerpt, 110)} />
    </button>
  {/if}

  {#if !discussion.synced}
    <div class="inline-callout callout-warn">
      <div class="callout-head">
        <AlertTriangle size={13} />
        <span>The original text changed</span>
      </div>
      <p>Choose the passage this conversation refers to. Old suggestions cannot change the new text.</p>
      {#if store.reattachingDiscussionId === discussion.id}
        <p class="callout-next">
          Select the updated text and click Move here.
        </p>
      {:else}
        <button
          type="button"
          class="btn btn-sm"
          disabled={readOnly}
          onclick={(event) => {
            event.stopPropagation();
            startReattach();
          }}
        >
          <Link2 size={12} />
          <span>Choose text</span>
        </button>
      {/if}
    </div>
  {/if}

  {#if discussion.conflict !== null || focusedProposal?.verdict === "opposed"}
    <div class="inline-callout callout-danger">
      <div class="callout-head">
        <AlertTriangle size={13} />
        <span>Conflicting edits need a decision</span>
      </div>
      <p>
        {#if discussion.conflict}
          Reviewers chose different changes. Compare them here and agree on the wording in a reply.
        {:else}
          One reviewer accepted this change and another rejected it. Discuss the wording in a reply.
        {/if}
      </p>
      <div class="proposal-actions">
        <button
          type="button"
          class="btn btn-sm"
          disabled={readOnly || !discussion.synced ||
            discussion.health !== "clean" || store.busy}
          onclick={(event) => {
            event.stopPropagation();
            void store.suggestOnAnchor(discussion);
          }}
        >
          <Sparkles size={12} />
          <span>Suggest new wording</span>
        </button>
        {#if resolvable && !readOnly}
          <button type="button" class="btn btn-sm" disabled={store.busy}
            onclick={(event) => {
              event.stopPropagation();
              void store.resolveDiscussion(discussion.id);
            }}>
            Resolve conversation
          </button>
        {/if}
      </div>
      {#if discussion.conflict}
      <div class="conflict-options">
        {#each discussion.conflict.effects as effect}
          {@const matching = proposalChoices.find(
            (proposal) => proposal.version.effect === effect.effect,
          )}
          {#if matching !== undefined}
            <button
              type="button"
              class="conflict-option"
              onclick={(event) => {
                event.stopPropagation();
                store.selectProposal(discussion.id, matching.version.id);
              }}
            >
              <span class="conflict-effect-text">
                <ReviewText inline text={effect.effect === "" ? "(delete text)" : compactSnippet(effect.effect, 80)} />
              </span>
              <span class="muted">
                chosen by {effect.contributors.map((c) => store.displayActor(c)).join(", ")}
              </span>
            </button>
          {:else}
            <div class="conflict-option">
              <span class="conflict-effect-text">
                <ReviewText inline text={effect.effect === "" ? "(delete text)" : compactSnippet(effect.effect, 80)} />
              </span>
              <span class="muted">
                chosen by {effect.contributors.map((c) => store.displayActor(c)).join(", ")}
              </span>
            </div>
          {/if}
        {/each}
      </div>
      {/if}
    </div>
  {/if}

  {#if focusedProposal !== null}
    {@const proposal = focusedProposal}
    {@const reason = eventReasonForProposal(proposal)}
    {@const applied =
      store.view !== null &&
      isProposalApplied(store.view.body, discussion, proposal)}
    <div class="proposals-stack">
      {#if proposalChoices.length > 1}
        <div class="proposal-tabs" role="tablist" aria-label="Suggestions">
          {#each proposalChoices as choice, index (choice.version.id)}
            <button
              type="button"
              role="tab"
              class="proposal-tab"
              class:is-active={choice.version.id === proposal.version.id}
              aria-selected={choice.version.id === proposal.version.id}
              onclick={() => store.selectProposal(discussion.id, choice.version.id)}
            >
              Suggestion {index + 1}
            </button>
          {/each}
        </div>
      {/if}

      <div class="proposal-box verdict-{proposal.verdict}">
        <div class="proposal-top">
          <span class="proposal-verb">{applied ? "Applied" : proposalLabel(proposal)}</span>
          <span class="proposal-by" title={eventActorForProposal(proposal)}>by {store.displayActor(eventActorForProposal(proposal))}</span>
          {#if applied}
            <span class="verdict-pill verdict-accepted">applied</span>
          {:else if proposal.verdict === "rejected"}
            <span class="verdict-pill verdict-rejected">Rejected</span>
          {/if}
        </div>

        <div class="diff-preview">
          {#if !applied && anchorExcerpt && anchorExcerpt.length > 0}
            <span class="diff-del"><ReviewText inline text={anchorExcerpt} /></span>
          {/if}
          {#if proposal.version.effect.length > 0}
            <span class="diff-ins"><ReviewText inline text={proposal.version.effect} /></span>
          {:else}
            <span class="diff-empty">{applied ? "(text deleted)" : "(delete text)"}</span>
          {/if}
        </div>

        {#if reason}
          <div class="proposal-reason">
            <ReviewText text={reason} />
          </div>
        {/if}

        {#if proposal.accept_contributors.length > 0}
          <p class="accepted-by">
            Approved by {proposal.accept_contributors.join(", ")}
          </p>
        {/if}

        {#if !isResolved && !readOnly && (proposal.verdict === "pending" ||
            (proposal.verdict === "accepted" && !applied && !needsAttention(discussion)))}
          <div class="proposal-actions">
            <button
              type="button"
              class="btn btn-success btn-sm"
              disabled={store.busy || needsAttention(discussion)}
              title="Accept and apply this change to the document"
              onclick={() =>
                void store.decideProposal(discussion, proposal.version.id, "accept")}
            >
              <Check size={13} />
              <span>{proposal.verdict === "accepted" ? "Apply" : "Accept"}</span>
            </button>
            {#if proposal.verdict === "pending"}
            <button
              type="button"
              class="btn btn-sm"
              disabled={store.busy}
              title="Reject this suggestion"
              onclick={() =>
                void store.decideProposal(discussion, proposal.version.id, "reject")}
            >
              <X size={13} />
              <span>Reject</span>
            </button>
            {/if}
          </div>
        {/if}
      </div>
    </div>
  {/if}

  {#if conversationMessages.length > 0}
    <div class="thread-messages">
      {#each conversationMessages as message, idx (message.id)}
        {@const mine = message.actor === store.effectiveActor}
        {@const busy = messageBusyId === message.id}
        <div class="message" class:is-reply={idx > 0 || message.kind === "reply"}>
          {#if idx > 0 || message.kind === "reply"}
            <div class="message-author" title={message.actor}>{store.displayActor(message.actor)}</div>
          {/if}

          {#if editingId === message.id}
            <form
              class="edit-form"
              onsubmit={(event) => {
                event.preventDefault();
                void saveEdit(message);
              }}
            >
              <MentionInput
                bind:input={editInput}
                bind:value={editText}
                people={store.people}
                label="Edit message"
                placeholder="Edit message... (Ctrl+Enter to save)"
                rows={Math.min(5, Math.max(2, editText.split("\n").length))}
                disabled={busy || store.busy}
                onsubmit={() => void saveEdit(message)}
                oncancel={cancelEdit}
              />
              <div class="edit-actions">
                <button
                  type="submit"
                  class="btn btn-primary btn-sm"
                  disabled={actionsDisabled || editText.trim().length === 0}
                >
                  Save
                </button>
                <button
                  type="button"
                  class="btn btn-ghost btn-sm"
                  disabled={busy}
                  onclick={cancelEdit}
                >
                  Cancel
                </button>
              </div>
            </form>
          {:else}
            <div class="message-body">
              <ReviewText text={message.text} />
            </div>
          {/if}

          <div class="message-meta">
            {#if message.createdAt !== null}
              <time
                class="message-time"
                datetime={isoTime(message.createdAt)}
                title={formatTimestamp(message.createdAt)}
              >
                {formatTimestamp(message.createdAt)}
              </time>
            {/if}
            {#if message.edited}
              <span class="message-edited">edited</span>
            {/if}
            {#if message.assignee !== null}
              <span
                class="assignee-badge"
                class:is-me={sameActor(message.assignee, store.effectiveActor)}
              >
                <UserCheck size={11} />
                <span>Assigned to {message.assignee}</span>
              </span>
            {/if}
          </div>

          {#if message.reactions.length > 0}
            <div class="reactions" aria-label="Reactions">
              {#each message.reactions as reaction (reaction.name)}
                {@const reacted = reaction.actors.some((actor) =>
                  sameActor(actor, store.effectiveActor),
                )}
                {#if readOnly}
                  <span
                    class="reaction-pill"
                    class:is-mine={reacted}
                    title={reaction.actors.map((a) => store.displayActor(a)).join(", ")}
                  >
                    <span>{reaction.name}</span>
                    <span class="reaction-count">{reaction.count}</span>
                  </span>
                {:else}
                  <button
                    type="button"
                    class="reaction-pill"
                    class:is-mine={reacted}
                    aria-pressed={reacted}
                    title={reacted ? "Remove your reaction" : `React with ${reaction.name}`}
                    disabled={actionsDisabled}
                    onclick={() => void toggleReaction(message, reaction.name)}
                  >
                    <span>{reaction.name}</span>
                    <span class="reaction-count">{reaction.count}</span>
                  </button>
                {/if}
              {/each}
            </div>
          {/if}

          {#if selected && !readOnly && editingId !== message.id}
            {#if deletingId === message.id}
              <div class="delete-confirm" role="group" aria-label="Confirm delete message">
                <span>Delete this message?</span>
                <button
                  bind:this={confirmDeleteButton}
                  type="button"
                  class="btn btn-danger btn-sm"
                  disabled={actionsDisabled}
                  onclick={() => void confirmDelete(message)}
                >
                  <Trash size={12} />
                  <span>Delete</span>
                </button>
                <button
                  type="button"
                  class="btn btn-ghost btn-sm"
                  disabled={busy}
                  onclick={cancelDelete}
                >
                  Cancel
                </button>
              </div>
            {:else}
              <div class="message-actions">
                <div class="menu-wrap" data-card-menu>
                  <button
                    type="button"
                    class="message-action-btn"
                    title="React to this message"
                    aria-label="Add reaction"
                    aria-haspopup="menu"
                    aria-expanded={messagePopover?.id === message.id &&
                      messagePopover?.kind === "react"}
                    disabled={actionsDisabled}
                    onclick={() => toggleMessagePopover(message.id, "react")}
                  >
                    <SmilePlus size={12} />
                    <span>React</span>
                  </button>
                  {#if messagePopover?.id === message.id && messagePopover?.kind === "react"}
                    <div class="dropdown-menu message-menu" role="menu">
                      {#each quickReactions as reaction (reaction)}
                        {@const hasReaction =
                          message.reactions.find((item) => item.name === reaction)
                            ?.actors.some((actor) => sameActor(actor, store.effectiveActor)) ?? false}
                        <button
                          type="button"
                          class="menu-item"
                          role="menuitem"
                          disabled={actionsDisabled}
                          onclick={() => void addReaction(message, reaction)}
                        >
                          <span class="reaction-emoji">{reaction}</span>
                          <span>{hasReaction ? "Remove reaction" : "React"}</span>
                        </button>
                      {/each}
                    </div>
                  {/if}
                </div>

                <div class="menu-wrap" data-card-menu>
                  <button
                    type="button"
                    class="message-action-btn"
                    title="Assign this message"
                    aria-label="Assign message"
                    aria-haspopup="menu"
                    aria-expanded={messagePopover?.id === message.id &&
                      messagePopover?.kind === "assign"}
                    disabled={actionsDisabled}
                    onclick={() => toggleMessagePopover(message.id, "assign")}
                  >
                    <UserPlus size={12} />
                    <span>Assign</span>
                  </button>
                  {#if messagePopover?.id === message.id && messagePopover?.kind === "assign"}
                    <div class="dropdown-menu message-menu" role="menu">
                      <form class="assign-person" onsubmit={(event) => {
                        event.preventDefault();
                        if (assignee.trim()) void assignMessage(message, assignee.trim());
                      }}>
                        <input type="text" class="input" placeholder="Reviewer's name"
                          aria-label="Reviewer's name" bind:value={assignee} />
                        <button class="btn btn-sm" type="submit" disabled={!assignee.trim() || actionsDisabled}>Assign</button>
                      </form>
                      {#each store.people as person (person)}
                        <button
                          type="button"
                          class="menu-item"
                          role="menuitem"
                          disabled={actionsDisabled}
                          onclick={() => void assignMessage(message, person)}
                        >
                          <span>{person}</span>
                          {#if message.assignee !== null && sameActor(message.assignee, person)}
                            <Check size={12} />
                          {/if}
                        </button>
                      {/each}
                      {#if message.assignee !== null}
                        <div class="menu-sep"></div>
                        <button
                          type="button"
                          class="menu-item"
                          role="menuitem"
                          disabled={actionsDisabled}
                          onclick={() => void assignMessage(message, "")}
                        >
                          <span>Unassign</span>
                        </button>
                      {/if}
                    </div>
                  {/if}
                </div>

                {#if mine}
                  <button
                    type="button"
                    class="message-action-btn"
                    title="Edit message"
                    aria-label="Edit message"
                    disabled={actionsDisabled}
                    onclick={() => void startEdit(message)}
                  >
                    <Pencil size={12} />
                    <span>Edit</span>
                  </button>
                  <button
                    type="button"
                    class="message-action-btn"
                    title="Delete message"
                    aria-label="Delete message"
                    disabled={actionsDisabled}
                    onclick={() => void askDelete(message)}
                  >
                    <Trash size={12} />
                    <span>Delete</span>
                  </button>
                {/if}
              </div>
            {/if}
          {/if}
        </div>
      {/each}
    </div>
  {/if}

  {#if selected && !readOnly}
    <form
      class="reply-bar"
      onsubmit={(event) => {
        event.preventDefault();
        void sendReply();
      }}
    >
      <MentionInput
        bind:input={replyInput}
        value={replyText}
        oninput={(next) => {
          store.replyDrafts[discussion.id] = next;
        }}
        people={store.people}
        label={isResolved ? "Reply to reopen" : "Reply"}
        placeholder={isResolved
          ? "Reply to reopen... (Ctrl+Enter to send)"
          : "Reply... (Ctrl+Enter to send)"}
        rows={Math.min(5, Math.max(1, replyText.split("\n").length))}
        disabled={submitting}
        class="reply-input"
        onsubmit={() => void sendReply()}
        oncancel={() => card.focus({ preventScroll: true })}
      />
      {#if replyText.trim().length > 0}
        <button
          type="submit"
          class="icon-btn send-btn"
          title="Send reply (Ctrl+Enter)"
          aria-label={isResolved ? "Reopen discussion" : "Send reply"}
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

  .message-menu {
    left: 0;
    right: auto;
    min-width: 176px;
    max-height: 230px;
    overflow: auto;
  }

  .assign-person { display: flex; padding: 3px; }
  .assign-person input { min-width: 0; }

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

  .menu-item:hover:not(:disabled) {
    background: var(--bg-hover);
  }

  .menu-item:disabled {
    opacity: 0.48;
    cursor: not-allowed;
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

  .callout-next {
    font-size: 11.5px;
    opacity: 0.9;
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

  .conflict-options {
    display: flex;
    flex-direction: column;
    gap: 5px;
    width: 100%;
  }

  .conflict-option {
    display: flex;
    flex-direction: column;
    gap: 2px;
    width: 100%;
    padding: 5px 8px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--danger-border);
    background: var(--bg-paper);
    color: var(--text-primary);
    font-size: 12px;
    text-align: left;
  }

  button.conflict-option:hover {
    background: var(--bg-hover);
  }

  .conflict-effect-text {
    font-weight: 500;
    overflow-wrap: anywhere;
  }

  .proposals-stack {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .proposal-tabs {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }

  .proposal-tab {
    border: 1px solid var(--border-subtle);
    background: var(--bg-subtle);
    color: var(--text-secondary);
    border-radius: var(--radius-pill);
    padding: 2px 8px;
    font-size: 11.5px;
    line-height: 1.4;
  }

  .proposal-tab.is-active {
    background: var(--accent-soft);
    border-color: var(--accent-border);
    color: var(--accent);
    font-weight: 600;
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
    overflow-wrap: anywhere;
  }

  .proposal-reason :global(p) {
    margin: 0 0 0.4em;
  }

  .proposal-reason :global(p:last-child) {
    margin-bottom: 0;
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
    overflow-wrap: anywhere;
  }

  .message-body :global(p) {
    margin: 0 0 0.45em;
  }

  .message-body :global(p:last-child) {
    margin-bottom: 0;
  }

  .message-body :global(ul),
  .message-body :global(ol) {
    margin: 0.2em 0 0.45em;
    padding-left: 1.4em;
  }

  .message-body :global(pre) {
    margin: 0.4em 0;
    padding: 8px 10px;
    font-size: 12px;
  }

  .message-body :global(blockquote) {
    margin: 0.4em 0;
    padding: 0.2em 0 0.2em 0.8em;
  }

  .message-meta {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
    font-size: 11px;
  }

  .message-time {
    color: var(--text-muted);
  }

  .message-edited {
    color: var(--text-muted);
    font-style: italic;
  }

  .assignee-badge {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    padding: 1px 6px;
    border-radius: var(--radius-pill);
    border: 1px solid var(--border-subtle);
    background: var(--bg-subtle);
    color: var(--text-secondary);
    font-size: 11px;
  }

  .assignee-badge.is-me {
    background: var(--accent-soft);
    border-color: var(--accent-border);
    color: var(--accent);
  }

  .reactions {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }

  .reaction-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 7px;
    border-radius: var(--radius-pill);
    border: 1px solid var(--border-subtle);
    background: var(--bg-subtle);
    color: var(--text-secondary);
    font-size: 12px;
    line-height: 1.35;
  }

  button.reaction-pill {
    cursor: pointer;
  }

  button.reaction-pill:hover:not(:disabled) {
    background: var(--bg-hover);
    border-color: var(--border-default);
  }

  button.reaction-pill:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .reaction-pill.is-mine {
    background: var(--accent-soft);
    border-color: var(--accent-border);
    color: var(--accent);
  }

  .reaction-count {
    font-size: 11px;
    font-weight: 600;
    color: inherit;
  }

  .reaction-emoji {
    font-size: 14px;
    line-height: 1;
  }

  .message-actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 2px;
  }

  .message-action-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: none;
    background: transparent;
    padding: 2px 5px;
    border-radius: 4px;
    font-size: 11.5px;
    color: var(--text-muted);
    cursor: pointer;
  }

  .message-action-btn:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .message-action-btn:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }

  .delete-confirm {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    font-size: 12px;
    color: var(--danger);
  }

  .edit-form {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .edit-actions {
    display: flex;
    gap: 6px;
  }

  .reply-bar {
    display: flex;
    align-items: flex-end;
    gap: 4px;
    border-top: 1px solid var(--border-subtle);
    padding-top: 7px;
  }

  .reply-bar :global(.mention-field) {
    flex: 1 1 auto;
    min-width: 0;
    width: auto;
  }

  :global(textarea.reply-input) {
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
    resize: none;
    font-family: inherit;
    border: none;
    background: transparent;
    padding: 4px 2px;
    font-size: 12.5px;
    color: var(--text-primary);
    box-shadow: none;
  }

  :global(textarea.reply-input:focus) {
    outline: none;
    border: none;
    box-shadow: none;
  }

  :global(textarea.reply-input::placeholder) {
    color: var(--text-muted);
  }

  .send-btn {
    width: 24px;
    height: 24px;
    color: var(--accent);
  }

  .muted {
    color: var(--text-muted);
  }
</style>
