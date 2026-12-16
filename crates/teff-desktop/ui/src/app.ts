import type { TeffBackend } from "./api/backend";
import { toBackendError } from "./api/backend";
import type {
  DecisionChoice,
  DiscussionView,
  DocumentView,
  DocumentToken,
  GitCommitView,
  GitPushView,
  GitStatusView,
  RecoveryReceipt,
  RecoveryRequest,
  ResolveSemanticConflictsRequest,
  SemanticConflictPlan,
  SemanticMergeRequest,
  SemanticMergeView,
} from "./api/types";
import { computeBodyEdits } from "./editor/edits";
import { TeffEditor } from "./editor/editor";
import type { ByteRange } from "./editor/offsets";
import { badge, el } from "./ui/dom";
import {
  dirname,
  formatRange,
  joinRepoFilePath,
  normalizePath,
  parsePathLines,
  relativePathWithin,
  shortId,
} from "./ui/format";
import {
  GitPanel,
  type GitPanelActions,
  type GitPanelModel,
} from "./ui/gitPanel";
import {
  ReviewPanel,
  type ReviewPanelCallbacks,
} from "./ui/reviewPanel";
import { describeRemainingQuarantine } from "./ui/recoveryForm";

type NoticeKind = "info" | "success" | "error";
type EditorMode = "rendered" | "source" | "public";
type SidebarTab = "review" | "git";

interface PendingSemanticConflict {
  repoPath: string;
  request: SemanticMergeRequest;
  view: SemanticMergeView;
}

function readStorage(key: string, fallback: string): string {
  try {
    return localStorage.getItem(key) ?? fallback;
  } catch {
    return fallback;
  }
}

function writeStorage(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Storage is a convenience; in-memory state remains authoritative.
  }
}

export class TeffApp {
  private readonly backend: TeffBackend;
  private readonly pathInput: HTMLInputElement;
  private readonly actorInput: HTMLInputElement;
  private readonly openButton: HTMLButtonElement;
  private readonly reloadButton: HTMLButtonElement;
  private readonly headerStatus: HTMLElement;
  private readonly noticeArea: HTMLElement;
  private readonly editorHost: HTMLElement;
  private readonly publicView: HTMLPreElement;
  private readonly editTab: HTMLButtonElement;
  private readonly sourceTab: HTMLButtonElement;
  private readonly publicTab: HTMLButtonElement;
  private readonly formatToolbar: HTMLElement;
  private readonly reviewTab: HTMLButtonElement;
  private readonly gitTab: HTMLButtonElement;
  private readonly reviewHost: HTMLElement;
  private readonly gitHost: HTMLElement;
  private readonly statusBar: HTMLElement;
  private readonly editor: TeffEditor;
  private readonly reviewPanel: ReviewPanel;
  private readonly gitPanel: GitPanel;

  private view: DocumentView | null = null;
  private documentPath = "";
  private actor = readStorage("teff.actor", "local-user");
  private repoPath = readStorage("teff.repoPath", "");
  private remote = readStorage("teff.remote", "origin");
  private commitMessage = "";
  private commitPathsText = "";
  private autoCommitPaths = "";
  private gitStatus: GitStatusView | null = null;
  private gitStatusError: string | null = null;
  private lastCommit: GitCommitView | null = null;
  private lastRecoveryReceipt: RecoveryReceipt | null = null;
  private lastSemanticMerge: SemanticMergeView | null = null;
  private pendingSemanticConflict: PendingSemanticConflict | null = null;
  private lastPush: GitPushView | null = null;
  private busy = false;
  private busyLabel = "";
  private editBusy = false;
  private editorMode: EditorMode = "rendered";
  private selectedDiscussionId: string | null = null;
  private selection: ByteRange | null = null;
  private unresolvedDiscussionIds = new Set<string>();
  private unresolvedProposalIds = new Set<string>();
  private generation = 0;
  private confirmedBody = "";
  private syncRequested = false;
  private syncLoop: Promise<boolean> | null = null;

  constructor(root: HTMLElement, backend: TeffBackend) {
    this.backend = backend;
    this.pathInput = el("input", {
      type: "text",
      id: "document-path",
      placeholder: "/path/to/note.md",
      "aria-label": "Markdown document path",
      spellcheck: "false",
    });
    this.pathInput.value = readStorage("teff.lastDocument", "");
    this.actorInput = el("input", {
      type: "text",
      id: "actor-input",
      placeholder: "actor",
      "aria-label": "Review actor",
    });
    this.actorInput.value = this.actor;

    this.openButton = el(
      "button",
      { type: "button", class: "primary" },
      "Open",
    );
    this.reloadButton = el("button", { type: "button" }, "Reload");
    this.headerStatus = el("div", {
      class: "header-status",
      "aria-live": "polite",
    });
    this.noticeArea = el("div", {
      class: "notice-area",
      "aria-live": "polite",
    });
    this.editorHost = el("div", { class: "editor-host" });
    this.publicView = el("pre", {
      class: "public-view",
      hidden: true,
      "aria-label": "Public Markdown view",
    });
    this.editTab = el(
      "button",
      { type: "button", class: "tab is-active", role: "tab" },
      "Rendered",
    );
    this.sourceTab = el(
      "button",
      { type: "button", class: "tab", role: "tab" },
      "Source",
    );
    this.publicTab = el(
      "button",
      { type: "button", class: "tab", role: "tab" },
      "Public view",
    );
    this.formatToolbar = el("div", {
      class: "format-toolbar",
      role: "toolbar",
      "aria-label": "Markdown formatting",
      hidden: true,
    });
    this.reviewTab = el(
      "button",
      { type: "button", class: "tab is-active", role: "tab" },
      "Review",
    );
    this.gitTab = el(
      "button",
      { type: "button", class: "tab", role: "tab" },
      "Git",
    );
    this.reviewHost = el("div", { class: "review-host", role: "tabpanel" });
    this.gitHost = el("div", {
      class: "git-host",
      role: "tabpanel",
      hidden: true,
    });
    this.statusBar = el("footer", {
      class: "status-bar",
      "aria-live": "polite",
    });

    const topbar = el(
      "header",
      { class: "topbar" },
      el(
        "div",
        { class: "brand" },
        el("h1", {}, "Teff"),
        el("span", {}, "Offline Markdown review"),
      ),
      el(
        "div",
        { class: "doc-bar" },
        this.pathInput,
        this.openButton,
        this.reloadButton,
      ),
      el(
        "label",
        { class: "actor-field" },
        el("span", {}, "Actor"),
        this.actorInput,
      ),
      this.headerStatus,
    );

    const editorPane = el(
      "section",
      { class: "editor-pane" },
      el(
        "div",
        { class: "pane-toolbar" },
        el(
          "div",
          { class: "tab-row", role: "tablist" },
          this.editTab,
          this.sourceTab,
          this.publicTab,
        ),
        this.formatToolbar,
      ),
      el(
        "div",
        { class: "editor-surface" },
        this.editorHost,
        this.publicView,
      ),
      this.statusBar,
    );

    const sidebar = el(
      "aside",
      { class: "sidebar" },
      el(
        "div",
        { class: "sidebar-tabs", role: "tablist" },
        this.reviewTab,
        this.gitTab,
      ),
      el("div", { class: "sidebar-scroll" }, this.reviewHost, this.gitHost),
    );

    root.replaceChildren(
      el("div", { class: "app-shell" }, topbar, this.noticeArea, el("main", { class: "workspace" }, editorPane, sidebar)),
    );

    this.editor = new TeffEditor({
      container: this.editorHost,
      initialBody: "",
      initialMode: "rendered",
      onChange: () => this.handleEditorChange(),
      onSelectionChange: (range) => this.handleSelectionChange(range),
      onMappingError: (message) => this.showNotice("error", message),
    });
    this.editor.setEditable(false);
    this.populateFormatToolbar();
    this.formatToolbar.hidden = this.editorMode !== "rendered";

    const reviewCallbacks: ReviewPanelCallbacks = {
      getActor: () => this.actor,
      getSelection: () => this.selection,
      onAddComment: (start, end, text) =>
        this.handleAddComment(start, end, text),
      onAddSuggestion: (start, end, replacement, reason, comment) =>
        this.handleAddSuggestion(start, end, replacement, reason, comment),
      onReply: (discussionId, body) => this.handleReply(discussionId, body),
      onReopen: (discussionId, body) => this.handleReopen(discussionId, body),
      onResolve: (discussionId) => this.handleResolve(discussionId),
      onSuggest: (discussionId, replacement, reason) =>
        this.handleSuggest(discussionId, replacement, reason),
      onReattach: (discussionId, start, end, reason) =>
        this.handleReattach(discussionId, start, end, reason),
      onDecide: (discussionId, versionId, decision, seenVersions) =>
        this.handleDecide(discussionId, versionId, decision, seenVersions),
      onApply: (discussionId) => this.handleApply(discussionId),
      onSelectDiscussion: (discussionId) =>
        this.handleSelectDiscussion(discussionId),
      onSelectAnchor: (discussion) => this.handleSelectAnchor(discussion),
      isDiscussionUnresolved: (discussionId) =>
        this.unresolvedDiscussionIds.has(discussionId),
      isProposalUnresolved: (proposalId) =>
        this.unresolvedProposalIds.has(proposalId),
      onRecover: (request) => this.handleRecover(request),
      getRecoveryReceipt: () => this.lastRecoveryReceipt,
    };
    this.reviewPanel = new ReviewPanel(this.reviewHost, reviewCallbacks);

    const gitActions: GitPanelActions = {
      onRepoPathChange: (value) => {
        this.repoPath = value;
        writeStorage("teff.repoPath", value);
      },
      onRemoteChange: (value) => {
        this.remote = value;
        writeStorage("teff.remote", value);
      },
      onCommitMessageChange: (value) => {
        this.commitMessage = value;
      },
      onCommitPathsChange: (value) => {
        this.commitPathsText = value;
      },
      onRefreshStatus: () => this.refreshGitStatus(),
      onCommit: () => this.commitSigned(),
      onFetchMerge: () => this.fetchAndMerge(),
      onPush: () => this.pushMain(),
      onResolveSemantic: (plans) => this.resolveSemanticConflicts(plans),
      onDiscardSemantic: () => {
        this.pendingSemanticConflict = null;
        this.renderGitPanel();
      },
    };
    this.gitPanel = new GitPanel(this.gitHost, this.gitModel(), gitActions);

    this.openButton.addEventListener("click", () => {
      void this.openDocument(this.pathInput.value);
    });
    this.reloadButton.addEventListener("click", () => {
      void this.reloadDocument();
    });
    this.pathInput.addEventListener("keydown", (event) => {
      if (event.key === "Enter") {
        event.preventDefault();
        void this.openDocument(this.pathInput.value);
      }
    });
    this.actorInput.addEventListener("input", () => {
      this.actor = this.actorInput.value;
      writeStorage("teff.actor", this.actor);
    });
    this.actorInput.addEventListener("change", () => {
      this.actor = this.actorInput.value;
      writeStorage("teff.actor", this.actor);
      this.reviewPanel.render(
        this.view,
        this.selection,
        this.selectedDiscussionId,
      );
    });
    this.editTab.addEventListener("click", () =>
      this.setEditorMode("rendered"),
    );
    this.sourceTab.addEventListener("click", () =>
      this.setEditorMode("source"),
    );
    this.publicTab.addEventListener("click", () =>
      this.setEditorMode("public"),
    );
    this.reviewTab.addEventListener("click", () => this.setSidebarTab("review"));
    this.gitTab.addEventListener("click", () => this.setSidebarTab("git"));
    this.editorHost.addEventListener("click", (event) => {
      const target = event.target;
      if (!(target instanceof Element)) return;
      const pin = target.closest(".teff-discussion-pin");
      if (!(pin instanceof HTMLElement)) return;
      const id = pin.dataset["discussionId"];
      if (id === undefined || this.view === null) return;
      const discussion = this.view.discussions.find(
        (candidate) => candidate.id === id,
      );
      if (discussion !== undefined) {
        this.handleSelectAnchor(discussion);
      }
    });

    this.renderAll();
  }

  private populateFormatToolbar(): void {
    const addButton = (
      label: string,
      title: string,
      action: () => boolean,
    ): void => {
      const button = el(
        "button",
        { type: "button", class: "small", title },
        label,
      );
      button.addEventListener("click", () => {
        action();
        this.editor.focus();
      });
      this.formatToolbar.append(button);
    };
    addButton("B", "Bold (Mod-B)", () => this.editor.toggleMark("strong"));
    addButton("I", "Italic (Mod-I)", () => this.editor.toggleMark("em"));
    addButton("`", "Inline code (Mod-`)", () => this.editor.toggleMark("code"));
    addButton("H1", "Heading 1", () =>
      this.editor.setBlock("heading", { level: 1 }),
    );
    addButton("H2", "Heading 2", () =>
      this.editor.setBlock("heading", { level: 2 }),
    );
    addButton("P", "Paragraph", () => this.editor.setBlock("paragraph"));
    addButton("List", "Bullet list", () =>
      this.editor.toggleList("bullet_list"),
    );
    addButton("1.", "Numbered list", () =>
      this.editor.toggleList("ordered_list"),
    );
    addButton("Code", "Code block", () =>
      this.editor.setBlock("code_block", { params: "" }),
    );
    addButton("Quote", "Blockquote", () => this.editor.toggleBlockquote());
    this.formatToolbar.append(el("span", { class: "format-sep" }));
    const linkInput = el("input", {
      type: "url",
      placeholder: "https://...",
      "aria-label": "Link URL",
    });
    const linkButton = el(
      "button",
      { type: "button", class: "small", title: "Apply link to selection" },
      "Link",
    );
    linkButton.addEventListener("click", () => {
      this.editor.setLink(linkInput.value);
      this.editor.focus();
    });
    const unlinkButton = el(
      "button",
      { type: "button", class: "small", title: "Remove link from selection" },
      "Unlink",
    );
    unlinkButton.addEventListener("click", () => {
      this.editor.setLink(null);
      this.editor.focus();
    });
    this.formatToolbar.append(linkInput, linkButton, unlinkButton);
  }

  private requireActor(): string | null {
    const actor = this.actor.trim();
    if (actor.length === 0) {
      this.showNotice(
        "error",
        "Enter an actor name in the header before adding review activity.",
      );
      return null;
    }
    return actor;
  }

  private showNotice(kind: NoticeKind, message: string): void {
    const closeButton = el(
      "button",
      {
        type: "button",
        class: "notice-close",
        "aria-label": "Dismiss notice",
      },
      "x",
    );
    closeButton.addEventListener("click", () => {
      this.noticeArea.replaceChildren();
    });
    this.noticeArea.replaceChildren(
      el(
        "div",
        {
          class: `notice notice-${kind}`,
          role: kind === "error" ? "alert" : "status",
        },
        el("span", { class: "notice-text" }, message),
        closeButton,
      ),
    );
  }

  private showError(error: unknown): void {
    const backendError = toBackendError(error);
    this.showNotice(
      "error",
      `${backendError.code}: ${backendError.message}`,
    );
  }

  private setBusy(busy: boolean, label = ""): void {
    this.busy = busy;
    this.busyLabel = label;
    this.renderHeaderStatus();
    this.renderGitPanel();
    this.updateStatusBar();
  }

  private renderHeaderStatus(): void {
    const statusNodes: Node[] = [];
    if (this.busy) {
      statusNodes.push(badge(this.busyLabel || "working", "busy"));
    }
    if (this.editBusy) {
      statusNodes.push(badge("saving edit", "busy"));
    }
    if (this.view === null) {
      statusNodes.push(el("span", { class: "muted" }, "No document open"));
    } else {
      const view = this.view;
      statusNodes.push(
        badge(view.valid ? "valid" : "invalid", view.valid ? "ok" : "danger"),
        badge(`rev ${view.revision}`, "neutral"),
        badge(`token ${shortId(view.content_token, 8)}`, "neutral"),
      );
      if (view.has_stale) statusNodes.push(badge("desync", "warn"));
      if (view.ambiguous) statusNodes.push(badge("read-only", "danger"));
    }
    this.headerStatus.replaceChildren(...statusNodes);
    this.openButton.disabled = this.busy;
    this.reloadButton.disabled = this.busy || this.documentPath.length === 0;
  }

  private renderPublicView(): void {
    this.publicView.textContent =
      this.view === null
        ? "No document open."
        : this.view.public_markdown;
  }

  private updateStatusBar(): void {
    const parts: string[] = [];
    if (this.busy && this.busyLabel.length > 0) parts.push(this.busyLabel);
    if (this.editBusy) parts.push("saving direct edit...");
    if (this.view === null) {
      parts.push("no document");
    } else {
      parts.push(`mode: ${this.editorMode}`);
      if (this.selection !== null) {
        parts.push(`selection ${formatRange(this.selection)}`);
      }
    }
    this.statusBar.textContent = parts.join(" | ");
  }

  private renderAll(): void {
    this.renderHeaderStatus();
    this.renderPublicView();
    this.updateStatusBar();
    this.reviewPanel.render(this.view, this.selection, this.selectedDiscussionId);
    this.renderGitPanel();
  }

  private setEditorMode(mode: EditorMode): void {
    if (this.editorMode === mode) return;
    this.editorMode = mode;
    const rendered = mode === "rendered";
    const source = mode === "source";
    const publicMode = mode === "public";
    this.editTab.classList.toggle("is-active", rendered);
    this.sourceTab.classList.toggle("is-active", source);
    this.publicTab.classList.toggle("is-active", publicMode);
    this.editTab.setAttribute("aria-selected", String(rendered));
    this.sourceTab.setAttribute("aria-selected", String(source));
    this.publicTab.setAttribute("aria-selected", String(publicMode));
    this.formatToolbar.hidden = !rendered;
    this.editorHost.hidden = publicMode;
    this.publicView.hidden = !publicMode;
    if (!publicMode) {
      this.editor.setMode(mode);
      this.editor.setEditable(this.view !== null && !this.view.ambiguous);
      this.applyUnresolved(this.editor.getUnresolvedAnchors());
      this.selection = this.editor.getSelectionRange();
      this.reviewPanel.render(
        this.view,
        this.selection,
        this.selectedDiscussionId,
      );
    }
    this.updateStatusBar();
  }

  private applyUnresolved(unresolved: {
    discussions: string[];
    proposals: string[];
  }): void {
    this.unresolvedDiscussionIds = new Set(unresolved.discussions);
    this.unresolvedProposalIds = new Set(unresolved.proposals);
  }

  private setSidebarTab(tab: SidebarTab): void {
    const review = tab === "review";
    this.reviewTab.classList.toggle("is-active", review);
    this.gitTab.classList.toggle("is-active", !review);
    this.reviewTab.setAttribute("aria-selected", String(review));
    this.gitTab.setAttribute("aria-selected", String(!review));
    this.reviewHost.hidden = !review;
    this.gitHost.hidden = review;
    if (!review && this.repoPath.trim().length > 0 && this.gitStatus === null && !this.busy) {
      void this.refreshGitStatus();
    }
  }

  private gitModel(): GitPanelModel {
    return {
      repoPath: this.repoPath,
      remote: this.remote,
      documentPath: this.documentPath,
      commitMessage: this.commitMessage,
      commitPathsText: this.commitPathsText,
      status: this.gitStatus,
      statusError: this.gitStatusError,
      lastCommit: this.lastCommit,
      lastSemanticMerge: this.lastSemanticMerge,
      pendingSemanticConflict: this.pendingSemanticConflict?.view ?? null,
      lastPush: this.lastPush,
      busy: this.busy,
    };
  }

  private renderGitPanel(): void {
    this.gitPanel.update(this.gitModel());
  }

  private handleEditorChange(): void {
    if (this.view === null) return;
    this.updateStatusBar();
    void this.scheduleSync();
  }

  private handleSelectionChange(range: ByteRange | null): void {
    this.selection = range;
    this.reviewPanel.updateSelection(this.view, range);
    this.updateStatusBar();
  }

  private scheduleSync(): Promise<boolean> {
    if (this.view === null) return Promise.resolve(true);
    this.syncRequested = true;
    if (this.syncLoop === null) {
      this.syncLoop = (async () => {
        let ok = true;
        while (this.syncRequested) {
          this.syncRequested = false;
          ok = await this.runSyncOnce();
          if (!ok) {
            this.syncRequested = false;
            break;
          }
        }
        return ok;
      })().finally(() => {
        this.syncLoop = null;
      });
    }
    return this.syncLoop;
  }

  private async runSyncOnce(): Promise<boolean> {
    const view = this.view;
    if (view === null) return true;
    const generation = this.generation;
    const currentBody = this.editor.getBody();
    if (currentBody === this.confirmedBody) return true;
    const edits = computeBodyEdits(this.confirmedBody, currentBody);
    if (edits.length === 0) {
      this.confirmedBody = currentBody;
      return true;
    }
    this.editBusy = true;
    this.renderHeaderStatus();
    this.updateStatusBar();
    try {
      const next = await this.backend.directEdit(
        view.path,
        view.content_token,
        { edits },
      );
      if (generation !== this.generation) return false;
      this.applyView(next, false);
      return true;
    } catch (error) {
      if (generation !== this.generation) return false;
      const backendError = toBackendError(error);
      this.showNotice(
        "error",
        `Edit rejected [${backendError.code}]: ${backendError.message}`,
      );
      if (this.editor.getBody() !== this.confirmedBody) {
        this.editor.replaceBody(this.confirmedBody);
      }
      return false;
    } finally {
      if (generation === this.generation) {
        this.editBusy = false;
        this.renderHeaderStatus();
        this.updateStatusBar();
      }
    }
  }

  private async flushDirectEdits(): Promise<boolean> {
    if (this.view === null) return true;
    if (this.syncLoop === null && this.editor.getBody() === this.confirmedBody) {
      return true;
    }
    const ok = await this.scheduleSync();
    if (!ok) return false;
    return this.editor.getBody() === this.confirmedBody;
  }

  private applyView(next: DocumentView, syncEditorBody: boolean): void {
    this.view = next;
    this.confirmedBody = next.body;
    if (syncEditorBody && this.editor.getBody() !== next.body) {
      this.editor.replaceBody(next.body);
    }
    this.editor.setEditable(!next.ambiguous);
    if (
      this.selectedDiscussionId !== null &&
      !next.discussions.some(
        (discussion) => discussion.id === this.selectedDiscussionId,
      )
    ) {
      this.selectedDiscussionId = null;
    }
    const unresolved = this.editor.updateDecorations(
      next,
      this.selectedDiscussionId,
    );
    this.applyUnresolved(unresolved);
    this.selection = this.editor.getSelectionRange();
    this.reviewPanel.render(next, this.selection, this.selectedDiscussionId);
    this.renderHeaderStatus();
    this.renderPublicView();
    this.updateStatusBar();
  }

  private async performLoad(path: string, mode: "open" | "reload"): Promise<boolean> {
    const generation = ++this.generation;
    this.syncRequested = false;
    this.setBusy(true, mode === "open" ? "Opening document..." : "Reloading document...");
    try {
      const view =
        mode === "open"
          ? await this.backend.openDocument(path)
          : await this.backend.reloadDocument(path);
      if (generation !== this.generation) return false;
      this.documentPath = view.path;
      this.pathInput.value = view.path;
      writeStorage("teff.lastDocument", view.path);
      if (mode === "open") {
        this.selectedDiscussionId = null;
      }
      this.lastRecoveryReceipt = null;
      this.applyView(view, true);
      await this.suggestDefaultRepoPaths();
      this.showNotice(
        "success",
        `${mode === "open" ? "Opened" : "Reloaded"} ${view.path} (revision ${view.revision}).`,
      );
      return true;
    } catch (error) {
      if (generation === this.generation) this.showError(error);
      return false;
    } finally {
      if (generation === this.generation) this.setBusy(false);
    }
  }

  private async openDocument(rawPath: string): Promise<void> {
    const path = rawPath.trim();
    if (path.length === 0) {
      this.showNotice("error", "Enter a Markdown document path.");
      return;
    }
    if (this.busy) return;
    await this.flushDirectEdits();
    await this.performLoad(path, "open");
  }

  private async reloadDocument(): Promise<void> {
    if (this.documentPath.length === 0) {
      this.showNotice("error", "Open a Markdown document first.");
      return;
    }
    if (this.busy) return;
    await this.flushDirectEdits();
    await this.performLoad(this.documentPath, "reload");
  }

  private async suggestDefaultRepoPaths(): Promise<void> {
    const docPath = this.documentPath;
    if (docPath.length === 0) return;
    if (this.repoPath.trim().length === 0) {
      const candidate = dirname(docPath);
      try {
        this.repoPath = normalizePath(
          await this.backend.gitRepoRoot(candidate),
        );
      } catch {
        this.repoPath = candidate;
      }
      writeStorage("teff.repoPath", this.repoPath);
    }
    if (
      (this.commitPathsText.trim().length === 0 ||
        this.commitPathsText === this.autoCommitPaths) &&
      this.repoPath.trim().length > 0
    ) {
      let root = this.repoPath.trim();
      try {
        root = normalizePath(await this.backend.gitRepoRoot(root));
      } catch {
        // Keep the typed path; Git status will report repository errors.
      }
      const relative = relativePathWithin(root, docPath);
      this.commitPathsText =
        relative !== null && relative.length > 0 ? relative : docPath;
      this.autoCommitPaths = this.commitPathsText;
    }
    this.renderGitPanel();
  }

  private async runDocumentAction(
    busyLabel: string,
    action: (view: DocumentView) => Promise<DocumentView>,
    successMessage: string,
  ): Promise<boolean> {
    if (this.busy) return false;
    const flushed = await this.flushDirectEdits();
    if (!flushed) return false;
    const current = this.view;
    if (current === null) {
      this.showNotice("error", "Open a Markdown document first.");
      return false;
    }
    this.setBusy(true, busyLabel);
    try {
      const next = await action(current);
      this.applyView(next, true);
      this.showNotice("success", successMessage);
      return true;
    } catch (error) {
      this.showError(error);
      return false;
    } finally {
      this.setBusy(false);
    }
  }

  private async handleRecover(request: RecoveryRequest): Promise<boolean> {
    if (this.busy) return false;
    const flushed = await this.flushDirectEdits();
    if (!flushed) return false;
    const current = this.view;
    if (current === null) {
      this.showNotice("error", "Open a Markdown document first.");
      return false;
    }
    this.setBusy(true, "Recovering document...");
    try {
      const result = await this.backend.recoverDocument(
        current.path,
        current.content_token,
        request,
      );
      this.lastRecoveryReceipt = result.receipt;
      this.applyView(result.document, true);
      this.showNotice(
        "success",
        `Recovery completed for ${result.receipt.target}. ${describeRemainingQuarantine(
          result.receipt.remaining_quarantine,
        )}.`,
      );
      return true;
    } catch (error) {
      this.showError(error);
      return false;
    } finally {
      this.setBusy(false);
    }
  }

  private async handleAddComment(
    start: number,
    end: number,
    text: string,
  ): Promise<boolean> {
    const actor = this.requireActor();
    if (actor === null) return false;
    return this.runDocumentAction(
      "Adding comment...",
      (view) =>
        this.backend.addComment(view.path, view.content_token, {
          actor,
          start,
          end,
          text,
        }),
      "Comment added.",
    );
  }

  private async handleAddSuggestion(
    start: number,
    end: number,
    replacement: string,
    reason: string,
    comment: string | null,
  ): Promise<boolean> {
    const actor = this.requireActor();
    if (actor === null) return false;
    return this.runDocumentAction(
      "Creating suggestion...",
      (view) =>
        this.backend.addSuggestion(view.path, view.content_token, {
          actor,
          start,
          end,
          replacement,
          reason,
          comment,
        }),
      "Suggestion created.",
    );
  }

  private async handleReply(
    discussionId: string,
    body: string,
  ): Promise<boolean> {
    const actor = this.requireActor();
    if (actor === null) return false;
    return this.runDocumentAction(
      "Adding reply...",
      (view) =>
        this.backend.reply(view.path, view.content_token, {
          actor,
          discussion_id: discussionId,
          body,
        }),
      "Reply added.",
    );
  }

  private async handleReopen(
    discussionId: string,
    body: string,
  ): Promise<boolean> {
    const actor = this.requireActor();
    if (actor === null) return false;
    return this.runDocumentAction(
      "Reopening discussion...",
      (view) =>
        this.backend.reopen(view.path, view.content_token, {
          actor,
          discussion_id: discussionId,
          body,
        }),
      "Discussion reopened.",
    );
  }

  private async handleResolve(discussionId: string): Promise<boolean> {
    const actor = this.requireActor();
    if (actor === null) return false;
    return this.runDocumentAction(
      "Resolving discussion...",
      (view) =>
        this.backend.resolve(view.path, view.content_token, {
          actor,
          discussion_id: discussionId,
        }),
      "Discussion resolved.",
    );
  }

  private async handleSuggest(
    discussionId: string,
    replacement: string,
    reason: string,
  ): Promise<boolean> {
    const actor = this.requireActor();
    if (actor === null) return false;
    return this.runDocumentAction(
      "Adding suggestion revision...",
      (view) =>
        this.backend.suggest(view.path, view.content_token, {
          actor,
          discussion_id: discussionId,
          replacement,
          reason,
        }),
      "Suggestion revision added.",
    );
  }

  private async handleReattach(
    discussionId: string,
    start: number,
    end: number,
    reason: string,
  ): Promise<boolean> {
    const actor = this.requireActor();
    if (actor === null) return false;
    return this.runDocumentAction(
      "Reattaching discussion...",
      (view) =>
        this.backend.reattach(view.path, view.content_token, {
          actor,
          discussion_id: discussionId,
          start,
          end,
          reason,
        }),
      "Discussion reattached.",
    );
  }

  private async handleDecide(
    discussionId: string,
    versionId: string,
    decision: DecisionChoice,
    seenVersions: string[],
  ): Promise<boolean> {
    const actor = this.requireActor();
    if (actor === null) return false;
    return this.runDocumentAction(
      "Recording decision...",
      (view) =>
        this.backend.decide(view.path, view.content_token, {
          actor,
          discussion_id: discussionId,
          version_id: versionId,
          decision,
          seen_versions: seenVersions,
        }),
      `Recorded ${decision} for proposal version ${shortId(versionId)}.`,
    );
  }

  private async handleApply(discussionId: string): Promise<boolean> {
    return this.runDocumentAction(
      "Applying accepted effect...",
      (view) =>
        this.backend.applyAccepted(view.path, view.content_token, {
          discussion_id: discussionId,
        }),
      "Accepted effect applied.",
    );
  }

  private handleSelectDiscussion(discussionId: string): void {
    this.selectedDiscussionId = discussionId;
    if (this.view === null) return;
    this.editor.updateDecorations(this.view, this.selectedDiscussionId);
    this.reviewPanel.render(
      this.view,
      this.editor.getSelectionRange(),
      this.selectedDiscussionId,
    );
  }

  private handleSelectAnchor(discussion: DiscussionView): void {
    if (this.view === null) return;
    if (this.editor.getBody() !== this.view.body) {
      void this.flushDirectEdits().then((synced) => {
        if (!synced || this.view === null) return;
        const latest =
          this.view.discussions.find((item) => item.id === discussion.id) ??
          discussion;
        this.selectAnchorInCurrentView(latest);
      });
      return;
    }
    this.selectAnchorInCurrentView(discussion);
  }

  private selectAnchorInCurrentView(discussion: DiscussionView): void {
    if (this.view === null) return;
    const selected = this.editor.selectAnchor(discussion.anchor);
    if (!selected) {
      this.showNotice(
        "error",
        "This anchor is unresolved in the current view (ambiguous or unmapped). Switch to Source mode or reattach the discussion.",
      );
      return;
    }
    this.selectedDiscussionId = discussion.id;
    this.editor.focus();
    const unresolved = this.editor.updateDecorations(
      this.view,
      this.selectedDiscussionId,
    );
    this.applyUnresolved(unresolved);
    this.selection = this.editor.getSelectionRange();
    this.reviewPanel.render(this.view, this.selection, this.selectedDiscussionId);
  }

  private async refreshGitStatusInternal(repo: string): Promise<void> {
    try {
      this.gitStatus = await this.backend.gitStatus(repo);
      this.gitStatusError = null;
    } catch (error) {
      const backendError = toBackendError(error);
      this.gitStatus = null;
      this.gitStatusError = `${backendError.code}: ${backendError.message}`;
    }
  }

  private async refreshGitStatus(): Promise<void> {
    if (this.busy) return;
    const repo = this.repoPath.trim();
    if (repo.length === 0) {
      this.gitStatusError = "Enter a repository path.";
      this.renderGitPanel();
      return;
    }
    this.setBusy(true, "Checking Git status...");
    try {
      await this.refreshGitStatusInternal(repo);
    } finally {
      this.setBusy(false);
    }
  }

  private async buildDocumentTokens(
    root: string,
    paths: string[],
  ): Promise<DocumentToken[] | null> {
    const documents: DocumentToken[] = [];
    for (const relativePath of paths) {
      const absolute = joinRepoFilePath(root, relativePath);
      if (absolute === null) {
        this.showNotice(
          "error",
          `Document paths must be normalized paths relative to the repository root: ${relativePath}`,
        );
        return null;
      }
      let token: string;
      if (
        this.view !== null &&
        normalizePath(this.view.path) === normalizePath(absolute)
      ) {
        token = this.view.content_token;
      } else {
        token = (await this.backend.openDocument(absolute)).content_token;
      }
      documents.push({ path: relativePath, content_token: token });
    }
    return documents;
  }

  private async reloadOpenDocumentAfterMerge(): Promise<string | null> {
    if (this.documentPath.length === 0) return null;
    try {
      const reloaded = await this.backend.reloadDocument(this.documentPath);
      this.applyView(reloaded, true);
      return null;
    } catch (reloadError) {
      const error = toBackendError(reloadError);
      return `Merge completed but reloading the open document failed [${error.code}]: ${error.message}`;
    }
  }

  private async commitSigned(): Promise<void> {
    if (this.busy) return;
    const repo = this.repoPath.trim();
    const paths = parsePathLines(this.commitPathsText);
    const message = this.commitMessage.trim();
    if (repo.length === 0) {
      this.showNotice("error", "Enter a repository path.");
      return;
    }
    if (paths.length === 0) {
      this.showNotice("error", "Enter at least one document path to commit.");
      return;
    }
    if (message.length === 0) {
      this.showNotice("error", "Enter a commit message.");
      return;
    }
    const flushed = await this.flushDirectEdits();
    if (!flushed) return;
    this.setBusy(true, "Creating signed commit...");
    try {
      const root = normalizePath(await this.backend.gitRepoRoot(repo));
      const status = await this.backend.gitStatus(repo);
      this.gitStatus = status;
      this.gitStatusError = null;
      const documents = await this.buildDocumentTokens(root, paths);
      if (documents === null) return;
      const result = await this.backend.gitCommitSigned(repo, {
        expected_head: status.commit,
        message,
        documents,
      });
      this.lastCommit = result;
      this.commitMessage = "";
      await this.refreshGitStatusInternal(repo);
      this.showNotice(
        "success",
        `Signed commit ${shortId(result.commit, 12)} created on ${result.branch}.`,
      );
    } catch (error) {
      this.showError(error);
    } finally {
      this.setBusy(false);
    }
  }

  private async fetchAndMerge(): Promise<void> {
    if (this.busy) return;
    const repo = this.repoPath.trim();
    const remote = this.remote.trim() || "origin";
    const paths = parsePathLines(this.commitPathsText);
    if (repo.length === 0) {
      this.showNotice("error", "Enter a repository path.");
      return;
    }
    if (paths.length === 0) {
      this.showNotice(
        "error",
        "Enter at least one document path for the semantic merge.",
      );
      return;
    }
    const flushed = await this.flushDirectEdits();
    if (!flushed) return;
    this.setBusy(true, "Fetching and merging semantically...");
    try {
      const root = normalizePath(await this.backend.gitRepoRoot(repo));
      const status = await this.backend.gitStatus(repo);
      this.gitStatus = status;
      this.gitStatusError = null;
      if (status.commit === null) {
        this.showNotice(
          "error",
          "Repository has no commit on main yet; create a commit first.",
        );
        return;
      }
      const documents = await this.buildDocumentTokens(root, paths);
      if (documents === null) return;
      const request: SemanticMergeRequest = {
        expected_head: status.commit,
        remote,
        documents,
      };
      const result = await this.backend.semanticMerge(repo, request);
      this.lastSemanticMerge = result;
      if (result.status === "conflicts" && result.conflict_report !== null) {
        this.pendingSemanticConflict = { repoPath: repo, request, view: result };
        await this.refreshGitStatusInternal(repo);
        const conflicting = result.conflict_report.documents
          .map((document) => document.path)
          .join(", ");
        this.showNotice(
          "error",
          `Semantic merge found conflicts in ${conflicting || "the merged documents"}. Choose resolutions in the Git panel.`,
        );
        return;
      }
      this.pendingSemanticConflict = null;
      await this.refreshGitStatusInternal(repo);
      const reloadFailure = await this.reloadOpenDocumentAfterMerge();
      if (reloadFailure !== null) {
        this.showNotice("error", reloadFailure);
      } else {
        this.showNotice(
          "success",
          `Fetch and merge outcome: ${result.status}${
            result.merge_commit === null
              ? ""
              : ` (${shortId(result.merge_commit, 12)})`
          }.`,
        );
      }
    } catch (error) {
      this.showError(error);
    } finally {
      this.setBusy(false);
    }
  }

  private async resolveSemanticConflicts(
    plans: Record<string, SemanticConflictPlan>,
  ): Promise<void> {
    if (this.busy) return;
    const pending = this.pendingSemanticConflict;
    if (pending === null) return;
    const flushed = await this.flushDirectEdits();
    if (!flushed) return;
    this.setBusy(true, "Resolving semantic conflicts...");
    try {
      const request: ResolveSemanticConflictsRequest = {
        expected_head: pending.request.expected_head,
        expected_theirs: pending.view.theirs,
        remote: pending.request.remote,
        documents: pending.request.documents,
        plans,
      };
      const result = await this.backend.resolveSemanticConflicts(
        pending.repoPath,
        request,
      );
      this.lastSemanticMerge = result;
      this.pendingSemanticConflict = null;
      await this.refreshGitStatusInternal(pending.repoPath);
      const reloadFailure = await this.reloadOpenDocumentAfterMerge();
      if (reloadFailure !== null) {
        this.showNotice("error", reloadFailure);
      } else {
        this.showNotice(
          "success",
          `Semantic conflicts resolved in signed merge commit ${
            result.merge_commit === null
              ? "(none)"
              : shortId(result.merge_commit, 12)
          }.`,
        );
      }
    } catch (error) {
      this.showError(error);
    } finally {
      this.setBusy(false);
    }
  }

  private async pushMain(): Promise<void> {
    if (this.busy) return;
    const repo = this.repoPath.trim();
    const remote = this.remote.trim() || "origin";
    if (repo.length === 0) {
      this.showNotice("error", "Enter a repository path.");
      return;
    }
    const flushed = await this.flushDirectEdits();
    if (!flushed) return;
    this.setBusy(true, "Pushing main...");
    try {
      const status = await this.backend.gitStatus(repo);
      this.gitStatus = status;
      this.gitStatusError = null;
      if (status.commit === null) {
        this.showNotice(
          "error",
          "Repository has no commit on main yet; create a commit first.",
        );
        return;
      }
      const result = await this.backend.gitPushMain(repo, {
        expected_head: status.commit,
        remote,
      });
      this.lastPush = result;
      await this.refreshGitStatusInternal(repo);
      this.showNotice(
        "success",
        `Push to ${result.remote}: ${result.status} - ${result.summary}`,
      );
    } catch (error) {
      this.showError(error);
    } finally {
      this.setBusy(false);
    }
  }
}
