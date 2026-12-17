// Central Svelte 5 runes store coordinating the workspace, active document,
// debounced direct edits, Google Docs-style review flows, Git sync, recovery,
// live external change watching, and UI modals/drawers.

import {
  createTauriBackend,
  isTauriRuntime,
  toBackendError,
  type TeffBackend,
} from "../api/backend";
import { createDemoBackend } from "../api/demoBackend";
import type {
  DiscussionView,
  ProposalView,
  ReviewStep,
  DocumentToken,
  DocumentView,
  GitCommitSummary,
  GitCommitView,
  GitIdentityView,
  GitPushView,
  GitStatusView,
  RecoveryReceipt,
  RecoveryRequest,
  ResolveSemanticConflictsRequest,
  SemanticConflictPlan,
  SemanticMergeRequest,
  SemanticMergeView,
  WorkspaceListing,
} from "../api/types";
import { computeBodyEdits } from "../editor/edits";
import type {
  EditorFormatState,
  EditorSurfaceMode,
  InteractionMode,
  SuggestedEditCapture,
  SuggestionTarget,
  TeffEditor,
} from "../editor/editor";
import { decodeUtf8, encodeUtf8, isProposalApplied, type ByteRange } from "../editor/offsets";
import type { OutlineHeading } from "../editor/rendered";
import { messages, notificationIds } from "../ui/conversation";
import {
  dirname,
  joinRepoFilePath,
  normalizePath,
  relativePathWithin,
  shortId,
} from "../ui/format";

export type ThemePreference = "system" | "light" | "dark";
export type SidebarTab = "files" | "outline";
export type MarginFilter = "open" | "mine" | "resolved" | "all" | "unread";
type CommentDisplay = "expanded" | "minimized" | "hidden";
export type SaveState = "saved" | "dirty" | "saving" | "error";

export interface ToastItem {
  id: number;
  kind: "info" | "success" | "error" | "warn";
  message: string;
}

interface DraftComment {
  range: ByteRange;
  excerpt: string;
  body: string;
  text: string;
}

interface DraftSuggestion extends SuggestedEditCapture {
  target: SuggestionTarget;
  body: string;
  actor: string;
}

interface BulkReview {
  body: string;
  token: string;
  steps: ReviewStep[];
  choice: "accept" | "reject";
}

export interface PendingSemanticConflict {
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
    // Ignore storage errors in restricted contexts.
  }
}

function excerptForRange(body: string, range: ByteRange): string {
  const bytes = encodeUtf8(body);
  const start = Math.max(0, Math.min(range.start, bytes.length));
  const end = Math.max(start, Math.min(range.end, bytes.length));
  try {
    return decodeUtf8(bytes.slice(start, end));
  } catch {
    return "";
  }
}

export function needsAttention(d: DiscussionView): boolean {
  return !d.synced || d.health !== "clean" || d.conflict !== null ||
    d.opaque_quarantined || d.proposals.some((p) => p.verdict === "opposed");
}

export function canResolve(body: string, d: DiscussionView): boolean {
  return d.thread_status !== "resolved" &&
    !d.proposals.some((p) =>
      !p.superseded && p.version.occurrence === d.occurrence &&
      (p.verdict === "pending" ||
        (p.verdict === "accepted" && !isProposalApplied(body, d, p))),
    );
}

export class TeffStore {
  readonly backend: TeffBackend;
  readonly isDemoMode: boolean;

  // Workspace & files
  workspace = $state<WorkspaceListing | null>(null);
  workspaceLoading = $state(false);
  sidebarOpen = $state(true);
  sidebarTab = $state<SidebarTab>("files");

  // Active document
  documentPath = $state("");
  view = $state<DocumentView | null>(null);
  saveState = $state<SaveState>("saved");
  externalChangeDetected = $state(false);

  // Editor state
  surfaceMode = $state<EditorSurfaceMode>("rendered");
  interactionMode = $state<InteractionMode>("editing");
  selection = $state<ByteRange | null>(null);
  outline = $state<OutlineHeading[]>([]);
  formatState = $state<EditorFormatState>({
    strong: false,
    em: false,
    strikethrough: false,
    code: false,
    linkHref: null,
    blockType: "paragraph",
    headingLevel: null,
    bulletList: false,
    orderedList: false,
    taskList: false,
    blockquote: false,
    inTable: false,
    codeLanguage: "",
  });
  unresolvedDiscussionIds = $state<Set<string>>(new Set());
  unresolvedProposalIds = $state<Set<string>>(new Set());

  // Review & Margin state
  commentDisplay = $state<CommentDisplay>("expanded");
  historyOpen = $state(false);
  historyQuery = $state("");
  marginFilter = $state<MarginFilter>("all");
  private choice = $state<Record<string, string>>({});
  private readEvents = $state<string[]>([]);
  private readKey = "";
  bulkReview = $state.raw<BulkReview | null>(null);
  selectedDiscussionId = $state<string | null>(null);
  draftComment = $state<DraftComment | null>(null);
  draftSuggestion = $state.raw<DraftSuggestion | null>(null);
  private suggestTimer: ReturnType<typeof setTimeout> | null = null;
  private unsaved = new Map<SuggestionTarget, DraftSuggestion>();
  suggestionError = $state(false);
  suggestionDirty = $state(false);
  focusReplyId = $state<string | null>(null);
  replyDrafts = $state<Record<string, string>>({});
  commentFocus = $state(false);
  reattachingDiscussionId = $state<string | null>(null);

  // Actor & Settings
  actor = $state(readStorage("teff.actor", ""));
  actorExplicit = $state(readStorage("teff.actorExplicit", "false") === "true");
  gitIdentity = $state<GitIdentityView>({ name: null, email: null });
  theme = $state<ThemePreference>(
    (readStorage("teff.theme", "system") as ThemePreference) || "system",
  );

  // Git & Sync state
  repoPath = $state("");
  remotes = $state<string[]>([]);
  selectedRemote = $state(readStorage("teff.remote", "origin"));
  gitStatus = $state<GitStatusView | null>(null);
  gitStatusError = $state<string | null>(null);
  recentCommits = $state<GitCommitSummary[]>([]);
  lastCommit = $state<GitCommitView | null>(null);
  lastPush = $state<GitPushView | null>(null);
  lastSemanticMerge = $state<SemanticMergeView | null>(null);
  pendingSemanticConflict = $state<PendingSemanticConflict | null>(null);

  // Recovery & Modals / Drawers
  lastRecoveryReceipt = $state<RecoveryReceipt | null>(null);
  quickSwitcherOpen = $state(false);
  syncPopoverOpen = $state(false);
  conflictModalOpen = $state(false);
  recoveryModalOpen = $state(false);
  inspectorDrawerOpen = $state(false);
  inspectorTab = $state<"integrity" | "public">("integrity");
  settingsModalOpen = $state(false);
  findBarOpen = $state(false);
  linkPopoverOpen = $state(false);

  // Busy & Toasts
  busy = $state(false);
  busyLabel = $state("");
  toasts = $state<ToastItem[]>([]);

  // Internal editor & sync coordination
  private editor: TeffEditor | null = null;
  private confirmedBody = "";
  private generation = 0;
  private debounceTimer: ReturnType<typeof setTimeout> | null = null;
  private syncRequested = false;
  private syncLoop: Promise<boolean> | null = null;
  private actionQueue: Promise<unknown> = Promise.resolve();
  private toastId = 0;
  private unlistenWatcher: (() => void) | null = null;

  constructor(backend?: TeffBackend) {
    if (backend !== undefined) {
      this.backend = backend;
      this.isDemoMode = false;
    } else if (isTauriRuntime()) {
      this.backend = createTauriBackend();
      this.isDemoMode = false;
    } else {
      this.backend = createDemoBackend();
      this.isDemoMode = true;
    }
    this.applyTheme(this.theme);
  }

  get effectiveActor(): string {
    const trimmed = this.actor.trim();
    if (trimmed.length > 0) return trimmed;
    if (this.gitIdentity.name && this.gitIdentity.name.trim().length > 0) {
      return this.gitIdentity.name.trim();
    }
    return "local-user";
  }

  get currentRelativePath(): string | null {
    if (this.documentPath.length === 0) return null;
    const base = this.repoPath || this.workspace?.root || "";
    if (base.length === 0) return null;
    return relativePathWithin(base, this.documentPath);
  }

  get currentFileName(): string {
    if (this.documentPath.length === 0) return "";
    const normalized = normalizePath(this.documentPath);
    const parts = normalized.split("/");
    return parts[parts.length - 1] ?? normalized;
  }

  discussions = $derived.by(() => (this.view?.discussions ?? []).filter((d) =>
    !d.opaque_quarantined && d.health !== "bad" &&
    (d.proposals.some((p) => p.verdict !== "withdrawn") || messages(d).length > 0),
  ));

  openThreads = $derived(this.discussions.filter((d) => d.thread_status !== "resolved"));
  openDiscussionCount = $derived(this.openThreads.length);
  pendingCount = $derived(this.openThreads.reduce((count, d) =>
    count + this.proposalChoices(d).filter((p) => p.verdict === "pending" || p.verdict === "accepted").length, 0));

  people = $derived.by(() => {
    const names = new Set([this.effectiveActor]);
    for (const d of this.discussions) {
      for (const event of d.events) if (event.actor) names.add(event.actor);
    }
    return [...names].sort();
  });

  private notificationKey(): string {
    return `teff.read:${JSON.stringify([this.documentPath, this.effectiveActor])}`;
  }

  private loadReadEvents(): void {
    this.readKey = this.notificationKey();
    try {
      const loaded: unknown = JSON.parse(readStorage(this.readKey, "[]"));
      this.readEvents = Array.isArray(loaded) ? loaded.filter((id) => typeof id === "string") : [];
    } catch {
      this.readEvents = [];
    }
  }

  unread = $derived.by(() => {
    const read = new Set(this.readEvents);
    const unread = new Map<string, string[]>();
    for (const thread of this.discussions) {
      const ids = notificationIds(thread, this.effectiveActor).filter((id) => !read.has(id));
      if (ids.length) unread.set(thread.id, ids);
    }
    return unread;
  });

  private markRead(id: string): void {
    const ids = this.unread.get(id);
    if (!ids) return;
    this.readEvents = [...this.readEvents, ...ids];
    writeStorage(this.readKey, JSON.stringify(this.readEvents));
  }

  proposalChoices(d: DiscussionView): ProposalView[] {
    const body = this.view?.body ?? "";
    return d.proposals.filter((p) =>
      !p.superseded && p.verdict !== "withdrawn" &&
      (d.thread_status === "resolved" || (p.version.occurrence === d.occurrence &&
        (p.verdict === "pending" || p.verdict === "opposed" ||
          (p.verdict === "accepted" && !isProposalApplied(body, d, p))))));
  }

  activeProposal(d: DiscussionView): ProposalView | null {
    const choices = this.proposalChoices(d);
    return choices.find((p) => p.version.id === this.choice[d.id]) ?? choices[0] ?? null;
  }

  selectProposal(id: string, version: string): void {
    this.choice[id] = version;
    this.selectDiscussion(id);
  }

  private get annotatedView(): DocumentView | null {
    if (!this.view || this.commentDisplay === "hidden") return null;
    const discussions = this.discussions.map((d) => {
      if (!d.proposals.length) return d;
      const proposal = this.activeProposal(d);
      return { ...d, proposals: proposal ? [proposal] : [] };
    });
    return { ...this.view, discussions };
  }

  displayComments(mode: CommentDisplay): void {
    this.commentDisplay = mode;
    this.historyOpen = false;
    this.selectDiscussion(null);
  }

  showHistory(filter: MarginFilter = "all"): void {
    this.historyOpen = true;
    this.historyQuery = "";
    this.marginFilter = filter;
    this.selectDiscussion(null);
  }

  get needsRecovery(): boolean {
    if (this.view === null) return false;
    return (
      !this.view.valid ||
      this.view.quarantine.commit_blocked ||
      this.view.quarantine.ordinary_writes_disabled ||
      this.view.quarantine.spans.length > 0
    );
  }

  get modifiedMarkdownPaths(): string[] {
    if (this.gitStatus === null) return [];
    return this.gitStatus.entries
      .map((entry) => entry.path)
      .filter((path) => /\.(md|markdown)$/i.test(path));
  }

  attachEditor(editor: TeffEditor | null): void {
    this.editor = editor;
    if (editor !== null && this.view !== null) {
      editor.replaceBody(this.view.body);
      editor.setEditable(!this.view.ambiguous);
      editor.setInteractionMode(this.interactionMode);
      const unresolved = editor.updateDecorations(
        this.annotatedView,
        this.selectedDiscussionId,
        this.draftSuggestion,
      );
      this.unresolvedDiscussionIds = new Set(unresolved.discussions);
      this.unresolvedProposalIds = new Set(unresolved.proposals);
      this.outline = editor.getOutline();
      this.formatState = editor.getFormatState();
    }
  }

  getEditor(): TeffEditor | null {
    return this.editor;
  }

  async initialize(): Promise<void> {
    // Wire live filesystem change events from Rust watcher.
    try {
      this.unlistenWatcher = await this.backend.onDocumentChanged((payload) => {
        void this.handleExternalFileChange(payload.path, payload.content_token);
      });
    } catch {
      // Watcher optional outside Tauri.
    }

    // Load saved or default workspace.
    const savedWorkspace = readStorage("teff.workspace", "");
    const savedDoc = readStorage("teff.lastDocument", "");
    let initialWorkspace = savedWorkspace;
    if (initialWorkspace.length === 0) {
      try {
        initialWorkspace = (await this.backend.defaultWorkspacePath()) ?? "";
      } catch {
        initialWorkspace = "";
      }
    }

    if (initialWorkspace.length > 0) {
      await this.loadWorkspace(initialWorkspace, false);
    }

    await this.refreshIdentity(initialWorkspace || undefined);

    if (savedDoc.length > 0) {
      const opened = await this.openDocument(savedDoc, true);
      if (opened) return;
    }

    // Auto-open the first Markdown document in the workspace for zero-friction startup.
    const firstDoc = this.workspace?.entries.find((entry) => !entry.is_dir);
    if (firstDoc !== undefined) {
      await this.openDocument(firstDoc.path, true);
    }
  }

  destroy(): void {
    this.stopSuggestionTimer();
    if (this.debounceTimer !== null) {
      clearTimeout(this.debounceTimer);
      this.debounceTimer = null;
    }
    this.unlistenWatcher?.();
    this.unlistenWatcher = null;
    void this.backend.watchDocument(null, null).catch(() => {});
  }

  applyTheme(pref: ThemePreference): void {
    this.theme = pref;
    writeStorage("teff.theme", pref);
    if (typeof document === "undefined") return;
    const resolved =
      pref === "system"
        ? window.matchMedia("(prefers-color-scheme: dark)").matches
          ? "dark"
          : "light"
        : pref;
    document.documentElement.dataset["theme"] = resolved;
  }

  setActor(name: string, explicit = true): void {
    this.actor = name;
    this.actorExplicit = explicit;
    this.loadReadEvents();
    writeStorage("teff.actor", name);
    writeStorage("teff.actorExplicit", String(explicit));
  }

  async refreshIdentity(path?: string): Promise<void> {
    try {
      const identity = await this.backend.gitUserIdentity(
        path ?? (this.repoPath || this.workspace?.root || undefined),
      );
      this.gitIdentity = identity;
      if (!this.actorExplicit && identity.name && identity.name.trim().length > 0) {
        this.actor = identity.name.trim();
        if (this.documentPath && this.readKey !== this.notificationKey()) this.loadReadEvents();
        writeStorage("teff.actor", this.actor);
      }
    } catch {
      // Ignore if git is not configured.
    }
  }

  pushToast(kind: ToastItem["kind"], message: string, durationMs = 4200): void {
    const id = ++this.toastId;
    this.toasts = [...this.toasts.slice(-3), { id, kind, message }];
    if (durationMs > 0) {
      setTimeout(() => {
        this.dismissToast(id);
      }, durationMs);
    }
  }

  dismissToast(id: number): void {
    this.toasts = this.toasts.filter((item) => item.id !== id);
  }

  private showError(error: unknown, prefix?: string): void {
    const backendError = toBackendError(error);
    const text = prefix
      ? `${prefix}: ${backendError.message}`
      : backendError.message;
    this.pushToast("error", text, 6500);
  }

  async loadWorkspace(rootPath: string, openFirstDoc = true): Promise<boolean> {
    const trimmed = rootPath.trim();
    if (trimmed.length === 0) return false;
    this.workspaceLoading = true;
    try {
      const listing = await this.backend.listWorkspaceFiles(trimmed);
      this.workspace = listing;
      writeStorage("teff.workspace", listing.root);
      if (listing.repo_root) {
        this.repoPath = listing.repo_root;
        await Promise.all([
          this.refreshGitStatusInternal(listing.repo_root),
          this.refreshRemotes(listing.repo_root),
          this.refreshIdentity(listing.repo_root),
        ]);
      } else {
        this.repoPath = "";
        this.gitStatus = null;
        this.remotes = [];
      }
      if (openFirstDoc) {
        const firstDoc = listing.entries.find((entry) => !entry.is_dir);
        if (firstDoc !== undefined) {
          await this.openDocument(firstDoc.path, true);
        }
      }
      return true;
    } catch (error) {
      this.showError(error, "Could not open workspace");
      return false;
    } finally {
      this.workspaceLoading = false;
    }
  }

  async refreshWorkspace(): Promise<void> {
    if (this.workspace === null) return;
    try {
      this.workspace = await this.backend.listWorkspaceFiles(this.workspace.root);
    } catch {
      // Keep previous workspace tree on transient error.
    }
  }

  async pickAndOpenWorkspace(): Promise<void> {
    const picked = await this.backend.pickWorkspaceFolder(
      this.workspace?.root,
    );
    if (picked !== null) {
      await this.loadWorkspace(picked, true);
    }
  }

  async pickAndOpenDocument(): Promise<void> {
    const picked = await this.backend.pickMarkdownFile(this.workspace?.root);
    if (picked !== null) {
      await this.openDocument(picked);
    }
  }

  async createNewDocument(relativeName: string, folderPath?: string): Promise<boolean> {
    const base = folderPath || this.workspace?.root;
    if (!base) {
      this.pushToast("error", "Open a project folder first.");
      return false;
    }
    let clean = relativeName.trim().replace(/^\/+/, "");
    if (clean.length === 0) return false;
    if (!/\.(md|markdown)$/i.test(clean)) {
      clean += ".md";
    }
    const target = `${normalizePath(base).replace(/\/+$/, "")}/${clean}`;
    try {
      if (!(await this.flushDocument())) return false;
      const created = await this.backend.createDocument(target);
      await this.refreshWorkspace();
      await this.applyLoadedView(created, true);
      this.pushToast("success", `Created ${clean}`);
      return true;
    } catch (error) {
      this.showError(error, "Could not create document");
      return false;
    }
  }

  async createNewFolder(relativeName: string, parentPath?: string): Promise<boolean> {
    const base = parentPath || this.workspace?.root;
    if (!base) return false;
    const clean = relativeName.trim().replace(/^\/+|\/+$/g, "");
    if (clean.length === 0) return false;
    const target = `${normalizePath(base).replace(/\/+$/, "")}/${clean}`;
    try {
      await this.backend.createDirectory(target);
      await this.refreshWorkspace();
      this.pushToast("success", `Created folder ${clean}`);
      return true;
    } catch (error) {
      this.showError(error, "Could not create folder");
      return false;
    }
  }

  async renameFile(fromPath: string, newName: string): Promise<boolean> {
    let clean = newName.trim();
    if (clean.length === 0) return false;
    if (!/\.(md|markdown)$/i.test(clean)) {
      clean += ".md";
    }
    const parent = dirname(fromPath);
    const target = `${parent}/${clean}`;
    if (normalizePath(target) === normalizePath(fromPath)) {
      return true;
    }
    const collision = this.workspace?.entries.find(
      (entry) => normalizePath(entry.path) === normalizePath(target),
    );
    if (collision !== undefined) {
      this.pushToast(
        "error",
        `Rename failed: Destination already exists: ${clean}`,
      );
      return false;
    }
    try {
      if (normalizePath(this.documentPath) === normalizePath(fromPath)) {
        if (!(await this.flushDocument())) return false;
      }
      const moved = await this.backend.renameDocument(fromPath, target);
      await this.refreshWorkspace();
      if (normalizePath(this.documentPath) === normalizePath(fromPath)) {
        await this.openDocument(moved, true);
      }
      this.pushToast("success", `Renamed to ${clean}`);
      return true;
    } catch (error) {
      this.showError(error, "Rename failed");
      return false;
    }
  }

  private async applyLoadedView(
    next: DocumentView,
    syncEditorBody: boolean,
  ): Promise<void> {
    const changedFile = this.documentPath !== next.path;
    if (changedFile) {
      this.replyDrafts = {};
      this.draftComment = null;
      this.choice = {};
      this.historyOpen = false;
      this.reattachingDiscussionId = null;
      this.bulkReview = null;
    } else if (syncEditorBody) {
      this.trackComment(next.body);
    }
    // The first native footnote can introduce a trailing blank separator.
    // It changes no review offsets and must not break an ongoing suggestion.
    const separator = !changedFile && this.view?.discussions.length === 0 &&
      next.discussions.length > 0 && next.body !== this.confirmedBody &&
      next.body === this.confirmedBody.padEnd(this.confirmedBody.length +
        (this.confirmedBody.endsWith("\n") ? 1 : 2), "\n");
    if (changedFile || (syncEditorBody && this.confirmedBody !== next.body && !separator)) {
      this.editor?.resetHistory();
    }
    this.documentPath = next.path;
    this.view = next;
    if (this.readKey !== this.notificationKey()) this.loadReadEvents();
    this.confirmedBody = next.body;
    this.saveState = "saved";
    this.externalChangeDetected = false;
    writeStorage("teff.lastDocument", next.path);

    if (
      this.selectedDiscussionId !== null &&
      !this.discussions.some((d) =>
        d.id === this.selectedDiscussionId && (this.historyOpen || d.thread_status !== "resolved"))
    ) {
      this.selectedDiscussionId = null;
    }

    if (this.editor !== null) {
      if (syncEditorBody && this.editor.getBody() !== next.body) {
        this.editor.replaceBody(next.body);
      }
      this.editor.setEditable(!next.ambiguous);
      const unresolved = this.editor.updateDecorations(
        this.annotatedView,
        this.selectedDiscussionId,
        this.draftSuggestion,
      );
      this.unresolvedDiscussionIds = new Set(unresolved.discussions);
      this.unresolvedProposalIds = new Set(unresolved.proposals);
      this.outline = this.editor.getOutline();
      this.formatState = this.editor.getFormatState();
    }

    void this.backend
      .watchDocument(next.path, next.content_token)
      .catch(() => {});
  }

  async openDocument(path: string, quiet = false): Promise<boolean> {
    const trimmed = path.trim();
    if (trimmed.length === 0) return false;
    if (!(await this.flushDocument())) return false;
    const gen = ++this.generation;
    this.cancelDebounce();
    this.draftComment = null;
    this.draftSuggestion = null;
    this.editor?.setDraftSuggestion(null);
    this.reattachingDiscussionId = null;
    this.selectedDiscussionId = null;
    this.lastRecoveryReceipt = null;
    this.linkPopoverOpen = false;
    this.syncPopoverOpen = false;
    this.inspectorDrawerOpen = false;
    this.findBarOpen = false;
    this.busy = true;
    this.busyLabel = "Opening...";
    try {
      const loaded = await this.backend.openDocument(trimmed);
      if (gen !== this.generation) return false;
      await this.applyLoadedView(loaded, true);
      await this.detectRepoForDocument(loaded.path);
      if (!quiet) {
        this.pushToast("info", `Opened ${this.currentFileName}`, 2200);
      }
      return true;
    } catch (error) {
      if (gen === this.generation && !quiet) {
        this.showError(error, "Could not open document");
      }
      return false;
    } finally {
      if (gen === this.generation) {
        this.busy = false;
        this.busyLabel = "";
      }
    }
  }

  async reloadDocument(quiet = false): Promise<boolean> {
    if (this.documentPath.length === 0 || !(await this.flushDocument())) return false;
    this.cancelDebounce();
    const gen = ++this.generation;
    this.busy = true;
    this.busyLabel = "Reloading...";
    try {
      const loaded = await this.backend.reloadDocument(this.documentPath);
      if (gen !== this.generation) return false;
      await this.applyLoadedView(loaded, true);
      await this.refreshWorkspace();
      if (this.repoPath.length > 0) {
        void this.refreshGitStatusInternal(this.repoPath);
      }
      if (!quiet) {
        this.pushToast("info", "Reloaded latest version from disk", 2400);
      }
      return true;
    } catch (error) {
      if (gen === this.generation) this.showError(error, "Reload failed");
      return false;
    } finally {
      if (gen === this.generation) {
        this.busy = false;
        this.busyLabel = "";
      }
    }
  }

  private async handleExternalFileChange(
    path: string,
    token: string,
  ): Promise<void> {
    if (this.view === null) return;
    if (normalizePath(path) !== normalizePath(this.view.path)) return;
    if (token === this.view.content_token) return;
    if (this.busy || this.saveState === "saving") return;

    if (this.saveState === "dirty" || this.draftSuggestion !== null) {
      this.externalChangeDetected = true;
      return;
    }

    const ok = await this.reloadDocument(true);
    if (ok) {
      this.pushToast("info", "Document updated from disk", 2800);
    }
  }

  private async detectRepoForDocument(docPath: string): Promise<void> {
    const dir = dirname(docPath);
    try {
      const root = normalizePath(await this.backend.gitRepoRoot(dir));
      if (root !== this.repoPath) {
        this.repoPath = root;
        await Promise.all([
          this.refreshGitStatusInternal(root),
          this.refreshRemotes(root),
          this.refreshIdentity(root),
        ]);
      } else {
        void this.refreshGitStatusInternal(root);
      }
      if (this.workspace === null) {
        void this.loadWorkspace(root, false);
      }
    } catch {
      // Standalone file outside a Git repo is valid.
    }
  }

  // Editor direct editing with smooth 350ms debounce
  private cancelDebounce(): void {
    if (this.debounceTimer !== null) {
      clearTimeout(this.debounceTimer);
      this.debounceTimer = null;
    }
  }

  private trackComment(body: string): void {
    const draft = this.draftComment;
    if (!draft || draft.body === body) return;
    const [edit] = computeBodyEdits(draft.body, body);
    if (!edit) return;
    const { start, end } = draft.range;
    if (edit.end <= start) {
      const shift = edit.replacement.length - (edit.end - edit.start);
      draft.range = { start: start + shift, end: end + shift };
    } else if (edit.start < end) {
      // Wait for the author to confirm the changed passage.
      return;
    }
    draft.body = body;
    draft.excerpt = excerptForRange(body, draft.range);
  }

  handleEditorBodyChanged(): void {
    if (this.view === null) return;
    if (this.draftComment && this.editor) this.trackComment(this.editor.getBody());
    this.saveState = "dirty";
    this.cancelDebounce();
    this.debounceTimer = setTimeout(() => {
      this.debounceTimer = null;
      void this.scheduleSync();
    }, 350);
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
    const editor = this.editor;
    if (view === null || editor === null) return true;
    const gen = this.generation;
    const currentBody = editor.getBody();
    if (currentBody === this.confirmedBody) {
      this.saveState = "saved";
      return true;
    }
    const edits = computeBodyEdits(this.confirmedBody, currentBody);
    if (edits.length === 0) {
      this.confirmedBody = currentBody;
      this.saveState = "saved";
      return true;
    }
    this.saveState = "saving";
    try {
      const next = await this.backend.directEdit(
        view.path,
        view.content_token,
        { edits },
      );
      if (gen !== this.generation) return false;
      this.trackComment(next.body);
      this.view = next;
      this.confirmedBody = next.body;
      this.saveState =
        editor.getBody() === next.body ? "saved" : "dirty";
      const unresolved = editor.updateDecorations(
        this.annotatedView,
        this.selectedDiscussionId,
      );
      this.unresolvedDiscussionIds = new Set(unresolved.discussions);
      this.unresolvedProposalIds = new Set(unresolved.proposals);
      void this.backend
        .watchDocument(next.path, next.content_token)
        .catch(() => {});
      if (this.repoPath.length > 0) {
        void this.refreshGitStatusInternal(this.repoPath);
      }
      return true;
    } catch (error) {
      if (gen !== this.generation) return false;
      this.saveState = "error";
      this.showError(error, "Edit rejected");
      if (editor.getBody() !== this.confirmedBody) {
        editor.replaceBody(this.confirmedBody);
      }
      this.saveState = "saved";
      return false;
    }
  }

  async flushDirectEdits(): Promise<boolean> {
    this.cancelDebounce();
    if (this.view === null || this.editor === null) return true;
    if (
      this.syncLoop === null &&
      this.editor.getBody() === this.confirmedBody
    ) {
      this.saveState = "saved";
      return true;
    }
    const ok = await this.scheduleSync();
    if (!ok) return false;
    return this.editor.getBody() === this.confirmedBody;
  }

  async flushDocument(): Promise<boolean> {
    this.editor?.commitInlineSuggestDraft();
    if (this.draftSuggestion) await this.commitInlineSuggestion();
    await this.actionQueue;
    if (this.unsaved.size) {
      for (const pending of [...this.unsaved.values()]) {
        if (!(await this.saveSuggestion(pending))) return false;
      }
    }
    if (this.unsaved.size || this.draftSuggestion) return false;
    return this.flushDirectEdits();
  }

  // Surface & interaction modes
  setSurfaceMode(mode: EditorSurfaceMode): void {
    if (this.surfaceMode === mode) return;
    this.surfaceMode = mode;
    if (this.editor !== null) {
      this.editor.setMode(mode);
      this.editor.setEditable(this.view !== null && !this.view.ambiguous);
      const unresolved = this.editor.getUnresolvedAnchors();
      this.unresolvedDiscussionIds = new Set(unresolved.discussions);
      this.unresolvedProposalIds = new Set(unresolved.proposals);
      this.outline = this.editor.getOutline();
      this.formatState = this.editor.getFormatState();
      this.editor.focus();
    }
  }

  setInteractionMode(mode: InteractionMode): void {
    const prev = this.interactionMode;
    this.interactionMode = mode;
    this.editor?.setInteractionMode(mode);
    if (mode === "suggesting" && prev !== "suggesting") {
      void this.flushDirectEdits();
    }
    if (mode === "editing" || mode === "suggesting") {
      this.editor?.focus();
    }
  }

  // Review drafts & actions
  startDraftComment(): void {
    if (!this.view || this.view.ambiguous || this.interactionMode === "viewing") return;
    const active = this.draftSuggestion;
    if (active) {
      this.editor?.commitInlineSuggestDraft();
      void this.commitInlineSuggestion().then((ok) => {
        if (!ok) return;
        const id = active.target.discussionId;
        if (id) {
          this.selectDiscussion(id, false);
          this.focusReplyId = id;
        }
      });
      return;
    }
    const target = this.editor ? this.editor.getSelectionRange() : this.selection;
    if (!target) {
      this.pushToast("info", "Place the cursor in the document to add a comment.");
      return;
    }
    const body = this.editor?.getBody() ?? this.view.body;
    this.draftComment = {
      range: target, excerpt: excerptForRange(body, target), body, text: this.draftComment?.text ?? "",
    };
    this.displayComments("expanded");
    this.commentFocus = true;
  }

  cancelDraftComment(): void {
    this.draftComment = null;
    this.editor?.focus();
  }

  private stopSuggestionTimer(): void {
    if (this.suggestTimer !== null) clearTimeout(this.suggestTimer);
    this.suggestTimer = null;
  }

  startDraftSuggestion(capture: SuggestedEditCapture): void {
    if (!this.view) return;
    const draft: DraftSuggestion = {
      ...capture,
      target: capture.target ?? {},
      body: this.editor?.getBody() ?? this.view.body,
      actor: this.effectiveActor,
    };
    this.draftSuggestion = draft;
    if (this.commentDisplay === "hidden") this.displayComments("expanded");
    if (this.selectedDiscussionId !== (draft.target.discussionId ?? null)) {
      this.selectDiscussion(draft.target.discussionId ?? null, false);
    }
    this.stopSuggestionTimer();
    this.suggestionDirty = draft.replacement !== (draft.target.saved ?? draft.originalText) || !!draft.target.writing;
    if (this.suggestionDirty) {
      this.suggestTimer = setTimeout(() => {
        this.suggestTimer = null;
        void this.saveSuggestion(draft);
      }, 450);
    }
  }

  editOwnSuggestion(id: string, versionId: string, offset: number): boolean {
    const d = this.discussions.find((d) => d.id === id);
    if (!d || d.thread_status === "resolved" || needsAttention(d)) return false;
    const p = this.activeProposal(d);
    if (!p || p.version.id !== versionId || p.verdict !== "pending" ||
        !d.events.some((e) => e.kind === "propose" && e.version?.id === versionId &&
          e.actor === this.effectiveActor)) return false;
    this.editSuggestion(d, p, offset);
    return true;
  }

  editSuggestion(d: DiscussionView, proposal?: ProposalView, offset?: number): void {
    if (!this.view || !this.editor || this.interactionMode === "viewing" || needsAttention(d)) return;
    this.setInteractionMode("suggesting");
    this.selectDiscussion(d.id);
    const end = d.anchor.marker_endpoint;
    const range = { start: end - d.anchor.byte_length, end };
    const originalText = excerptForRange(this.view.body, range);
    const replacement = proposal?.version.effect ?? originalText;
    const target: SuggestionTarget = { discussionId: d.id, saved: replacement, range };
    if (proposal && d.events.some((e) => e.kind === "propose" &&
        e.version?.id === proposal.version.id && e.actor === this.effectiveActor)) {
      target.versionId = proposal.version.id;
    }
    this.editor.editProposal({ range, originalText, replacement, target }, offset ?? replacement.length);
  }

  private runDocumentAction(
    label: string,
    action: (current: DocumentView) => Promise<DocumentView>,
    successToast?: string,
  ): Promise<DocumentView | null> {
    const generation = this.generation;
    const run = async (): Promise<DocumentView | null> => {
      const flushed = await this.flushDirectEdits();
      if (!flushed || this.view === null || generation !== this.generation) return null;
      this.busy = true;
      this.busyLabel = label;
      try {
        const before = this.view;
        const next = await action(before);
        if (generation !== this.generation) return null;
        // A metadata-only write must not replace typing that arrived during IPC.
        await this.applyLoadedView(next, before.body !== next.body);
        if (this.editor && this.editor.getBody() !== next.body) this.saveState = "dirty";
        void this.refreshWorkspace();
        if (this.repoPath.length > 0) {
          void this.refreshGitStatusInternal(this.repoPath);
        }
        if (successToast) {
          this.pushToast("success", successToast, 2500);
        }
        return next;
      } catch (error) {
        this.showError(error);
        return null;
      } finally {
        this.busy = false;
        this.busyLabel = "";
      }
    };
    const chained = this.actionQueue.then(run, run);
    this.actionQueue = chained.then(
      () => undefined,
      () => undefined,
    );
    return chained;
  }

  private async createThread(
    label: string,
    body: string,
    create: (view: DocumentView) => Promise<DocumentView>,
  ): Promise<boolean> {
    let created: DiscussionView | undefined;
    const next = await this.runDocumentAction(label, async (current) => {
      if (current.body !== body) {
        throw new Error("The document changed. Select the target again before posting.");
      }
      const result = await create(current);
      const previous = new Set(current.discussions.map((d) => d.id));
      created = result.discussions.find((d) => !previous.has(d.id));
      return result;
    });
    if (!next) return false;
    if (created) this.selectDiscussion(created.id, false);
    return true;
  }

  async submitComment(): Promise<boolean> {
    const draft = this.draftComment;
    if (!draft || !draft.text.trim()) return false;
    const ok = await this.createThread("Adding comment...", draft.body, (current) =>
      this.backend.addComment(current.path, current.content_token, {
        actor: this.effectiveActor,
        ...draft.range,
        text: draft.text.trim(),
      }),
    );
    if (ok && this.draftComment === draft) {
      this.draftComment = null;
      this.editor?.collapseSelection();
      this.editor?.focus();
    }
    return ok;
  }

  async commitInlineSuggestion(): Promise<boolean> {
    const draft = this.draftSuggestion;
    if (!draft) return true;
    this.stopSuggestionTimer();
    this.draftSuggestion = null;
    this.editor?.setDraftSuggestion(null);
    return this.saveSuggestion(draft);
  }

  private async saveSuggestion(draft: DraftSuggestion): Promise<boolean> {
    const { target, replacement, actor, originalText } = draft;
    if (!target.writing && replacement === (target.saved ?? originalText)) return true;
    if (this.unsaved.get(target) === draft && target.writing) {
      await this.actionQueue;
      return !this.unsaved.has(target);
    }
    this.unsaved.set(target, draft);
    target.writing = true;
    target.range ??= draft.range;
    const next = await this.runDocumentAction("Saving suggestion...", async (view) => {
      if (draft.body !== view.body &&
          !(view.body.startsWith(draft.body) && /^\n{1,2}$/.test(view.body.slice(draft.body.length)))) {
        throw new Error("The document changed. Check the suggested text.");
      }
      if (replacement === (target.saved ?? originalText)) return view;
      const id = target.discussionId;
      let saved: DocumentView;
      const old = id ? view.discussions.find((d) => d.id === id) : undefined;
      if (id && target.versionId) {
        const base = { discussion_id: id, version_id: target.versionId };
        const step: ReviewStep = replacement === originalText
          ? { ...base, kind: "withdraw" }
          : { ...base, kind: "revise", replacement };
        saved = await this.backend.review(view.path, view.content_token, { actor, steps: [step], preview: false });
      } else if (id) {
        if (replacement === originalText) return view;
        saved = await this.backend.suggest(view.path, view.content_token, {
          actor, discussion_id: id, replacement, reason: "",
        });
      } else {
        saved = await this.backend.addSuggestion(view.path, view.content_token, {
          actor, ...draft.range, replacement, reason: "", comment: null,
        });
      }
      if (replacement === originalText) {
        delete target.discussionId;
        delete target.versionId;
      } else {
        const thread = id ? saved.discussions.find((d) => d.id === id)
          : saved.discussions.find((d) => !view.discussions.some((p) => p.id === d.id));
        const latest = thread?.proposals.find((p) => p.verdict === "pending" &&
          !old?.proposals.some((previous) => previous.version.id === p.version.id));
        if (!thread || !latest) throw new Error("The saved suggestion was not found. Reload this file.");
        target.discussionId = thread.id;
        target.versionId = latest.version.id;
        this.choice[thread.id] = latest.version.id;
      }
      target.saved = replacement;
      return saved;
    });
    if (this.unsaved.get(target) === draft) {
      target.writing = false;
      if (next) this.unsaved.delete(target);
    }
    this.suggestionError = [...this.unsaved.keys()].some((t) => !t.writing);
    if (this.draftSuggestion === draft || !this.draftSuggestion) this.suggestionDirty = false;
    if (next && target.discussionId && this.draftSuggestion?.target === target) {
      this.selectedDiscussionId = target.discussionId;
      if (this.view) {
        this.editor?.updateDecorations(this.annotatedView, this.selectedDiscussionId, this.draftSuggestion);
      }
    }
    return next !== null;
  }

  async retrySuggestions(): Promise<void> {
    for (const draft of [...this.unsaved.values()]) {
      if (!(await this.saveSuggestion(draft))) break;
    }
  }

  async suggestOnAnchor(d: DiscussionView): Promise<void> {
    if (!(await this.flushDocument()) || !this.editor || this.view === null) return;
    this.setInteractionMode("suggesting");
    this.selectDiscussion(d.id);
    const end = d.anchor.marker_endpoint;
    this.editor.selectByteRange({ start: end - d.anchor.byte_length, end });
    this.editor.focus();
    this.pushToast("info", "Type the new wording. This starts a new suggestion conversation.");
  }

  async replyToDiscussion(discussionId: string, body: string): Promise<boolean> {
    const discussion = this.view?.discussions.find((d) => d.id === discussionId);
    const reopen = discussion?.thread_status === "resolved";
    if (!reopen && !body.trim()) return false;
    const request = { actor: this.effectiveActor, discussion_id: discussionId, body: body.trim() };
    const next = await this.runDocumentAction(
      reopen ? "Reopening thread..." : "Sending reply...",
      (current) => reopen
        ? this.backend.reopen(current.path, current.content_token, request)
        : this.backend.reply(current.path, current.content_token, request),
    );
    if (!next) return false;
    if (body.trim()) delete this.replyDrafts[discussionId];
    if (reopen) this.historyOpen = false;
    this.selectDiscussion(discussionId, false);
    return true;
  }

  async resolveDiscussion(discussionId: string): Promise<boolean> {
    const next = await this.runDocumentAction(
      "Resolving thread...",
      (current) =>
        this.backend.resolve(current.path, current.content_token, {
          actor: this.effectiveActor,
          discussion_id: discussionId,
        }),
      "Discussion resolved",
    );
    if (next !== null) this.editor?.focus();
    return next !== null;
  }

  async messageAction(
    discussionId: string, eventId: string,
    kind: "edit" | "delete" | "react" | "assign", value: string,
  ): Promise<boolean> {
    return this.review([{ discussion_id: discussionId, event_id: eventId, kind, value }]);
  }

  private async review(steps: ReviewStep[], token?: string): Promise<boolean> {
    if (this.interactionMode === "viewing" || !steps.length) return false;
    const next = await this.runDocumentAction("Saving...", (view) => {
      if (token && token !== view.content_token) throw new Error("The document changed. Preview the changes again.");
      return this.backend.review(view.path, view.content_token, {
        actor: this.effectiveActor, steps, preview: false,
      });
    });
    return next !== null;
  }

  async decideProposal(d: DiscussionView, id: string, decision: "accept" | "reject"): Promise<boolean> {
    if (!(await this.flushDocument())) return false;
    const current = this.view?.discussions.find((t) => t.id === d.id);
    if (!current) return false;
    const target = this.proposalChoices(current).find((p) => p.version.id === id);
    if (!target) {
      this.pushToast("info", "The suggestion changed. Review the latest text.");
      return false;
    }
    const kind = decision === "accept" && target.verdict === "accepted" ? "apply" : decision;
    const ok = await this.review([{ discussion_id: d.id, version_id: id, kind }]);
    if (ok) this.editor?.focus();
    return ok;
  }

  async previewAll(choice: "accept" | "reject"): Promise<boolean> {
    if (!(await this.flushDocument()) || !this.view || this.interactionMode === "viewing") return false;
    const view = this.view;
    const steps: ReviewStep[] = [];
    for (const d of [...this.openThreads].sort((a, b) => b.anchor.marker_endpoint - a.anchor.marker_endpoint)) {
      const options = this.proposalChoices(d);
      if (choice === "accept" && options.length &&
          (options.length > 1 || needsAttention(d))) {
        this.selectDiscussion(d.id);
        this.pushToast("info", "Choose which change to keep here before accepting all suggestions.");
        return false;
      }
      for (const p of options) {
        if (p.verdict !== "pending" && !(choice === "accept" && p.verdict === "accepted")) continue;
        steps.push({
          kind: p.verdict === "accepted" ? "apply" : choice,
          discussion_id: d.id, version_id: p.version.id,
        });
      }
    }
    if (!steps.length) {
      this.pushToast("info", "No pending suggestions.");
      return false;
    }
    try {
      const result = await this.backend.review(view.path, view.content_token, {
        actor: this.effectiveActor, steps, preview: true,
      });
      if (this.view !== view) return false;
      this.bulkReview = { body: result.body, token: view.content_token, steps, choice };
      return true;
    } catch (error) {
      this.showError(error, "Could not preview changes");
      return false;
    }
  }

  async confirmReview(): Promise<boolean> {
    const batch = this.bulkReview;
    if (!batch) return false;
    const ok = await this.review(batch.steps, batch.token);
    if (ok) {
      this.bulkReview = null;
      this.editor?.focus();
    }
    return ok;
  }

  async reattachDiscussion(
    discussionId: string,
    range: ByteRange,
    reason: string,
  ): Promise<boolean> {
    const next = await this.runDocumentAction(
      "Reattaching discussion...",
      (current) =>
        this.backend.reattach(current.path, current.content_token, {
          actor: this.effectiveActor,
          discussion_id: discussionId,
          start: range.start,
          end: range.end,
          reason: reason.trim(),
        }),
      "Comment moved to the selected text",
    );
    if (next !== null) {
      this.reattachingDiscussionId = null;
      return true;
    }
    return false;
  }

  selectDiscussion(discussionId: string | null, scrollEditor = true): void {
    const discussion = discussionId === null ? null :
      this.view?.discussions.find((d) => d.id === discussionId);
    this.selectedDiscussionId = discussionId;
    if (discussion) {
      this.commentDisplay = "expanded";
      this.markRead(discussion.id);
    }
    if (this.editor && this.view) {
      this.editor.updateDecorations(this.annotatedView, discussionId);
      if (scrollEditor && discussion) {
        this.editor.collapseSelection();
        this.editor.scrollToDiscussion(discussion.id);
      }
    }
  }

  // Recovery
  async loadRecentCommitsForCurrentDoc(): Promise<void> {
    if (this.repoPath.length === 0) {
      this.recentCommits = [];
      return;
    }
    try {
      this.recentCommits = await this.backend.gitRecentCommits(
        this.repoPath,
        this.currentRelativePath ?? undefined,
        25,
      );
    } catch {
      this.recentCommits = [];
    }
  }

  async openRecoveryModal(): Promise<void> {
    await this.loadRecentCommitsForCurrentDoc();
    this.recoveryModalOpen = true;
  }

  async submitRecovery(request: RecoveryRequest): Promise<boolean> {
    if (this.busy) return false;
    const flushed = await this.flushDocument();
    if (!flushed || this.view === null) return false;
    this.busy = true;
    this.busyLabel = "Recovering document...";
    try {
      const result = await this.backend.recoverDocument(
        this.view.path,
        this.view.content_token,
        request,
      );
      this.lastRecoveryReceipt = result.receipt;
      await this.applyLoadedView(result.document, true);
      void this.refreshWorkspace();
      if (this.repoPath.length > 0) {
        void this.refreshGitStatusInternal(this.repoPath);
      }
      this.pushToast("success", "Document recovery complete", 3200);
      return true;
    } catch (error) {
      this.showError(error, "Recovery failed");
      return false;
    } finally {
      this.busy = false;
      this.busyLabel = "";
    }
  }

  // Git & Sync
  private async refreshRemotes(repo: string): Promise<void> {
    try {
      const remotes = await this.backend.gitRemotes(repo);
      this.remotes = remotes;
      if (remotes.length > 0 && !remotes.includes(this.selectedRemote)) {
        this.selectedRemote = remotes[0]!;
        writeStorage("teff.remote", this.selectedRemote);
      }
    } catch {
      this.remotes = [];
    }
  }

  async refreshGitStatusInternal(repo: string): Promise<void> {
    try {
      this.gitStatus = await this.backend.gitStatus(repo);
      this.gitStatusError = null;
    } catch (error) {
      const err = toBackendError(error);
      this.gitStatus = null;
      this.gitStatusError = err.message;
    }
  }

  async refreshGitStatus(): Promise<void> {
    if (this.repoPath.length === 0) return;
    await Promise.all([
      this.refreshGitStatusInternal(this.repoPath),
      this.refreshRemotes(this.repoPath),
    ]);
  }

  private async buildDocumentTokens(
    root: string,
    relativePaths: string[],
  ): Promise<DocumentToken[] | null> {
    const documents: DocumentToken[] = [];
    for (const rel of relativePaths) {
      const abs = joinRepoFilePath(root, rel);
      if (abs === null) {
        this.pushToast("error", `Invalid repository-relative path: ${rel}`);
        return null;
      }
      let token: string;
      if (
        this.view !== null &&
        normalizePath(this.view.path) === normalizePath(abs)
      ) {
        token = this.view.content_token;
      } else {
        token = (await this.backend.openDocument(abs)).content_token;
      }
      documents.push({ path: rel, content_token: token });
    }
    return documents;
  }

  async commitDocuments(
    message: string,
    relativePaths: string[],
    andSync = false,
  ): Promise<boolean> {
    if (this.busy) return false;
    const repo = this.repoPath.trim();
    if (repo.length === 0) {
      this.pushToast("error", "This workspace is not a Git repository.");
      return false;
    }
    if (relativePaths.length === 0) {
      this.pushToast("error", "Select at least one Markdown document to commit.");
      return false;
    }
    if (message.trim().length === 0) {
      this.pushToast("error", "Enter a short summary of your changes.");
      return false;
    }
    const flushed = await this.flushDocument();
    if (!flushed) return false;

    this.busy = true;
    this.busyLabel = "Creating signed snapshot...";
    try {
      const root = normalizePath(await this.backend.gitRepoRoot(repo));
      const status = await this.backend.gitStatus(repo);
      this.gitStatus = status;
      const documents = await this.buildDocumentTokens(root, relativePaths);
      if (documents === null) return false;
      const committed = await this.backend.gitCommitSigned(repo, {
        expected_head: status.commit,
        message: message.trim(),
        documents,
      });
      this.lastCommit = committed;
      await this.refreshGitStatusInternal(repo);
      this.pushToast(
        "success",
        `Saved signed snapshot (${shortId(committed.commit, 7)})`,
        3200,
      );
    } catch (error) {
      this.showError(error, "Commit failed");
      return false;
    } finally {
      this.busy = false;
      this.busyLabel = "";
    }

    if (andSync && this.remotes.length > 0) {
      const merged = await this.syncWithTeam(relativePaths);
      if (merged) {
        await this.pushToRemote();
      }
    }
    return true;
  }

  async syncWithTeam(relativePaths?: string[]): Promise<boolean> {
    if (this.busy) return false;
    const repo = this.repoPath.trim();
    if (repo.length === 0) {
      this.pushToast("error", "This workspace is not a Git repository.");
      return false;
    }
    const remote = this.selectedRemote.trim() || "origin";
    const paths =
      relativePaths && relativePaths.length > 0
        ? relativePaths
        : this.currentRelativePath
          ? [this.currentRelativePath]
          : this.workspace?.entries
              .filter((e) => !e.is_dir)
              .map((e) => e.relative_path) ?? [];
    if (paths.length === 0) {
      this.pushToast("error", "No Markdown documents found to merge.");
      return false;
    }
    const flushed = await this.flushDocument();
    if (!flushed) return false;

    this.busy = true;
    this.busyLabel = "Syncing with remote...";
    try {
      const root = normalizePath(await this.backend.gitRepoRoot(repo));
      const status = await this.backend.gitStatus(repo);
      this.gitStatus = status;
      if (status.commit === null) {
        this.pushToast("error", "Create an initial snapshot before syncing.");
        return false;
      }
      const documents = await this.buildDocumentTokens(root, paths);
      if (documents === null) return false;
      const request: SemanticMergeRequest = {
        expected_head: status.commit,
        remote,
        documents,
      };
      const result = await this.backend.semanticMerge(repo, request);
      this.lastSemanticMerge = result;
      if (result.status === "conflicts" && result.conflict_report !== null) {
        this.pendingSemanticConflict = { repoPath: repo, request, view: result };
        this.syncPopoverOpen = false;
        this.conflictModalOpen = true;
        await this.refreshGitStatusInternal(repo);
        this.pushToast(
          "warn",
          "Merge conflicts found — review and choose resolutions.",
          4500,
        );
        return false;
      }
      this.pendingSemanticConflict = null;
      await this.refreshGitStatusInternal(repo);
      if (this.documentPath.length > 0) {
        const reloaded = await this.backend.reloadDocument(this.documentPath);
        await this.applyLoadedView(reloaded, true);
      }
      await this.refreshWorkspace();
      this.pushToast(
        "success",
        result.status === "up_to_date"
          ? "Already up to date with team"
          : `Synced cleanly (${result.status})`,
        3000,
      );
      return true;
    } catch (error) {
      this.showError(error, "Sync failed");
      return false;
    } finally {
      this.busy = false;
      this.busyLabel = "";
    }
  }

  async resolveSemanticConflicts(
    plans: Record<string, SemanticConflictPlan>,
  ): Promise<boolean> {
    if (this.busy || this.pendingSemanticConflict === null) return false;
    const pending = this.pendingSemanticConflict;
    const flushed = await this.flushDocument();
    if (!flushed) return false;

    this.busy = true;
    this.busyLabel = "Completing merge...";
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
      this.conflictModalOpen = false;
      await this.refreshGitStatusInternal(pending.repoPath);
      if (this.documentPath.length > 0) {
        const reloaded = await this.backend.reloadDocument(this.documentPath);
        await this.applyLoadedView(reloaded, true);
      }
      await this.refreshWorkspace();
      this.pushToast(
        "success",
        `Conflicts resolved in signed merge ${shortId(result.merge_commit ?? "", 7)}`,
        3500,
      );
      return true;
    } catch (error) {
      this.showError(error, "Conflict resolution failed");
      return false;
    } finally {
      this.busy = false;
      this.busyLabel = "";
    }
  }

  async pushToRemote(): Promise<boolean> {
    if (this.busy) return false;
    const repo = this.repoPath.trim();
    if (repo.length === 0) return false;
    const remote = this.selectedRemote.trim() || "origin";
    const flushed = await this.flushDocument();
    if (!flushed) return false;

    this.busy = true;
    this.busyLabel = "Pushing changes...";
    try {
      const status = await this.backend.gitStatus(repo);
      this.gitStatus = status;
      if (status.commit === null) {
        this.pushToast("error", "Create an initial commit before pushing.");
        return false;
      }
      const result = await this.backend.gitPushMain(repo, {
        expected_head: status.commit,
        remote,
      });
      this.lastPush = result;
      await this.refreshGitStatusInternal(repo);
      this.pushToast(
        "success",
        result.status === "up_to_date"
          ? "Remote is already up to date"
          : `Published to ${remote}/main`,
        3000,
      );
      return true;
    } catch (error) {
      this.showError(error, "Push failed");
      return false;
    } finally {
      this.busy = false;
      this.busyLabel = "";
    }
  }
}
