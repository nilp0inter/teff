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
  DecisionChoice,
  DiscussionView,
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
  TeffEditor,
} from "../editor/editor";
import { decodeUtf8, encodeUtf8, type ByteRange } from "../editor/offsets";
import type { OutlineHeading } from "../editor/rendered";
import {
  dirname,
  joinRepoFilePath,
  normalizePath,
  relativePathWithin,
  shortId,
} from "../ui/format";

export type ThemePreference = "system" | "light" | "dark";
export type SidebarTab = "files" | "outline";
export type MarginFilter = "open" | "attention" | "resolved" | "all";
export type SaveState = "saved" | "dirty" | "saving" | "error";

export interface ToastItem {
  id: number;
  kind: "info" | "success" | "error" | "warn";
  message: string;
}

export interface DraftComment {
  range: ByteRange;
  excerpt: string;
}

export interface DraftSuggestion {
  range: ByteRange;
  originalText: string;
  replacement: string;
  reason: string;
  comment: string;
  source: "inline" | "popover";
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
  marginOpen = $state(true);
  marginFilter = $state<MarginFilter>("open");
  selectedDiscussionId = $state<string | null>(null);
  draftComment = $state<DraftComment | null>(null);
  draftSuggestion = $state<DraftSuggestion | null>(null);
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

  get openDiscussionCount(): number {
    if (this.view === null) return 0;
    return this.view.discussions.filter((d) => d.thread_status !== "resolved")
      .length;
  }

  get attentionDiscussionCount(): number {
    if (this.view === null) return 0;
    return this.view.discussions.filter(
      (d) =>
        !d.synced ||
        d.health !== "clean" ||
        d.conflict !== null ||
        d.opaque_quarantined ||
        d.proposals.some((p) => p.verdict === "opposed"),
    ).length;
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
        this.view,
        this.selectedDiscussionId,
        this.draftSuggestion
          ? {
              range: this.draftSuggestion.range,
              replacement: this.draftSuggestion.replacement,
            }
          : null,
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
      await this.flushDirectEdits();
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
        await this.flushDirectEdits();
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
    this.documentPath = next.path;
    this.view = next;
    this.confirmedBody = next.body;
    this.saveState = "saved";
    this.externalChangeDetected = false;
    writeStorage("teff.lastDocument", next.path);

    if (
      this.selectedDiscussionId !== null &&
      !next.discussions.some((d) => d.id === this.selectedDiscussionId)
    ) {
      this.selectedDiscussionId = null;
    }

    if (this.editor !== null) {
      if (syncEditorBody && this.editor.getBody() !== next.body) {
        this.editor.replaceBody(next.body);
      }
      this.editor.setEditable(!next.ambiguous);
      const unresolved = this.editor.updateDecorations(
        next,
        this.selectedDiscussionId,
        this.draftSuggestion
          ? {
              range: this.draftSuggestion.range,
              replacement: this.draftSuggestion.replacement,
            }
          : null,
      );
      this.unresolvedDiscussionIds = new Set(unresolved.discussions);
      this.unresolvedProposalIds = new Set(unresolved.proposals);
      this.outline = this.editor.getOutline();
      this.formatState = this.editor.getFormatState();
    }

    if (next.discussions.some((d) => d.thread_status !== "resolved")) {
      this.marginOpen = true;
    }

    void this.backend
      .watchDocument(next.path, next.content_token)
      .catch(() => {});
  }

  async openDocument(path: string, quiet = false): Promise<boolean> {
    const trimmed = path.trim();
    if (trimmed.length === 0) return false;
    await this.flushDirectEdits();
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
      this.marginOpen = loaded.discussions.some(
        (d) => d.thread_status !== "resolved",
      );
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
    if (this.documentPath.length === 0) return false;
    this.cancelDebounce();
    this.draftSuggestion = null;
    this.editor?.setDraftSuggestion(null);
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

    if (this.saveState === "dirty") {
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

  handleEditorBodyChanged(): void {
    if (this.view === null) return;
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
      this.view = next;
      this.confirmedBody = next.body;
      this.saveState =
        editor.getBody() === next.body ? "saved" : "dirty";
      const unresolved = editor.updateDecorations(
        next,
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
    if (mode !== "suggesting" && this.draftSuggestion?.source === "popover") {
      this.cancelDraftSuggestion();
    }
    if (mode === "editing" || mode === "suggesting") {
      this.editor?.focus();
    }
  }

  // Review drafts & actions
  startDraftComment(range?: ByteRange | null): void {
    const target = range ?? this.selection;
    if (this.view === null || target === null || target.end <= target.start) {
      this.pushToast("info", "Select text in the document to add a comment.");
      return;
    }
    this.draftSuggestion = null;
    this.editor?.setDraftSuggestion(null);
    this.draftComment = {
      range: target,
      excerpt: excerptForRange(this.view.body, target),
    };
    this.marginOpen = true;
    this.selectedDiscussionId = null;
  }

  cancelDraftComment(): void {
    this.draftComment = null;
  }

  startDraftSuggestion(
    capture?: SuggestedEditCapture | null,
    source: "inline" | "popover" = "popover",
  ): void {
    if (this.view === null) return;
    this.draftComment = null;
    if (capture) {
      const keepReason =
        this.draftSuggestion?.source === "inline"
          ? this.draftSuggestion.reason
          : "";
      const keepComment =
        this.draftSuggestion?.source === "inline"
          ? this.draftSuggestion.comment
          : "";
      this.draftSuggestion = {
        range: capture.range,
        originalText: capture.originalText,
        replacement: capture.replacement,
        reason: keepReason,
        comment: keepComment,
        source,
      };
    } else {
      const target = this.selection;
      if (target === null) {
        this.pushToast("info", "Select text or place the cursor to suggest an edit.");
        return;
      }
      const original = excerptForRange(this.view.body, target);
      this.draftSuggestion = {
        range: target,
        originalText: original,
        replacement: original,
        reason: "",
        comment: "",
        source: "popover",
      };
    }
    if (source === "popover") {
      this.editor?.setDraftSuggestion({
        range: this.draftSuggestion.range,
        replacement: this.draftSuggestion.replacement,
      });
    }
    this.marginOpen = true;
    this.selectedDiscussionId = null;
  }

  updateDraftSuggestionPreview(replacement: string): void {
    if (this.draftSuggestion === null) return;
    this.draftSuggestion = {
      ...this.draftSuggestion,
      replacement,
    };
    this.editor?.syncInlineSuggestDraft(replacement);
  }

  async commitInlineSuggestion(capture: SuggestedEditCapture): Promise<boolean> {
    const reason = this.draftSuggestion?.reason ?? "";
    const comment = this.draftSuggestion?.comment ?? "";
    this.draftSuggestion = {
      range: capture.range,
      originalText: capture.originalText,
      replacement: capture.replacement,
      reason,
      comment,
      source: "inline",
    };
    return this.submitSuggestion(capture.replacement, reason, comment);
  }

  cancelDraftSuggestion(): void {
    this.draftSuggestion = null;
    this.editor?.setDraftSuggestion(null);
  }

  private runDocumentAction(
    label: string,
    action: (current: DocumentView) => Promise<DocumentView>,
    successToast?: string,
  ): Promise<DocumentView | null> {
    const run = async (): Promise<DocumentView | null> => {
      const flushed = await this.flushDirectEdits();
      if (!flushed || this.view === null) return null;
      this.busy = true;
      this.busyLabel = label;
      try {
        const next = await action(this.view);
        await this.applyLoadedView(next, true);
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

  async submitComment(text: string): Promise<boolean> {
    const draft = this.draftComment;
    if (draft === null || text.trim().length === 0) return false;
    const prevIds = new Set((this.view?.discussions ?? []).map((d) => d.id));
    const next = await this.runDocumentAction(
      "Adding comment...",
      (current) =>
        this.backend.addComment(current.path, current.content_token, {
          actor: this.effectiveActor,
          start: draft.range.start,
          end: draft.range.end,
          text: text.trim(),
        }),
    );
    if (next === null) return false;
    this.draftComment = null;
    const created = next.discussions.find((d) => !prevIds.has(d.id));
    if (created) this.selectDiscussion(created.id, false);
    this.editor?.focus();
    return true;
  }

  async submitSuggestion(
    replacement: string,
    reason: string,
    comment: string,
  ): Promise<boolean> {
    const draft = this.draftSuggestion;
    if (draft === null) return false;
    if (replacement === draft.originalText) {
      if (this.draftSuggestion === draft) {
        this.cancelDraftSuggestion();
      }
      return false;
    }
    const prevIds = new Set((this.view?.discussions ?? []).map((d) => d.id));
    if (this.draftSuggestion === draft) {
      this.draftSuggestion = null;
      this.editor?.setDraftSuggestion(null);
    }
    const next = await this.runDocumentAction(
      "Creating suggestion...",
      (current) =>
        this.backend.addSuggestion(current.path, current.content_token, {
          actor: this.effectiveActor,
          start: draft.range.start,
          end: draft.range.end,
          replacement,
          reason: reason.trim(),
          comment: comment.trim().length > 0 ? comment.trim() : null,
        }),
    );
    if (next === null) return false;
    const created = next.discussions.find((d) => !prevIds.has(d.id));
    if (created) this.selectDiscussion(created.id, false);
    this.editor?.focus();
    return true;
  }

  async replyToDiscussion(discussionId: string, body: string): Promise<boolean> {
    const trimmed = body.trim();
    if (trimmed.length === 0) return false;
    const discussion = this.view?.discussions.find((d) => d.id === discussionId);
    const isResolved = discussion?.thread_status === "resolved";
    const next = await this.runDocumentAction(
      isResolved ? "Reopening thread..." : "Sending reply...",
      (current) =>
        isResolved
          ? this.backend.reopen(current.path, current.content_token, {
              actor: this.effectiveActor,
              discussion_id: discussionId,
              body: trimmed,
            })
          : this.backend.reply(current.path, current.content_token, {
              actor: this.effectiveActor,
              discussion_id: discussionId,
              body: trimmed,
            }),
    );
    return next !== null;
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

  async addProposalRevision(
    discussionId: string,
    replacement: string,
    reason: string,
  ): Promise<boolean> {
    const next = await this.runDocumentAction(
      "Adding suggestion revision...",
      (current) =>
        this.backend.suggest(current.path, current.content_token, {
          actor: this.effectiveActor,
          discussion_id: discussionId,
          replacement,
          reason: reason.trim(),
        }),
      "Proposed revised edit",
    );
    return next !== null;
  }

  /**
   * Google Docs-style 1-click Accept: records `decide(accept)` and immediately
   * applies the accepted effect when the target is synced and conflict-free.
   */
  async acceptAndApplySuggestion(
    discussion: DiscussionView,
    versionId: string,
  ): Promise<boolean> {
    const seenVersions = discussion.proposals
      .filter((p) => p.version.id !== versionId)
      .map((p) => p.version.id);
    if (this.busy) return false;
    const flushed = await this.flushDirectEdits();
    if (!flushed || this.view === null) return false;

    this.busy = true;
    this.busyLabel = "Accepting suggestion...";
    try {
      const afterDecide = await this.backend.decide(
        this.view.path,
        this.view.content_token,
        {
          actor: this.effectiveActor,
          discussion_id: discussion.id,
          version_id: versionId,
          decision: "accept",
          seen_versions: seenVersions,
        },
      );
      const updated = afterDecide.discussions.find(
        (d) => d.id === discussion.id,
      );
      const canApply =
        updated !== undefined &&
        updated.synced &&
        updated.health === "clean" &&
        updated.conflict === null &&
        updated.proposals.some((p) => p.verdict === "accepted") &&
        !updated.proposals.some((p) => p.verdict === "opposed");

      if (canApply) {
        try {
          let finalView = await this.backend.applyAccepted(
            afterDecide.path,
            afterDecide.content_token,
            { discussion_id: discussion.id },
          );
          try {
            finalView = await this.backend.resolve(
              finalView.path,
              finalView.content_token,
              {
                actor: this.effectiveActor,
                discussion_id: discussion.id,
              },
            );
          } catch {
            // Keep the applied view even if resolving fails.
          }
          await this.applyLoadedView(finalView, true);
          void this.refreshWorkspace();
          if (this.repoPath.length > 0) {
            void this.refreshGitStatusInternal(this.repoPath);
          }
          this.editor?.focus();
          this.pushToast("success", "Suggestion accepted and applied", 2400);
          return true;
        } catch (applyErr) {
          // Decision succeeded even if apply was refused (e.g. partial overlap).
          await this.applyLoadedView(afterDecide, true);
          this.editor?.focus();
          this.showError(applyErr, "Approved, but could not apply automatically");
          return false;
        }
      }

      await this.applyLoadedView(afterDecide, true);
      this.editor?.focus();
      this.pushToast("info", "Approval recorded (cannot auto-apply yet)", 3200);
      return true;
    } catch (error) {
      this.showError(error);
      return false;
    } finally {
      this.busy = false;
      this.busyLabel = "";
    }
  }

  async decideProposal(
    discussion: DiscussionView,
    versionId: string,
    decision: DecisionChoice,
  ): Promise<boolean> {
    const seenVersions = discussion.proposals
      .filter((p) => p.version.id !== versionId)
      .map((p) => p.version.id);
    const labels: Record<DecisionChoice, string> = {
      accept: "Suggestion approved",
      reject: "Suggestion rejected",
      withdraw: "Suggestion withdrawn",
    };
    const next = await this.runDocumentAction(
      "Recording decision...",
      async (current) => {
        const afterDecide = await this.backend.decide(
          current.path,
          current.content_token,
          {
            actor: this.effectiveActor,
            discussion_id: discussion.id,
            version_id: versionId,
            decision,
            seen_versions: seenVersions,
          },
        );
        if (decision === "reject") {
          try {
            return await this.backend.resolve(
              afterDecide.path,
              afterDecide.content_token,
              {
                actor: this.effectiveActor,
                discussion_id: discussion.id,
              },
            );
          } catch {
            return afterDecide;
          }
        }
        return afterDecide;
      },
      labels[decision],
    );
    if (next !== null) this.editor?.focus();
    return next !== null;
  }

  async applyAccepted(discussionId: string): Promise<boolean> {
    const next = await this.runDocumentAction(
      "Applying suggestion...",
      (current) =>
        this.backend.applyAccepted(current.path, current.content_token, {
          discussion_id: discussionId,
        }),
      "Accepted suggestion applied",
    );
    if (next !== null) this.editor?.focus();
    return next !== null;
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
      "Discussion reattached to new selection",
    );
    if (next !== null) {
      this.reattachingDiscussionId = null;
      return true;
    }
    return false;
  }

  selectDiscussion(discussionId: string | null, scrollEditor = true): void {
    this.selectedDiscussionId = discussionId;
    if (discussionId !== null) {
      this.marginOpen = true;
    }
    if (this.editor !== null && this.view !== null) {
      this.editor.updateDecorations(this.view, discussionId);
      if (scrollEditor && discussionId !== null) {
        const discussion = this.view.discussions.find(
          (d) => d.id === discussionId,
        );
        if (discussion !== undefined) {
          this.editor.selectAnchor(discussion.anchor);
        }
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
    const flushed = await this.flushDirectEdits();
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
    const flushed = await this.flushDirectEdits();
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
    const flushed = await this.flushDirectEdits();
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
    const flushed = await this.flushDirectEdits();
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
    const flushed = await this.flushDirectEdits();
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
