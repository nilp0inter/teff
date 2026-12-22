// Central Svelte 5 runes store coordinating the workspace, active document,
// debounced direct edits, Google Docs-style review flows, Git sync, recovery,
// live external change watching, and UI modals/drawers.

import {
  toBackendError,
  type DemoBackend,
  type DesktopBackend,
  type DocumentBackend,
  type HostedBackend,
  type HostedWorkspaceBackend,
  type TeffBackend,
} from "../api/backend";
import { createHostedPresentationPolicy, type HostedPresentationPolicy } from "../editor/hostedPresentation";
import type {
  HostedBranch,
  HostedRepository,
  HostedTreeEntry,
  HostedUser,
  PersistenceStatus,
  PublicationRecord,
  ReconciliationChoices,
  ReconciliationRecord,
  WorkspaceContext,
  WorkspaceExportBundle,
  WorkspaceRecord,
} from "../api/hostedTypes";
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

  // Hosted workspace & publication state
  hostedUser = $state<HostedUser | null>(null);
  hostedAccountLabels = $state<Record<string, string>>({});
  hostedOffline = $state(false);
  hostedWorkspace = $state.raw<HostedWorkspaceBackend | null>(null);
  hostedWorkspaces = $state<WorkspaceRecord[]>([]);
  hostedReconciliation = $state<ReconciliationRecord | null>(null);
  hostedPublications = $state<PublicationRecord[]>([]);
  hostedRemoteChanged = $state(false);
  hostedChangedPaths = $state<string[]>([]);
  hostedExpandedDirs = $state<Set<string>>(new Set());
  hostedLoadingDirs = $state<Set<string>>(new Set());
  hostedTreeLoading = $state(false);
  private hostedLoadedDirs = new Set<string>();
  private hostedDirChildren = new Map<string, HostedTreeEntry[]>();
  private hostedLocalDocs: string[] = [];
  hostedPersistence = $state<PersistenceStatus>({ supported: false, persisted: null, last_error: null });

  statusActivity = $derived.by(() => {
    if (this.busy) {
      return this.busyLabel || "Working...";
    }
    if (this.workspaceLoading) {
      return "Opening folder...";
    }
    if (this.hostedTreeLoading) {
      return "Fetching files from GitHub...";
    }
    if (this.hostedLoadingDirs.size > 0) {
      const dir = [...this.hostedLoadingDirs][0]!;
      return `Loading ${dir}/...`;
    }
    return "";
  });
  hostedStaleRecovery = $state<{ path: string; savedBody: string; localBody: string } | null>(null);
  hostedAccountModalOpen = $state(false);
  hostedRepoModalOpen = $state(false);
  hostedConflictModalOpen = $state(false);
  publishModalOpen = $state(false);
  lastPublish = $state<{ oid: string; url: string } | null>(null);
  private unlistenHostedSession: (() => void) | null = null;
  private unlistenHostedStorage: (() => void) | null = null;
  private remotePollTimer: ReturnType<typeof setInterval> | null = null;
  private focusHandler: (() => void) | null = null;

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

  constructor(backend: TeffBackend) {
    this.backend = backend;
    this.isDemoMode = backend.mode === "demo";
    if (backend.mode === "hosted") {
      this.hostedUser = backend.getSession().user;
      if (this.hostedUser) {
        this.hostedAccountLabels = {
          [this.hostedUser.actor]: this.hostedUser.login,
        };
      }
      this.hostedOffline = backend.offline;
      this.hostedPersistence = backend.persistence;
    }
    this.applyTheme(this.theme);
  }

  get isHosted(): boolean {
    return this.backend.mode === "hosted";
  }

  get hostedBackend(): HostedBackend | null {
    return this.backend.mode === "hosted" ? this.backend : null;
  }

  get localBackend(): DesktopBackend | DemoBackend | null {
    return this.backend.mode === "hosted" ? null : this.backend;
  }

  /** Shared document client captured before each async operation. */
  get documents(): DocumentBackend | null {
    if (this.backend.mode === "hosted") return this.hostedWorkspace;
    return this.backend;
  }

  get workspaceContext(): WorkspaceContext | null {
    if (this.backend.mode === "hosted") {
      const ws = this.hostedWorkspace?.workspace;
      if (!ws) return null;
      return {
        mode: "hosted",
        scope: {
          instance_id: ws.instance_id,
          user_id: ws.user_id,
          repository_id: ws.repository_id,
          workspace_id: ws.workspace_id,
        },
        repository_full_name: ws.repository_full_name,
        owner: ws.owner,
        name: ws.name,
        ref_id: ws.ref_id,
        ref_name: ws.ref_name,
        base_head_oid: ws.base_head_oid,
        base_tree_oid: ws.base_tree_oid,
      };
    }
    if (!this.workspace) return null;
    return { mode: this.backend.mode, root_path: this.workspace.root };
  }

  createPresentationPolicy(): HostedPresentationPolicy | null {
    const hw = this.hostedWorkspace;
    if (!hw || !this.documentPath) return null;
    const ws = hw.workspace;
    return createHostedPresentationPolicy({
      repositoryFullName: ws.repository_full_name,
      refName: ws.ref_name,
      documentPath: this.documentPath,
      fetchAssetBlob: (repoPath) => hw.fetchAssetBlob(repoPath),
      navigateDocument: (repoPath) => {
        void this.openDocument(repoPath);
      },
    });
  }

  get effectiveActor(): string {
    // Hosted actors are immutable `github:<id>` identities from the verified session.
    if (this.backend.mode === "hosted") {
      if (this.hostedUser) return this.hostedUser.actor;
      const wsUser = this.hostedWorkspace?.workspace.user_id;
      return wsUser ? `github:${wsUser}` : "github:unknown";
    }
    const trimmed = this.actor.trim();
    if (trimmed.length > 0) return trimmed;
    if (this.gitIdentity.name && this.gitIdentity.name.trim().length > 0) {
      return this.gitIdentity.name.trim();
    }
    return "local-user";
  }

  /** Resolves an immutable actor ID (e.g. `github:1224006`) to a human label (`@nilp0inter`). */
  displayActor(actor: string | null | undefined): string {
    if (!actor) return "";
    if (this.hostedUser && actor === this.hostedUser.actor) {
      return `@${this.hostedUser.login}`;
    }
    const cachedLogin = this.hostedAccountLabels[actor];
    if (cachedLogin) {
      return `@${cachedLogin}`;
    }
    return actor;
  }

  get currentRelativePath(): string | null {
    if (this.documentPath.length === 0) return null;
    if (this.backend.mode === "hosted") return this.documentPath;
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
    if (this.backend.mode === "hosted") {
      const hb = this.backend;
      this.unlistenHostedSession = hb.onSessionChanged((session) => {
        this.hostedUser = session.user;
        if (session.user) {
          this.hostedAccountLabels = {
            ...this.hostedAccountLabels,
            [session.user.actor]: session.user.login,
          };
        } else {
          this.stopHostedPolling();
        }
      });
      void hb
        .listKnownAccounts()
        .then((accounts) => {
          const next = { ...this.hostedAccountLabels };
          for (const entry of accounts) {
            next[entry.user.actor] = entry.user.login;
          }
          if (this.hostedUser) {
            next[this.hostedUser.actor] = this.hostedUser.login;
          }
          this.hostedAccountLabels = next;
        })
        .catch(() => undefined);
      this.unlistenHostedStorage = hb.onStorageEvent((event) => {
        if (event.kind === "local_data_forgotten") {
          this.generation += 1;
          this.hostedWorkspace = null;
          this.hostedWorkspaces = [];
          this.resetHostedTreeState();
          this.view = null;
          this.documentPath = "";
          this.workspace = null;
          this.hostedReconciliation = null;
          this.hostedPublications = [];
          this.stopHostedPolling();
          return;
        }
        if (event.workspace_id && event.workspace_id === this.hostedWorkspace?.workspace.workspace_id) {
          void this.refreshHostedStatus();
        }
      });
      this.focusHandler = () => {
        void this.refreshHostedStatus();
      };
      if (typeof window !== "undefined") {
        window.addEventListener("focus", this.focusHandler);
      }
      await this.refreshHostedWorkspaces();
      if (this.hostedWorkspaces.length > 0) {
        await this.selectHostedWorkspace(this.hostedWorkspaces[0]!);
      } else if (this.hostedUser && !this.hostedOffline) {
        this.hostedRepoModalOpen = true;
      }
      return;
    }

    const local = this.backend;
    try {
      this.unlistenWatcher = await local.onDocumentChanged((payload) => {
        void this.handleExternalFileChange(payload.path, payload.content_token);
      });
    } catch {
      // Watcher optional outside Tauri.
    }

    const savedWorkspace = readStorage("teff.workspace", "");
    const savedDoc = readStorage("teff.lastDocument", "");
    let initialWorkspace = savedWorkspace;
    if (initialWorkspace.length === 0) {
      try {
        initialWorkspace = (await local.defaultWorkspacePath()) ?? "";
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

    const firstDoc = this.workspace?.entries.find((entry) => !entry.is_dir);
    if (firstDoc !== undefined) {
      await this.openDocument(firstDoc.path, true);
    }
  }

  private stopHostedPolling(): void {
    if (this.remotePollTimer !== null) {
      clearInterval(this.remotePollTimer);
      this.remotePollTimer = null;
    }
  }

  private startHostedPolling(): void {
    this.stopHostedPolling();
    if (typeof document === "undefined" || this.hostedOffline || !this.hostedUser) return;
    // Poll remote head at most once per 60 seconds while page is visible.
    this.remotePollTimer = setInterval(() => {
      if (document.visibilityState !== "visible") return;
      const hw = this.hostedWorkspace;
      if (!hw || !this.hostedUser || this.hostedOffline) return;
      void hw
        .checkRemoteHead()
        .then((res) => {
          this.hostedRemoteChanged = res.changed;
        })
        .catch(() => undefined);
    }, 60_000);
  }

  destroy(): void {
    this.stopSuggestionTimer();
    this.stopHostedPolling();
    if (this.debounceTimer !== null) {
      clearTimeout(this.debounceTimer);
      this.debounceTimer = null;
    }
    this.unlistenWatcher?.();
    this.unlistenWatcher = null;
    this.unlistenHostedSession?.();
    this.unlistenHostedSession = null;
    this.unlistenHostedStorage?.();
    this.unlistenHostedStorage = null;
    if (this.focusHandler && typeof window !== "undefined") {
      window.removeEventListener("focus", this.focusHandler);
      this.focusHandler = null;
    }
    const local = this.localBackend;
    if (local) {
      void local.watchDocument(null, null).catch(() => {});
    }
    if (this.backend.mode === "hosted") {
      this.backend.dispose();
    }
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
    const local = this.localBackend;
    if (!local) return;
    try {
      const identity = await local.gitUserIdentity(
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
    const local = this.localBackend;
    if (!local) return false;
    const trimmed = rootPath.trim();
    if (trimmed.length === 0) return false;
    this.workspaceLoading = true;
    try {
      const listing = await local.listWorkspaceFiles(trimmed);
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
    if (this.backend.mode === "hosted") {
      await this.refreshHostedTree();
      return;
    }
    if (this.workspace === null) return;
    try {
      this.workspace = await this.backend.listWorkspaceFiles(this.workspace.root);
    } catch {
      // Keep previous workspace tree on transient error.
    }
  }

  async pickAndOpenWorkspace(): Promise<void> {
    const local = this.localBackend;
    if (!local) {
      this.hostedRepoModalOpen = true;
      return;
    }
    const picked = await local.pickWorkspaceFolder(this.workspace?.root);
    if (picked !== null) {
      await this.loadWorkspace(picked, true);
    }
  }

  async pickAndOpenDocument(): Promise<void> {
    const local = this.localBackend;
    if (!local) return;
    const picked = await local.pickMarkdownFile(this.workspace?.root);
    if (picked !== null) {
      await this.openDocument(picked);
    }
  }

  async createNewDocument(relativeName: string, folderPath?: string): Promise<boolean> {
    const docs = this.documents;
    if (!docs) {
      this.pushToast("error", "Open a project or repository first.");
      return false;
    }
    let clean = relativeName.trim().replace(/^\/+/, "");
    if (clean.length === 0) return false;
    if (!/\.(md|markdown)$/i.test(clean)) {
      clean += ".md";
    }
    const target =
      this.backend.mode === "hosted"
        ? folderPath && folderPath.length > 0
          ? `${folderPath.replace(/\/+$/, "")}/${clean}`
          : clean
        : `${normalizePath(folderPath || this.workspace?.root || "").replace(/\/+$/, "")}/${clean}`;
    try {
      if (!(await this.flushDocument())) return false;
      const created = await docs.createDocument(target);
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
    const local = this.localBackend;
    if (!local) {
      this.pushToast(
        "info",
        "Git tracks files, not empty folders. Create a document with a folder path instead.",
      );
      return false;
    }
    const base = parentPath || this.workspace?.root;
    if (!base) return false;
    const clean = relativeName.trim().replace(/^\/+|\/+$/g, "");
    if (clean.length === 0) return false;
    const target = `${normalizePath(base).replace(/\/+$/, "")}/${clean}`;
    try {
      await local.createDirectory(target);
      await this.refreshWorkspace();
      this.pushToast("success", `Created folder ${clean}`);
      return true;
    } catch (error) {
      this.showError(error, "Could not create folder");
      return false;
    }
  }

  async renameFile(fromPath: string, newName: string): Promise<boolean> {
    const docs = this.documents;
    if (!docs) return false;
    let clean = newName.trim();
    if (clean.length === 0) return false;
    if (!/\.(md|markdown)$/i.test(clean)) {
      clean += ".md";
    }
    const target =
      this.backend.mode === "hosted"
        ? fromPath.includes("/") && !clean.includes("/")
          ? `${fromPath.slice(0, fromPath.lastIndexOf("/") + 1)}${clean}`
          : clean
        : `${dirname(fromPath)}/${clean}`;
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
      const moved = await docs.renameDocument(fromPath, target);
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

    const local = this.localBackend;
    if (local) {
      void local.watchDocument(next.path, next.content_token).catch(() => {});
    }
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
    const name = trimmed.split(/[\\/]/).pop() || trimmed;
    this.busy = true;
    this.busyLabel = `Opening ${name}...`;
    try {
      const docs = this.documents;
      if (!docs) return false;
      const loaded = await docs.openDocument(trimmed);
      if (gen !== this.generation) return false;
      await this.applyLoadedView(loaded, true);
      if (this.localBackend) {
        await this.detectRepoForDocument(loaded.path);
      }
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
      const docs = this.documents;
      if (!docs) return false;
      const loaded = await docs.reloadDocument(this.documentPath);
      if (gen !== this.generation) return false;
      await this.applyLoadedView(loaded, true);
      await this.refreshWorkspace();
      if (this.localBackend && this.repoPath.length > 0) {
        void this.refreshGitStatusInternal(this.repoPath);
      }
      if (!quiet) {
        this.pushToast("info", this.isHosted ? "Reloaded latest browser draft" : "Reloaded latest version from disk", 2400);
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
    const local = this.localBackend;
    if (!local) return;
    const dir = dirname(docPath);
    try {
      const root = normalizePath(await local.gitRepoRoot(dir));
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
    const docs = this.documents;
    if (!docs) {
      this.saveState = "error";
      return false;
    }
    const localBodySnapshot = editor.getBody();
    try {
      const next = await docs.directEdit(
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
      if (this.localBackend) {
        void this.localBackend
          .watchDocument(next.path, next.content_token)
          .catch(() => {});
        if (this.repoPath.length > 0) {
          void this.refreshGitStatusInternal(this.repoPath);
        }
      } else if (this.hostedWorkspace) {
        this.hostedPersistence = await this.hostedWorkspace.getPersistenceStatus();
        this.hostedChangedPaths = await this.hostedWorkspace.listChangedPaths();
      }
      return true;
    } catch (error) {
      if (gen !== this.generation) return false;
      // Never discard unsaved user typing or claim "saved" on failure.
      this.saveState = "error";
      const err = toBackendError(error);
      if (this.hostedWorkspace && err.code === "stale_content_token") {
        const latest = await this.hostedWorkspace.openDocument(view.path).catch(() => null);
        if (latest) {
          this.hostedStaleRecovery = {
            path: view.path,
            savedBody: latest.body,
            localBody: localBodySnapshot,
          };
        }
      }
      this.showError(error, "Save failed; unsaved changes kept");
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
        if (this.hostedWorkspace) {
          void this.refreshHostedStatus();
        } else if (this.repoPath.length > 0) {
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
    const ok = await this.createThread("Adding comment...", draft.body, (current) => {
      const docs = this.documents;
      if (!docs) throw new Error("No document backend active.");
      return docs.addComment(current.path, current.content_token, {
        actor: this.effectiveActor,
        ...draft.range,
        text: draft.text.trim(),
      });
    });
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
      const docs = this.documents;
      if (!docs) throw new Error("No document backend active.");
      if (id && target.versionId) {
        const base = { discussion_id: id, version_id: target.versionId };
        const step: ReviewStep = replacement === originalText
          ? { ...base, kind: "withdraw" }
          : { ...base, kind: "revise", replacement };
        saved = await docs.review(view.path, view.content_token, { actor, steps: [step], preview: false });
      } else if (id) {
        if (replacement === originalText) return view;
        saved = await docs.suggest(view.path, view.content_token, {
          actor, discussion_id: id, replacement, reason: "",
        });
      } else {
        saved = await docs.addSuggestion(view.path, view.content_token, {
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
      (current) => {
        const docs = this.documents;
        if (!docs) throw new Error("No document backend active.");
        return reopen
          ? docs.reopen(current.path, current.content_token, request)
          : docs.reply(current.path, current.content_token, request);
      },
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
      (current) => {
        const docs = this.documents;
        if (!docs) throw new Error("No document backend active.");
        return docs.resolve(current.path, current.content_token, {
          actor: this.effectiveActor,
          discussion_id: discussionId,
        });
      },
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
      const docs = this.documents;
      if (!docs) throw new Error("No document backend active.");
      return docs.review(view.path, view.content_token, {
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
      const docs = this.documents;
      if (!docs) return false;
      const result = await docs.review(view.path, view.content_token, {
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
      (current) => {
        const docs = this.documents;
        if (!docs) throw new Error("No document backend active.");
        return docs.reattach(current.path, current.content_token, {
          actor: this.effectiveActor,
          discussion_id: discussionId,
          start: range.start,
          end: range.end,
          reason: reason.trim(),
        });
      },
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
    if (this.hostedWorkspace) {
      try {
        const hist = await this.hostedWorkspace.history(this.documentPath || undefined, 25);
        this.recentCommits = hist.nodes.map((node) => ({
          sha: node.oid,
          short_sha: node.oid.slice(0, 7),
          author: node.author.user?.login ?? node.author.name,
          relative_date: node.committedDate,
          subject: node.messageHeadline,
        }));
      } catch {
        this.recentCommits = [];
      }
      return;
    }
    const local = this.localBackend;
    if (!local || this.repoPath.length === 0) {
      this.recentCommits = [];
      return;
    }
    try {
      this.recentCommits = await local.gitRecentCommits(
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
      const docs = this.documents;
      if (!docs) return false;
      const result = await docs.recoverDocument(
        this.view.path,
        this.view.content_token,
        request,
      );
      this.lastRecoveryReceipt = result.receipt;
      await this.applyLoadedView(result.document, true);
      void this.refreshWorkspace();
      if (this.hostedWorkspace) {
        void this.refreshHostedStatus();
      } else if (this.localBackend && this.repoPath.length > 0) {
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
    const local = this.localBackend;
    if (!local) return;
    try {
      const remotes = await local.gitRemotes(repo);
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
    const local = this.localBackend;
    if (!local) return;
    try {
      this.gitStatus = await local.gitStatus(repo);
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
        const local = this.localBackend;
        if (!local) return null;
        token = (await local.openDocument(abs)).content_token;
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
    const local = this.localBackend;
    if (!local) {
      this.busy = false;
      return false;
    }
    try {
      const root = normalizePath(await local.gitRepoRoot(repo));
      const status = await local.gitStatus(repo);
      this.gitStatus = status;
      const documents = await this.buildDocumentTokens(root, relativePaths);
      if (documents === null) return false;
      const committed = await local.gitCommitSigned(repo, {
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
    const local = this.localBackend;
    if (!local) {
      this.busy = false;
      return false;
    }
    try {
      const root = normalizePath(await local.gitRepoRoot(repo));
      const status = await local.gitStatus(repo);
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
      const result = await local.semanticMerge(repo, request);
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
        const reloaded = await local.reloadDocument(this.documentPath);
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
    const local = this.localBackend;
    if (!local || this.busy || this.pendingSemanticConflict === null) return false;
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
      const result = await local.resolveSemanticConflicts(
        pending.repoPath,
        request,
      );
      this.lastSemanticMerge = result;
      this.pendingSemanticConflict = null;
      this.conflictModalOpen = false;
      await this.refreshGitStatusInternal(pending.repoPath);
      if (this.documentPath.length > 0) {
        const reloaded = await local.reloadDocument(this.documentPath);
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

  // ---------- Hosted workspace, reconciliation, publication, and account flows ----------

  async refreshHostedWorkspaces(): Promise<void> {
    const hb = this.hostedBackend;
    if (!hb) return;
    if (this.hostedUser) {
      this.hostedWorkspaces = await hb.listWorkspaces(this.hostedUser.id);
      return;
    }
    const accounts = await hb.listKnownAccounts();
    const lists = await Promise.all(accounts.map((a) => hb.listWorkspaces(a.user.id)));
    this.hostedWorkspaces = lists.flat().sort((a, b) => b.updated_at - a.updated_at);
  }

  async createAndSelectHostedWorkspace(repository: HostedRepository, branch: HostedBranch): Promise<boolean> {
    const hb = this.hostedBackend;
    const user = this.hostedUser;
    if (!hb || !user) return false;
    const ws = await hb.createWorkspace({ userId: user.id, repository, branch });
    await this.refreshHostedWorkspaces();
    return this.selectHostedWorkspace(ws);
  }

  async selectHostedWorkspace(ws: WorkspaceRecord): Promise<boolean> {
    const hb = this.hostedBackend;
    if (!hb) return false;
    if (this.hostedWorkspace && !(await this.flushDocument())) {
      return false;
    }
    this.generation += 1;
    const bound = hb.bindWorkspace(ws);
    this.hostedWorkspace = bound;
    this.resetHostedTreeState();
    this.repoPath = ws.repository_full_name;
    this.view = null;
    this.documentPath = "";
    this.hostedRemoteChanged = false;
    await this.refreshHostedTree(true);
    await this.refreshHostedStatus();
    this.startHostedPolling();
    const first = this.workspace?.entries.find((e) => !e.is_dir);
    if (first) {
      await this.openDocument(first.path, true);
    }
    return true;
  }

  private resetHostedTreeState(): void {
    this.hostedExpandedDirs = new Set();
    this.hostedLoadingDirs = new Set();
    this.hostedTreeLoading = false;
    this.hostedLoadedDirs = new Set();
    this.hostedDirChildren = new Map();
    this.hostedLocalDocs = [];
  }

  isHostedDirExpanded(dirPath: string): boolean {
    return this.hostedExpandedDirs.has(dirPath);
  }

  isHostedDirLoading(dirPath: string): boolean {
    return this.hostedLoadingDirs.has(dirPath);
  }

  async toggleHostedDir(dirPath: string): Promise<void> {
    if (this.hostedExpandedDirs.has(dirPath)) {
      const next = new Set(this.hostedExpandedDirs);
      next.delete(dirPath);
      this.hostedExpandedDirs = next;
      return;
    }
    const next = new Set(this.hostedExpandedDirs);
    next.add(dirPath);
    this.hostedExpandedDirs = next;
    if (!this.hostedLoadedDirs.has(dirPath)) {
      await this.loadHostedDir(dirPath);
    }
  }

  private async loadHostedDir(dirPath: string): Promise<void> {
    const hw = this.hostedWorkspace;
    if (!hw || this.hostedOffline || !this.hostedUser || this.hostedLoadingDirs.has(dirPath)) {
      return;
    }
    const wsId = hw.workspace.workspace_id;
    const gen = this.generation;
    const loading = new Set(this.hostedLoadingDirs);
    loading.add(dirPath);
    this.hostedLoadingDirs = loading;
    try {
      const entries = await hw.listTree(dirPath);
      if (this.generation !== gen || this.hostedWorkspace?.workspace.workspace_id !== wsId) {
        return;
      }
      this.hostedDirChildren.set(dirPath, entries);
      this.hostedLoadedDirs.add(dirPath);
      this.rebuildHostedWorkspaceEntries(hw);
    } catch (error) {
      if (this.generation === gen && this.hostedWorkspace?.workspace.workspace_id === wsId) {
        const nextExpanded = new Set(this.hostedExpandedDirs);
        nextExpanded.delete(dirPath);
        this.hostedExpandedDirs = nextExpanded;
        this.showError(error, "Could not list repository files");
      }
    } finally {
      if (this.hostedLoadingDirs.has(dirPath)) {
        const nextLoading = new Set(this.hostedLoadingDirs);
        nextLoading.delete(dirPath);
        this.hostedLoadingDirs = nextLoading;
      }
    }
  }

  private rebuildHostedWorkspaceEntries(hw: HostedWorkspaceBackend): void {
    const makeDir = (path: string) => {
      const parts = path.split("/");
      return {
        path,
        relative_path: path,
        name: parts[parts.length - 1] ?? path,
        is_dir: true,
        open_discussions: 0,
        pending_suggestions: 0,
        has_desync: false,
        valid: true,
        ambiguous: false,
        inspected: false,
        modified_ms: null,
      };
    };
    const seen = new Map<string, ReturnType<typeof makeDir>>();
    for (const p of this.hostedLocalDocs) {
      const parts = p.split("/");
      let prefix = "";
      for (let i = 0; i < parts.length - 1; i += 1) {
        prefix = prefix.length === 0 ? parts[i]! : `${prefix}/${parts[i]!}`;
        if (!seen.has(prefix)) seen.set(prefix, makeDir(prefix));
      }
      seen.set(p, {
        path: p,
        relative_path: p,
        name: parts[parts.length - 1] ?? p,
        is_dir: false,
        open_discussions: 0,
        pending_suggestions: 0,
        has_desync: false,
        valid: true,
        ambiguous: false,
        inspected: false,
        modified_ms: null,
      });
    }
    for (const entries of this.hostedDirChildren.values()) {
      for (const entry of entries) {
        if (entry.kind === "dir") {
          seen.set(entry.path, makeDir(entry.path));
        } else if (
          entry.kind === "file" &&
          /\.(md|markdown)$/i.test(entry.name) &&
          !seen.has(entry.path)
        ) {
          seen.set(entry.path, {
            path: entry.path,
            relative_path: entry.path,
            name: entry.name,
            is_dir: false,
            open_discussions: 0,
            pending_suggestions: 0,
            has_desync: false,
            valid: true,
            ambiguous: false,
            inspected: false,
            modified_ms: null,
          });
        }
      }
    }
    const comparePaths = (a: string, b: string): number => {
      const pa = a.split("/");
      const pb = b.split("/");
      const len = Math.min(pa.length, pb.length);
      for (let i = 0; i < len; i += 1) {
        const cmp = pa[i]!.localeCompare(pb[i]!);
        if (cmp !== 0) return cmp;
      }
      return pa.length - pb.length;
    };
    this.workspace = {
      root: hw.workspace.repository_full_name,
      name: hw.workspace.name,
      repo_root: hw.workspace.repository_full_name,
      entries: [...seen.values()].sort((a, b) =>
        comparePaths(a.relative_path, b.relative_path),
      ),
    };
  }

  async refreshHostedTree(autoExpandLocalParents = false): Promise<void> {
    const hw = this.hostedWorkspace;
    if (!hw) return;
    const wsId = hw.workspace.workspace_id;
    const gen = this.generation;
    const localPaths = await hw.listLocalDocs();
    if (this.generation !== gen || this.hostedWorkspace?.workspace.workspace_id !== wsId) {
      return;
    }
    this.hostedLocalDocs = localPaths;
    if (autoExpandLocalParents) {
      const nextExpanded = new Set(this.hostedExpandedDirs);
      for (const p of localPaths) {
        const parts = p.split("/");
        let prefix = "";
        for (let i = 0; i < parts.length - 1; i += 1) {
          prefix = prefix.length === 0 ? parts[i]! : `${prefix}/${parts[i]!}`;
          nextExpanded.add(prefix);
        }
      }
      this.hostedExpandedDirs = nextExpanded;
    }
    if (!this.hostedOffline && this.hostedUser) {
      this.hostedTreeLoading = true;
      const dirsToFetch = [
        ...new Set(["", ...this.hostedLoadedDirs, ...this.hostedExpandedDirs]),
      ];
      try {
        const settled = await Promise.allSettled(
          dirsToFetch.map(async (dir) => [dir, await hw.listTree(dir)] as const),
        );
        if (this.generation !== gen || this.hostedWorkspace?.workspace.workspace_id !== wsId) {
          return;
        }
        const nextChildren = new Map<string, HostedTreeEntry[]>();
        let firstError: unknown = null;
        for (let i = 0; i < settled.length; i += 1) {
          const dir = dirsToFetch[i]!;
          const result = settled[i]!;
          if (result.status === "fulfilled") {
            const [, entries] = result.value;
            nextChildren.set(dir, entries);
            if (dir !== "") this.hostedLoadedDirs.add(dir);
          } else {
            const err = toBackendError(result.reason);
            if (dir === "" || err.code !== "not_found") {
              if (firstError === null) firstError = result.reason;
            }
          }
        }
        this.hostedDirChildren = nextChildren;
        if (firstError !== null) {
          this.showError(firstError, "Could not list repository files");
        }
      } finally {
        if (this.generation === gen && this.hostedWorkspace?.workspace.workspace_id === wsId) {
          this.hostedTreeLoading = false;
        }
      }
    }
    this.rebuildHostedWorkspaceEntries(hw);
  }

  async refreshHostedStatus(): Promise<void> {
    const hw = this.hostedWorkspace;
    if (!hw) return;
    await hw.refreshWorkspaceRecord();
    this.hostedReconciliation = await hw.getReconciliation();
    this.hostedPublications = await hw.listPublications();
    this.hostedChangedPaths = await hw.listChangedPaths();
    this.hostedPersistence = await hw.getPersistenceStatus();
  }

  async reconcileHosted(): Promise<boolean> {
    const hw = this.hostedWorkspace;
    if (!hw || this.busy) return false;
    if (!(await this.flushDocument())) return false;
    this.busy = true;
    this.busyLabel = "Checking upstream changes...";
    try {
      const outcome = await hw.reconcile();
      await this.refreshHostedStatus();
      if (outcome.status === "clean") {
        this.hostedRemoteChanged = false;
        this.hostedConflictModalOpen = false;
        if (this.documentPath) await this.reloadDocument(true);
        this.pushToast("success", "Up to date with GitHub", 2600);
        return true;
      }
      this.hostedReconciliation = outcome.reconciliation;
      this.hostedConflictModalOpen = true;
      this.pushToast("warn", "Conflicts need your choice before continuing", 4500);
      return false;
    } catch (error) {
      this.showError(error, "Reconciliation failed");
      return false;
    } finally {
      this.busy = false;
      this.busyLabel = "";
    }
  }

  async applyHostedReconciliation(choices: ReconciliationChoices): Promise<boolean> {
    const hw = this.hostedWorkspace;
    const rec = this.hostedReconciliation;
    if (!hw || !rec || this.busy) return false;
    this.busy = true;
    this.busyLabel = "Applying reconciliation...";
    try {
      await hw.applyReconciliation(rec, choices);
      this.hostedReconciliation = null;
      this.hostedConflictModalOpen = false;
      this.hostedRemoteChanged = false;
      await this.refreshHostedStatus();
      if (this.documentPath) await this.reloadDocument(true);
      this.pushToast("success", "Conflicts resolved locally", 3000);
      return true;
    } catch (error) {
      this.showError(error, "Could not apply reconciliation choices");
      return false;
    } finally {
      this.busy = false;
      this.busyLabel = "";
    }
  }

  async publishHostedWorkspace(options: {
    strategy: "pr" | "direct";
    headline: string;
    body: string;
    pr_title?: string;
    pr_body?: string;
  }): Promise<boolean> {
    const hw = this.hostedWorkspace;
    if (!hw || this.busy) return false;
    if (!(await this.flushDocument())) return false;
    this.busy = true;
    this.busyLabel = "Publishing to GitHub...";
    try {
      const result = await hw.publish(options);
      await this.refreshHostedStatus();
      await this.refreshHostedWorkspaces();
      if (result.publication.commit_oid) {
        this.lastPublish = {
          oid: result.publication.commit_oid,
          url: result.publication.commit_url ?? "",
        };
      }
      if (result.publication.pull_request) {
        this.pushToast(
          "success",
          `Published PR #${result.publication.pull_request.number}`,
          4000,
        );
      } else {
        this.pushToast("success", `Published to ${result.publication.target_ref_name}`, 3200);
      }
      return true;
    } catch (error) {
      await this.refreshHostedStatus();
      this.showError(error, "Publication stopped; draft preserved");
      return false;
    } finally {
      this.busy = false;
      this.busyLabel = "";
    }
  }

  async recoverHostedPublicationItem(pub: PublicationRecord): Promise<boolean> {
    const hw = this.hostedWorkspace;
    const user = this.hostedUser;
    if (!hw || !user || this.busy) return false;
    this.busy = true;
    this.busyLabel = "Checking GitHub for publication outcome...";
    try {
      const res = await hw.recoverPublication(pub, user.node_id);
      await this.refreshHostedStatus();
      if (res.status === "complete") {
        this.pushToast("success", "Recovered completed publication from GitHub", 3500);
        return true;
      }
      this.pushToast("warn", "Publication outcome is still uncertain; snapshot retained", 4500);
      return false;
    } catch (error) {
      this.showError(error, "Could not verify publication on GitHub");
      return false;
    } finally {
      this.busy = false;
      this.busyLabel = "";
    }
  }

  async resolveStaleRecoveryUseSaved(): Promise<void> {
    const stale = this.hostedStaleRecovery;
    if (!stale) return;
    this.hostedStaleRecovery = null;
    await this.reloadDocument(true);
  }

  async resolveStaleRecoveryApplyMine(): Promise<boolean> {
    const hw = this.hostedWorkspace;
    const stale = this.hostedStaleRecovery;
    if (!hw || !stale) return false;
    try {
      const next = await hw.commitRecoveryBody(stale.path, stale.localBody);
      this.hostedStaleRecovery = null;
      await this.applyLoadedView(next, true);
      this.saveState = "saved";
      this.pushToast("success", "Applied your body to the latest saved browser draft", 3000);
      return true;
    } catch (error) {
      this.showError(error, "Still out of sync; both bodies preserved");
      return false;
    }
  }

  async exportHostedWorkspace(): Promise<void> {
    const hw = this.hostedWorkspace;
    if (!hw) return;
    const bundle = await hw.exportBundle();
    const json = JSON.stringify(bundle, null, 2);
    const name = `teff-${hw.workspace.owner}-${hw.workspace.name}-${hw.workspace.workspace_id.slice(0, 8)}.json`;
    const blob = new Blob([json], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = name;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }

  async importHostedWorkspace(bundle: WorkspaceExportBundle): Promise<boolean> {
    const hb = this.hostedBackend;
    const userId = this.hostedUser?.id ?? bundle.workspace.user_id;
    if (!hb) return false;
    try {
      const imported = await hb.importWorkspaceBundle(bundle, userId);
      await this.refreshHostedWorkspaces();
      await this.selectHostedWorkspace(imported);
      this.pushToast(
        "success",
        imported.imported_from_other_owner
          ? "Imported as local copy (owner verification required before publishing)"
          : "Imported workspace draft",
        4000,
      );
      return true;
    } catch (error) {
      this.showError(error, "Import failed");
      return false;
    }
  }

  async downloadRawCurrentDocument(): Promise<void> {
    const hw = this.hostedWorkspace;
    if (!hw || !this.documentPath) return;
    await hw.downloadRawMarkdown(this.documentPath);
  }

  async logoutHosted(): Promise<boolean> {
    const hb = this.hostedBackend;
    if (!hb) return false;
    if (!(await this.flushDocument())) {
      this.pushToast("error", "Save or export your pending edits before signing out.");
      return false;
    }
    try {
      await hb.logout();
      this.stopHostedPolling();
      this.hostedUser = null;
      this.hostedWorkspace = null;
      this.resetHostedTreeState();
      this.view = null;
      this.documentPath = "";
      this.workspace = null;
      this.pushToast("info", "Signed out of this browser. Local drafts remain saved; GitHub authorization is unchanged.", 4500);
      return true;
    } catch (error) {
      this.showError(error, "Sign-out failed; browser cookies may still be active");
      return false;
    }
  }

  async disconnectHosted(): Promise<boolean> {
    const hb = this.hostedBackend;
    if (!hb) return false;
    try {
      await hb.disconnect(true);
      this.stopHostedPolling();
      this.hostedUser = null;
      this.hostedWorkspace = null;
      this.resetHostedTreeState();
      this.view = null;
      this.documentPath = "";
      this.workspace = null;
      this.pushToast("success", "Disconnected GitHub authorization across all devices. Local drafts remain saved.", 4500);
      return true;
    } catch (error) {
      this.showError(error, "Could not confirm GitHub disconnection; retry or revoke on GitHub");
      return false;
    }
  }

  async forgetHostedLocalData(): Promise<boolean> {
    const hb = this.hostedBackend;
    const userId = this.hostedUser?.id ?? this.hostedWorkspace?.workspace.user_id;
    if (!hb || !userId) return false;
    await hb.forgetLocalData(userId);
    this.stopHostedPolling();
    this.hostedWorkspace = null;
    this.hostedWorkspaces = [];
    this.resetHostedTreeState();
    this.view = null;
    this.documentPath = "";
    this.workspace = null;
    this.hostedReconciliation = null;
    this.hostedPublications = [];
    this.hostedChangedPaths = [];
    this.pushToast("info", "Local browser drafts deleted. GitHub repositories and sessions are unchanged.", 4000);
    return true;
  }

  async pushToRemote(): Promise<boolean> {
    const local = this.localBackend;
    if (!local || this.busy) return false;
    const repo = this.repoPath.trim();
    if (repo.length === 0) return false;
    const remote = this.selectedRemote.trim() || "origin";
    const flushed = await this.flushDocument();
    if (!flushed) return false;

    this.busy = true;
    this.busyLabel = "Pushing changes...";
    try {
      const status = await local.gitStatus(repo);
      this.gitStatus = status;
      if (status.commit === null) {
        this.pushToast("error", "Create an initial commit before pushing.");
        return false;
      }
      const result = await local.gitPushMain(repo, {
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
