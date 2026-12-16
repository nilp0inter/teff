import type {
  DecisionChoice,
  DiscussionView,
  DocumentView,
  EventView,
  ProposalView,
  RecoveryReceipt,
  RecoveryRequest,
} from "../api/types";
import type { ByteRange } from "../editor/offsets";
import { bodyFragmentFromAnchor } from "../editor/offsets";
import { badge, el, type Child } from "./dom";
import {
  compactSnippet,
  formatRange,
  formatSpan,
  fragmentText,
  shortHash,
  shortId,
} from "./format";
import {
  RECOVERY_MODE_LABELS,
  buildRecoveryRequest,
  describeRecoveryMode,
  describeRemainingQuarantine,
  type RecoveryModeKind,
} from "./recoveryForm";

export interface ReviewPanelCallbacks {
  getActor(): string;
  getSelection(): ByteRange | null;
  onAddComment(start: number, end: number, text: string): Promise<boolean>;
  onAddSuggestion(
    start: number,
    end: number,
    replacement: string,
    reason: string,
    comment: string | null,
  ): Promise<boolean>;
  onReply(discussionId: string, body: string): Promise<boolean>;
  onReopen(discussionId: string, body: string): Promise<boolean>;
  onResolve(discussionId: string): Promise<boolean>;
  onSuggest(
    discussionId: string,
    replacement: string,
    reason: string,
  ): Promise<boolean>;
  onReattach(
    discussionId: string,
    start: number,
    end: number,
    reason: string,
  ): Promise<boolean>;
  onDecide(
    discussionId: string,
    versionId: string,
    decision: DecisionChoice,
    seenVersions: string[],
  ): Promise<boolean>;
  onApply(discussionId: string): Promise<boolean>;
  onSelectDiscussion(discussionId: string): void;
  onSelectAnchor(discussion: DiscussionView): void;
  isDiscussionUnresolved(discussionId: string): boolean;
  isProposalUnresolved(proposalId: string): boolean;
  onRecover(request: RecoveryRequest): Promise<boolean>;
  getRecoveryReceipt(): RecoveryReceipt | null;
}

function describeEvent(event: EventView): string {
  const actor = event.actor ?? "unknown";
  switch (event.kind) {
    case "comment":
      return `comment by ${actor}: ${event.text ?? ""}`;
    case "reply":
      return `reply by ${actor}: ${event.text ?? ""}`;
    case "propose": {
      const effect = event.version?.effect ?? "";
      const reason =
        event.reason !== null && event.reason.trim().length > 0
          ? ` (${event.reason})`
          : "";
      return `suggestion by ${actor}: "${effect}"${reason}`;
    }
    case "decide": {
      const target = event.version ? ` on ${shortId(event.version.id)}` : "";
      return `${event.decision ?? "decision"} by ${actor}${target}`;
    }
    case "resolve":
      return `resolved by ${actor}`;
    case "reattach":
      return `reattached by ${actor}${
        event.reason ? `: ${event.reason}` : ""
      }`;
    default:
      return `${event.kind} by ${actor}${
        event.text ? `: ${event.text}` : ""
      }`;
  }
}

function eventBadgeKind(event: EventView): string {
  if (event.kind === "decide" && event.decision !== null) {
    return `decision-${event.decision}`;
  }
  return `event-${event.kind}`;
}

export class ReviewPanel {
  private readonly selectionHost: HTMLElement;
  private readonly bodyHost: HTMLElement;
  private readonly drafts = new Map<string, string>();
  private readonly openSections = new Set<string>();
  private readonly callbacks: ReviewPanelCallbacks;
  private view: DocumentView | null = null;
  private selection: ByteRange | null = null;
  private selectedDiscussionId: string | null = null;
  private recoveryHost: HTMLElement | null = null;
  private recoveryMode: RecoveryModeKind = "";
  private recoveryError = "";

  constructor(host: HTMLElement, callbacks: ReviewPanelCallbacks) {
    this.callbacks = callbacks;
    this.selectionHost = el("section", {
      class: "selection-card",
      "aria-label": "Selection actions",
    });
    this.bodyHost = el("div", { class: "review-body" });
    host.append(this.selectionHost, this.bodyHost);
  }

  render(
    view: DocumentView | null,
    selection: ByteRange | null,
    selectedDiscussionId: string | null,
  ): void {
    this.view = view;
    this.selection = selection;
    this.selectedDiscussionId = selectedDiscussionId;
    this.renderSelection();
    this.renderBody();
  }

  updateSelection(view: DocumentView | null, selection: ByteRange | null): void {
    this.view = view;
    this.selection = selection;
    this.renderSelection();
  }

  private actorReady(): boolean {
    return this.callbacks.getActor().trim().length > 0;
  }

  private inputValue(key: string): string {
    return this.drafts.get(key) ?? "";
  }

  private bindDraft<T extends HTMLInputElement | HTMLTextAreaElement>(
    control: T,
    key: string,
  ): T {
    control.value = this.inputValue(key);
    control.addEventListener("input", () => {
      this.drafts.set(key, control.value);
    });
    return control;
  }

  private async submitWithDrafts(
    keys: string[],
    action: () => Promise<boolean>,
  ): Promise<boolean> {
    const saved = new Map<string, string>();
    for (const key of keys) {
      const value = this.drafts.get(key);
      if (value !== undefined) saved.set(key, value);
      this.drafts.delete(key);
    }
    const ok = await action();
    if (!ok) {
      for (const [key, value] of saved) {
        this.drafts.set(key, value);
      }
    }
    return ok;
  }

  private async runAction(
    button: HTMLButtonElement,
    action: () => Promise<boolean>,
  ): Promise<void> {
    if (button.disabled) return;
    button.disabled = true;
    try {
      await action();
    } finally {
      if (button.isConnected) {
        button.disabled = false;
      }
    }
  }

  private details(
    openKey: string,
    title: string,
    ...children: Child[]
  ): HTMLDetailsElement {
    const details = el("details", { class: "disclosure" });
    const summary = el("summary", {}, title);
    details.append(
      summary,
      ...children.map((child) =>
        child === null || child === undefined || child === false ? "" : child,
      ),
    );
    if (this.openSections.has(openKey)) details.open = true;
    details.addEventListener("toggle", () => {
      if (details.open) this.openSections.add(openKey);
      else this.openSections.delete(openKey);
    });
    return details;
  }

  private field(labelText: string, control: HTMLElement): HTMLLabelElement {
    return el("label", { class: "field" }, el("span", {}, labelText), control);
  }

  private renderSelection(): void {
    this.selectionHost.replaceChildren();
    this.selectionHost.append(el("h2", {}, "Selection"));

    const view = this.view;
    if (view === null) {
      this.selectionHost.append(
        el("p", { class: "muted" }, "Open a Markdown document to start."),
      );
      return;
    }

    const range = this.callbacks.getSelection() ?? this.selection;
    const hasSelection =
      range !== null && range.end > range.start;
    if (range === null || !hasSelection) {
      this.selectionHost.append(
        el(
          "p",
          { class: "muted" },
          range === null
            ? "The editor selection is unavailable."
            : `Cursor at ${formatRange(range)}. Select body text to comment or suggest.`,
        ),
      );
    } else {
      const fragment = fragmentText(view.body, range);
      this.selectionHost.append(
        el(
          "p",
          { class: "selection-meta" },
          `${formatRange(range)} (${range.end - range.start} bytes)`,
        ),
        el(
          "pre",
          { class: "fragment-preview", title: fragment },
          compactSnippet(fragment, 240),
        ),
      );
    }

    if (!this.actorReady()) {
      this.selectionHost.append(
        el(
          "p",
          { class: "warning-inline" },
          "Enter an actor name in the header to add review activity.",
        ),
      );
    }
    if (view.ambiguous) {
      this.selectionHost.append(
        el(
          "p",
          { class: "warning-inline" },
          "Ambiguous Teff boundaries make this document read-only.",
        ),
      );
    }

    const baseDisabled = !hasSelection || !this.actorReady() || view.ambiguous;

    const commentInput = this.bindDraft(
      el("textarea", {
        rows: 3,
        placeholder: "Comment on the selected Markdown",
        "aria-label": "Comment text",
      }),
      "new-comment",
    );
    const commentError = el("span", { class: "form-error" });
    const commentButton = el(
      "button",
      {
        type: "button",
        class: "primary",
        disabled: baseDisabled,
      },
      "Add comment",
    );
    commentButton.addEventListener("click", () => {
      void this.runAction(commentButton, async () => {
        const activeRange = this.callbacks.getSelection();
        if (activeRange === null || activeRange.end <= activeRange.start) {
          commentError.textContent = "Select body text first.";
          return false;
        }
        const text = commentInput.value.trim();
        if (text.length === 0) {
          commentError.textContent = "Write a comment first.";
          return false;
        }
        commentError.textContent = "";
        const ok = await this.submitWithDrafts(["new-comment"], () =>
          this.callbacks.onAddComment(activeRange.start, activeRange.end, text),
        );
        if (!ok) commentError.textContent = "";
        return ok;
      });
    });

    const suggestionReplacement = this.bindDraft(
      el("textarea", {
        rows: 2,
        placeholder: "Replacement Markdown (may be empty to delete)",
        "aria-label": "Suggestion replacement",
      }),
      "new-suggestion-replacement",
    );
    const suggestionReason = this.bindDraft(
      el("input", {
        type: "text",
        placeholder: "Reason (optional)",
        "aria-label": "Suggestion reason",
      }),
      "new-suggestion-reason",
    );
    const suggestionComment = this.bindDraft(
      el("textarea", {
        rows: 2,
        placeholder: "Comment (optional)",
        "aria-label": "Suggestion comment",
      }),
      "new-suggestion-comment",
    );
    const suggestionError = el("span", { class: "form-error" });
    const suggestionButton = el(
      "button",
      {
        type: "button",
        class: "primary",
        disabled: baseDisabled,
      },
      "Create suggestion",
    );
    suggestionButton.addEventListener("click", () => {
      void this.runAction(suggestionButton, async () => {
        const activeRange = this.callbacks.getSelection();
        if (activeRange === null || activeRange.end <= activeRange.start) {
          suggestionError.textContent = "Select body text first.";
          return false;
        }
        suggestionError.textContent = "";
        const commentValue = suggestionComment.value.trim();
        const keys = [
          "new-suggestion-replacement",
          "new-suggestion-reason",
          "new-suggestion-comment",
        ];
        const ok = await this.submitWithDrafts(keys, () =>
          this.callbacks.onAddSuggestion(
            activeRange.start,
            activeRange.end,
            suggestionReplacement.value,
            suggestionReason.value.trim(),
            commentValue.length > 0 ? commentValue : null,
          ),
        );
        return ok;
      });
    });

    this.selectionHost.append(
      this.details(
        "new-comment",
        "Add comment on selection",
        this.field("Comment", commentInput),
        el("div", { class: "form-actions" }, commentButton, commentError),
      ),
      this.details(
        "new-suggestion",
        "Create suggestion on selection",
        this.field("Replacement", suggestionReplacement),
        this.field("Reason", suggestionReason),
        this.field("Comment", suggestionComment),
        el("div", { class: "form-actions" }, suggestionButton, suggestionError),
      ),
    );
  }

  private renderBody(): void {
    this.bodyHost.replaceChildren();
    const view = this.view;
    if (view === null) {
      this.recoveryHost = null;
      this.bodyHost.append(
        el(
          "p",
          { class: "empty-state" },
          "Open a Markdown document to load its review threads.",
        ),
      );
      return;
    }

    this.recoveryHost = el("div", { class: "recovery-host" });
    this.bodyHost.append(this.recoveryHost);
    this.renderRecovery(view);
    this.bodyHost.append(this.renderDocumentHealth(view));

    const discussionsSection = el("section", { class: "discussions" });
    discussionsSection.append(
      el(
        "h2",
        {},
        `Discussions (${view.discussions.length})`,
      ),
    );
    if (view.discussions.length === 0) {
      discussionsSection.append(
        el(
          "p",
          { class: "muted" },
          "No discussions in this document. Select body text to start one.",
        ),
      );
    } else {
      view.discussions.forEach((discussion, index) => {
        discussionsSection.append(
          this.renderDiscussion(
            view,
            discussion,
            index,
            discussion.id === this.selectedDiscussionId,
          ),
        );
      });
    }
    this.bodyHost.append(discussionsSection);
  }

  private shouldShowRecovery(view: DocumentView): boolean {
    return (
      !view.valid ||
      view.quarantine.commit_blocked ||
      view.quarantine.ordinary_writes_disabled ||
      view.quarantine.spans.length > 0
    );
  }

  private renderRecovery(view: DocumentView): void {
    const host = this.recoveryHost;
    if (host === null) return;
    host.replaceChildren();
    const receipt = this.callbacks.getRecoveryReceipt();
    const showControls = this.shouldShowRecovery(view);
    if (!showControls && receipt === null) return;
    const section = el("section", {
      class: "recovery-box",
      "aria-label": "Document recovery",
    });
    if (receipt !== null) {
      section.append(this.renderRecoveryReceipt(receipt));
    }
    if (showControls) {
      section.append(this.renderRecoveryControls(view));
    }
    host.append(section);
  }

  private renderRecoveryReceipt(receipt: RecoveryReceipt): HTMLElement {
    const box = el("div", { class: "recovery-receipt" });
    box.append(
      el("h2", {}, "Recovery receipt"),
      el("p", {}, `Mode: ${describeRecoveryMode(receipt.mode)}`),
      el("p", {}, `Target: ${receipt.target}`),
      el("p", {}, `Actor: ${receipt.actor}`),
      el("p", {}, `Reason: ${receipt.reason}`),
      el(
        "p",
        {},
        `Remaining quarantine: ${describeRemainingQuarantine(
          receipt.remaining_quarantine,
        )}`,
      ),
    );
    const quarantine = receipt.remaining_quarantine;
    if (quarantine.spans.length > 0) {
      const list = el("ul", { class: "compact-list" });
      for (const region of quarantine.spans) {
        list.append(
          el("li", {}, `${region.kind}: ${formatSpan(region.span)}`),
        );
      }
      box.append(list);
    }
    if (quarantine.affected_discussions.length > 0) {
      box.append(
        el(
          "p",
          { class: "muted" },
          `Remaining affected discussions: ${quarantine.affected_discussions
            .map((id) => shortId(id))
            .join(", ")}`,
        ),
      );
    }
    return box;
  }

  private renderRecoveryControls(view: DocumentView): HTMLElement {
    const controls = el("div", { class: "recovery-controls" });
    controls.append(
      el("h2", {}, "Document recovery"),
      el(
        "p",
        { class: "warning-inline" },
        "Recovery never runs automatically. Choose a mode, choose its target commit or discussion, and enter a recovery actor and reason.",
      ),
    );

    const modeSelect = el("select", { "aria-label": "Recovery mode" });
    modeSelect.append(
      el(
        "option",
        {
          value: "",
          disabled: true,
          selected: this.recoveryMode === "",
        },
        "Choose recovery mode...",
      ),
    );
    const modes: Array<Exclude<RecoveryModeKind, "">> = [
      "restore_from_commit",
      "remove_discussion",
      "accept_current_bytes",
    ];
    for (const mode of modes) {
      modeSelect.append(
        el(
          "option",
          {
            value: mode,
            selected: this.recoveryMode === mode,
          },
          RECOVERY_MODE_LABELS[mode],
        ),
      );
    }
    modeSelect.value = this.recoveryMode;
    modeSelect.addEventListener("change", () => {
      this.recoveryMode = modeSelect.value as RecoveryModeKind;
      this.recoveryError = "";
      if (this.view !== null) this.renderRecovery(this.view);
    });
    controls.append(this.field("Recovery mode", modeSelect));

    if (this.recoveryMode === "restore_from_commit") {
      const commitInput = this.bindDraft(
        el("input", {
          type: "text",
          placeholder: "Commit SHA",
          "aria-label": "Target commit",
          spellcheck: "false",
        }),
        "recovery:commit",
      );
      controls.append(this.field("Target commit", commitInput));
    } else if (
      this.recoveryMode === "remove_discussion" ||
      this.recoveryMode === "accept_current_bytes"
    ) {
      const discussionSelect = el("select", {
        "aria-label": "Target discussion",
      });
      discussionSelect.append(
        el("option", { value: "" }, "Choose discussion..."),
      );
      for (const discussion of view.discussions) {
        discussionSelect.append(
          el(
            "option",
            { value: discussion.id },
            `${shortId(discussion.id)} | ${discussion.health} | ${
              discussion.summary
            }`,
          ),
        );
      }
      const savedDiscussion = this.inputValue("recovery:discussion");
      discussionSelect.value = savedDiscussion;
      if (discussionSelect.value !== savedDiscussion) {
        discussionSelect.value = "";
      }
      discussionSelect.addEventListener("change", () => {
        this.drafts.set("recovery:discussion", discussionSelect.value);
      });
      controls.append(this.field("Target discussion", discussionSelect));
      if (view.discussions.length === 0) {
        controls.append(
          el(
            "p",
            { class: "muted" },
            "No discussions are listed as recovery targets.",
          ),
        );
      }
    } else {
      controls.append(
        el(
          "p",
          { class: "muted" },
          "Choose a recovery mode to select its target.",
        ),
      );
    }

    const actorInput = this.bindDraft(
      el("input", {
        type: "text",
        placeholder: "Recovery actor",
        "aria-label": "Recovery actor",
      }),
      "recovery:actor",
    );
    const reasonInput = this.bindDraft(
      el("textarea", {
        rows: 3,
        placeholder: "Why is this recovery necessary?",
        "aria-label": "Recovery reason",
      }),
      "recovery:reason",
    );
    const errorLine = el(
      "span",
      { class: "form-error", role: "alert" },
      this.recoveryError,
    );
    const recoverButton = el(
      "button",
      { type: "button", class: "danger" },
      "Recover document",
    );
    recoverButton.addEventListener("click", () => {
      const validation = buildRecoveryRequest({
        mode: this.recoveryMode,
        commit: this.inputValue("recovery:commit"),
        discussionId: this.inputValue("recovery:discussion"),
        actor: this.inputValue("recovery:actor"),
        reason: this.inputValue("recovery:reason"),
      });
      if (!validation.ok) {
        this.recoveryError = validation.error.message;
        errorLine.textContent = validation.error.message;
        return;
      }
      this.recoveryError = "";
      const keys = [
        "recovery:actor",
        "recovery:reason",
        "recovery:commit",
        "recovery:discussion",
      ];
      const saved = new Map<string, string>();
      for (const key of keys) {
        const value = this.drafts.get(key);
        if (value !== undefined) saved.set(key, value);
        this.drafts.delete(key);
      }
      const savedMode = this.recoveryMode;
      this.recoveryMode = "";
      void this.runAction(recoverButton, async () => {
        const ok = await this.callbacks.onRecover(validation.request);
        if (!ok) {
          for (const [key, value] of saved) this.drafts.set(key, value);
          this.recoveryMode = savedMode;
        }
        return ok;
      });
    });

    controls.append(
      this.field("Recovery actor", actorInput),
      this.field("Recovery reason", reasonInput),
      el("div", { class: "form-actions" }, recoverButton, errorLine),
    );
    return controls;
  }

  private renderDocumentHealth(view: DocumentView): HTMLElement {
    const section = el("section", { class: "doc-health" });
    const badges = el(
      "div",
      { class: "badges" },
      badge(view.valid ? "valid" : "invalid", view.valid ? "ok" : "danger"),
      badge(view.outcome, view.valid ? "ok" : "danger"),
      view.has_stale ? badge("desync", "warn") : null,
      view.ambiguous ? badge("ambiguous", "danger") : null,
      view.quarantine.commit_blocked ? badge("commit blocked", "danger") : null,
    );
    section.append(
      badges,
      el(
        "p",
        { class: "muted" },
        `revision ${view.revision} | body ${view.body.length} chars | raw ${view.raw_bytes} bytes | token ${shortId(
          view.content_token,
          10,
        )}`,
      ),
    );

    if (
      view.quarantine.commit_blocked ||
      view.quarantine.ordinary_writes_disabled ||
      view.quarantine.spans.length > 0
    ) {
      const quarantine = el("div", { class: "warning-box" });
      quarantine.append(el("strong", {}, "Quarantine"));
      const notes: string[] = [];
      if (view.quarantine.commit_blocked) notes.push("commit blocked");
      if (view.quarantine.ordinary_writes_disabled) {
        notes.push("ordinary writes disabled");
      }
      if (view.quarantine.preserved_raw_document) {
        notes.push("raw bytes preserved");
      }
      if (notes.length > 0) {
        quarantine.append(el("p", {}, notes.join("; ")));
      }
      if (view.quarantine.affected_discussions.length > 0) {
        quarantine.append(
          el(
            "p",
            {},
            `Affected discussions: ${view.quarantine.affected_discussions
              .map((id) => shortId(id))
              .join(", ")}`,
          ),
        );
      }
      if (view.quarantine.spans.length > 0) {
        const spans = el("ul", { class: "compact-list" });
        for (const region of view.quarantine.spans) {
          spans.append(
            el(
              "li",
              {},
              `${region.kind}: ${formatSpan(region.span)}`,
            ),
          );
        }
        quarantine.append(spans);
      }
      section.append(quarantine);
    }

    if (view.diagnostics.length > 0) {
      const list = el("ul", { class: "diagnostics" });
      for (const diagnostic of view.diagnostics) {
        const location =
          diagnostic.span !== null ? ` (${formatSpan(diagnostic.span)})` : "";
        const discussion =
          diagnostic.discussion_id !== null
            ? ` [discussion ${shortId(diagnostic.discussion_id)}]`
            : "";
        list.append(
          el(
            "li",
            { class: `diag diag-${diagnostic.severity}` },
            `${diagnostic.severity}: ${diagnostic.kind} - ${diagnostic.message}${location}${discussion}`,
          ),
        );
      }
      section.append(list);
    }

    if (view.conflicts.length > 0) {
      const conflicts = el("div", { class: "conflict-box" });
      conflicts.append(el("strong", {}, "Independent acceptance conflicts"));
      for (const conflict of view.conflicts) {
        conflicts.append(
          el(
            "p",
            { class: "muted" },
            `Occurrence ${shortId(conflict.occurrence)} has no automatic winner.`,
          ),
        );
        for (const effect of conflict.effects) {
          conflicts.append(
            el(
              "p",
              { class: "effect-line" },
              el("code", {}, effect.effect === "" ? "(delete)" : effect.effect),
              ` contributors: ${effect.contributors.join(", ") || "unknown"}`,
            ),
          );
        }
      }
      section.append(conflicts);
    }

    return section;
  }

  private renderDiscussion(
    view: DocumentView,
    discussion: DiscussionView,
    index: number,
    selected: boolean,
  ): HTMLElement {
    const actorReady = this.actorReady();
    const unresolvedInRendered = this.callbacks.isDiscussionUnresolved(
      discussion.id,
    );
    const expectedFragment = bodyFragmentFromAnchor(view.body, discussion.anchor);
    const start = discussion.anchor.marker_endpoint - discussion.anchor.byte_length;
    const classes = ["discussion-card"];
    if (selected) classes.push("is-selected");
    if (!discussion.synced) classes.push("is-desynced");
    if (discussion.health === "bad") classes.push("is-bad");
    if (discussion.thread_status === "resolved") classes.push("is-resolved");
    const card = el("article", {
      class: classes.join(" "),
      "data-discussion-id": discussion.id,
    });

    const title = el(
      "button",
      { type: "button", class: "link-button discussion-title" },
      `#${index + 1} ${discussion.summary}`,
    );
    title.addEventListener("click", () => {
      this.callbacks.onSelectDiscussion(discussion.id);
    });

    const selectAnchorButton = el(
      "button",
      {
        type: "button",
        class: "small",
        disabled: expectedFragment === null,
        title:
          expectedFragment === null
            ? "Anchor range is outside the current body"
            : "Select this discussion range in the editor",
      },
      "Select range",
    );
    selectAnchorButton.addEventListener("click", () => {
      this.callbacks.onSelectAnchor(discussion);
    });

    card.append(
      el(
        "header",
        { class: "discussion-header" },
        title,
        el(
          "div",
          { class: "badges" },
          badge(discussion.thread_status, `status-${discussion.thread_status}`),
          badge(discussion.health, `health-${discussion.health}`),
          discussion.synced ? null : badge("desynced", "warn"),
          discussion.opaque_quarantined ? badge("quarantined", "danger") : null,
          unresolvedInRendered
            ? badge("unresolved in rendered view", "warn")
            : null,
        ),
        selectAnchorButton,
      ),
      el(
        "p",
        { class: "meta-line", title: discussion.occurrence },
        `occurrence ${shortId(discussion.occurrence)} | anchor bytes ${start}-${discussion.anchor.marker_endpoint}`,
      ),
      el(
        "pre",
        { class: "fragment-preview" },
        expectedFragment === null
          ? "(anchor fragment is unavailable in the current body)"
          : compactSnippet(expectedFragment, 180),
      ),
    );

    if (unresolvedInRendered) {
      card.append(
        el(
          "div",
          { class: "warning-box" },
          el("strong", {}, "Anchor unresolved in rendered view"),
          el(
            "p",
            {},
            "The anchor text is ambiguous or cannot be mapped uniquely in the rendered document. Switch to Source mode or reattach the discussion.",
          ),
        ),
      );
    }

    if (!discussion.synced) {
      card.append(
        el(
          "div",
          { class: "warning-box" },
          el("strong", {}, "Target desynchronized"),
          el(
            "p",
            {},
            `expected sha1 ${shortHash(discussion.anchor.expected_sha1)}, actual ${
              discussion.actual_sha1 === null
                ? "unknown"
                : shortHash(discussion.actual_sha1)
            }. Apply is refused until the discussion is reattached.`,
          ),
        ),
      );
    }

    if (discussion.opaque_quarantined || discussion.health === "bad") {
      card.append(
        el(
          "div",
          { class: "warning-box" },
          el(
            "strong",
            {},
            "Corrupt or quarantined discussion metadata",
          ),
          el(
            "p",
            {},
            "Original bytes are preserved; edits to this record are refused.",
          ),
        ),
      );
    }

    if (discussion.root !== null) {
      const rootMismatch =
        discussion.computed_root !== null &&
        discussion.computed_root !== discussion.root;
      card.append(
        el(
          "p",
          {
            class: "meta-line",
            title: `stored root ${discussion.root}; computed root ${
              discussion.computed_root ?? "unknown"
            }`,
          },
          `root ${shortHash(discussion.root)} | computed ${shortHash(
            discussion.computed_root,
          )} | marker ${formatSpan(discussion.marker_span)} | definition ${formatSpan(
            discussion.definition_span,
          )}`,
        ),
      );
      if (rootMismatch) {
        card.append(
          el(
            "p",
            { class: "form-error" },
            "Stored Merkle root does not match the computed root.",
          ),
        );
      }
    }

    if (discussion.conflict !== null) {
      const conflictBox = el("div", { class: "conflict-box" });
      conflictBox.append(el("strong", {}, "Acceptance conflict"));
      for (const effect of discussion.conflict.effects) {
        conflictBox.append(
          el(
            "p",
            { class: "effect-line" },
            el("code", {}, effect.effect === "" ? "(delete)" : effect.effect),
            ` contributors: ${effect.contributors.join(", ") || "unknown"}`,
          ),
        );
      }
      conflictBox.append(
        el(
          "p",
          { class: "muted" },
          "Independent incompatible acceptances have no automatic winner.",
        ),
      );
      card.append(conflictBox);
    }

    if (discussion.events.length > 0) {
      const events = el("ul", { class: "event-list" });
      for (const event of discussion.events) {
        events.append(
          el(
            "li",
            { class: "event-item", title: event.id },
            badge(event.kind, eventBadgeKind(event)),
            el(
              "span",
              { class: "event-text" },
              describeEvent(event),
            ),
          ),
        );
      }
      card.append(
        this.details(
          `events:${discussion.id}`,
          `History (${discussion.events.length})`,
          events,
        ),
      );
    }

    if (discussion.proposals.length > 0) {
      const proposalsSection = el("section", { class: "proposals" });
      proposalsSection.append(el("h3", {}, "Proposals"));
      const otherVersionIds = (versionId: string): string[] =>
        discussion.proposals
          .filter((proposal) => proposal.version.id !== versionId)
          .map((proposal) => proposal.version.id);
      for (const proposal of discussion.proposals) {
        proposalsSection.append(
          this.renderProposal(discussion, proposal, actorReady, otherVersionIds),
        );
      }
      card.append(proposalsSection);
    }

    const hasAccepted = discussion.proposals.some(
      (proposal) => proposal.verdict === "accepted",
    );
    if (hasAccepted) {
      const applyDisabled =
        !discussion.synced ||
        discussion.health !== "clean" ||
        discussion.conflict !== null;
      const applyButton = el(
        "button",
        {
          type: "button",
          class: "primary",
          disabled: applyDisabled,
          title: applyDisabled
            ? discussion.conflict !== null
              ? "Resolve the acceptance conflict first"
              : !discussion.synced
                ? "Target is desynchronized; reattach before applying"
                : "Discussion metadata is not clean"
            : "Apply the accepted suggestion effect to the body",
        },
        "Apply accepted effect",
      );
      applyButton.addEventListener("click", () => {
        void this.runAction(applyButton, () =>
          this.callbacks.onApply(discussion.id),
        );
      });
      card.append(el("div", { class: "apply-row" }, applyButton));
    }

    const actions = el("div", { class: "discussion-actions" });

    if (discussion.thread_status !== "resolved") {
      const resolveButton = el(
        "button",
        {
          type: "button",
          class: "small",
          disabled: !actorReady,
        },
        "Resolve",
      );
      resolveButton.addEventListener("click", () => {
        void this.runAction(resolveButton, () =>
          this.callbacks.onResolve(discussion.id),
        );
      });
      actions.append(resolveButton);
    }

    const replyKey = `reply:${discussion.id}`;
    const replyInput = this.bindDraft(
      el("textarea", {
        rows: 2,
        placeholder: "Reply in this thread",
        "aria-label": `Reply to ${discussion.summary}`,
      }),
      replyKey,
    );
    const replyError = el("span", { class: "form-error" });
    const replyButton = el(
      "button",
      { type: "button", disabled: !actorReady },
      "Send reply",
    );
    replyButton.addEventListener("click", () => {
      void this.runAction(replyButton, async () => {
        const body = replyInput.value.trim();
        if (body.length === 0) {
          replyError.textContent = "Write a reply first.";
          return false;
        }
        replyError.textContent = "";
        return this.submitWithDrafts([replyKey], () =>
          this.callbacks.onReply(discussion.id, body),
        );
      });
    });
    actions.append(
      this.details(
        `reply:${discussion.id}`,
        "Reply",
        this.field("Reply", replyInput),
        el("div", { class: "form-actions" }, replyButton, replyError),
      ),
    );

    if (discussion.thread_status === "resolved") {
      const reopenKey = `reopen:${discussion.id}`;
      const reopenInput = this.bindDraft(
        el("textarea", {
          rows: 2,
          placeholder: "Reply that reopens the resolved thread",
          "aria-label": `Reopen ${discussion.summary}`,
        }),
        reopenKey,
      );
      const reopenError = el("span", { class: "form-error" });
      const reopenButton = el(
        "button",
        { type: "button", disabled: !actorReady },
        "Reopen with reply",
      );
      reopenButton.addEventListener("click", () => {
        void this.runAction(reopenButton, async () => {
          const body = reopenInput.value.trim();
          if (body.length === 0) {
            reopenError.textContent = "Write a reply first.";
            return false;
          }
          reopenError.textContent = "";
          return this.submitWithDrafts([reopenKey], () =>
            this.callbacks.onReopen(discussion.id, body),
          );
        });
      });
      actions.append(
        this.details(
          `reopen:${discussion.id}`,
          "Reopen with reply",
          this.field("Reply", reopenInput),
          el("div", { class: "form-actions" }, reopenButton, reopenError),
        ),
      );
    }

    const suggestReplacementKey = `suggest-replacement:${discussion.id}`;
    const suggestReasonKey = `suggest-reason:${discussion.id}`;
    const suggestReplacement = this.bindDraft(
      el("textarea", {
        rows: 2,
        placeholder: "Replacement Markdown (may be empty to delete)",
        "aria-label": "Suggestion revision replacement",
      }),
      suggestReplacementKey,
    );
    const suggestReason = this.bindDraft(
      el("input", {
        type: "text",
        placeholder: "Reason (optional)",
        "aria-label": "Suggestion revision reason",
      }),
      suggestReasonKey,
    );
    const suggestError = el("span", { class: "form-error" });
    const suggestButton = el(
      "button",
      { type: "button", disabled: !actorReady },
      "Add proposal revision",
    );
    suggestButton.addEventListener("click", () => {
      void this.runAction(suggestButton, async () => {
        suggestError.textContent = "";
        const keys = [suggestReplacementKey, suggestReasonKey];
        return this.submitWithDrafts(keys, () =>
          this.callbacks.onSuggest(
            discussion.id,
            suggestReplacement.value,
            suggestReason.value.trim(),
          ),
        );
      });
    });
    actions.append(
      this.details(
        `suggest:${discussion.id}`,
        "Suggest revision",
        this.field("Replacement", suggestReplacement),
        this.field("Reason", suggestReason),
        el("div", { class: "form-actions" }, suggestButton, suggestError),
      ),
    );

    const reattachReasonKey = `reattach-reason:${discussion.id}`;
    const reattachReason = this.bindDraft(
      el("input", {
        type: "text",
        placeholder: "Why is the anchor moving?",
        "aria-label": "Reattach reason",
      }),
      reattachReasonKey,
    );
    const reattachError = el("span", { class: "form-error" });
    const reattachButton = el(
      "button",
      { type: "button", disabled: !actorReady },
      "Reattach to selection",
    );
    reattachButton.addEventListener("click", () => {
      void this.runAction(reattachButton, async () => {
        const activeRange = this.callbacks.getSelection();
        if (activeRange === null || activeRange.end <= activeRange.start) {
          reattachError.textContent = "Select the new body range first.";
          return false;
        }
        const reason = reattachReason.value.trim();
        if (reason.length === 0) {
          reattachError.textContent = "An explicit reason is required.";
          return false;
        }
        reattachError.textContent = "";
        return this.submitWithDrafts([reattachReasonKey], () =>
          this.callbacks.onReattach(
            discussion.id,
            activeRange.start,
            activeRange.end,
            reason,
          ),
        );
      });
    });
    actions.append(
      this.details(
        `reattach:${discussion.id}`,
        "Reattach to selection",
        el(
          "p",
          { class: "muted" },
          "Select the replacement body range in the editor, then enter a reason.",
        ),
        this.field("Reason", reattachReason),
        el("div", { class: "form-actions" }, reattachButton, reattachError),
      ),
    );

    card.append(actions);
    return card;
  }

  private renderProposal(
    discussion: DiscussionView,
    proposal: ProposalView,
    actorReady: boolean,
    otherVersionIds: (versionId: string) => string[],
  ): HTMLElement {
    const unresolvedInRendered = this.callbacks.isProposalUnresolved(
      proposal.version.id,
    );
    const classes = ["proposal", `verdict-${proposal.verdict}`];
    if (proposal.superseded) classes.push("is-superseded");
    if (proposal.rejected) classes.push("is-rejected");
    const box = el("div", { class: classes.join(" ") });
    box.append(
      el(
        "div",
        { class: "proposal-header" },
        badge(proposal.verdict, `verdict-${proposal.verdict}`),
        proposal.superseded ? badge("superseded", "warn") : null,
        proposal.rejected ? badge("rejected", "danger") : null,
        unresolvedInRendered
          ? badge("unresolved in rendered view", "warn")
          : null,
        el(
          "span",
          { class: "meta-line", title: proposal.version.id },
          `v${proposal.version.revision} | ${shortId(proposal.version.id)}`,
        ),
      ),
      el(
        "p",
        { class: "meta-line" },
        `anchor bytes ${
          proposal.version.anchor.marker_endpoint -
          proposal.version.anchor.byte_length
        }-${proposal.version.anchor.marker_endpoint}`,
      ),
      el(
        "pre",
        { class: "effect-preview" },
        proposal.version.effect === ""
          ? "(delete selection)"
          : proposal.version.effect,
      ),
    );
    if (unresolvedInRendered) {
      box.append(
        el(
          "p",
          { class: "warning-inline" },
          "Suggestion anchor is unresolved in rendered view; use Source mode or reattach.",
        ),
      );
    }
    if (proposal.accept_contributors.length > 0) {
      box.append(
        el(
          "p",
          { class: "meta-line" },
          `accepted by: ${proposal.accept_contributors.join(", ")}`,
        ),
      );
    }
    const decisions = el("div", { class: "decision-row" });
    const choices: Array<[DecisionChoice, string]> = [
      ["accept", "Accept"],
      ["reject", "Reject"],
      ["withdraw", "Withdraw"],
    ];
    for (const [decision, label] of choices) {
      const button = el(
        "button",
        {
          type: "button",
          class: "small",
          disabled: !actorReady,
          title: `Record ${decision} for this exact proposal version`,
        },
        label,
      );
      button.addEventListener("click", () => {
        void this.runAction(button, () =>
          this.callbacks.onDecide(
            discussion.id,
            proposal.version.id,
            decision,
            otherVersionIds(proposal.version.id),
          ),
        );
      });
      decisions.append(button);
    }
    box.append(decisions);
    return box;
  }
}
