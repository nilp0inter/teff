// Isolated backend adapter layer.
// Exposes a discriminated union `TeffBackend = DesktopBackend | DemoBackend | HostedBackend`
// and a shared `DocumentBackend` capability interface for editor operations.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";

import type {
  AccountMetadataRecord,
  HostedBootstrap,
  HostedBranch,
  HostedCommitNode,
  HostedHistoryResult,
  HostedInstallation,
  HostedRepository,
  HostedSession,
  HostedTreeEntry,
  PersistenceStatus,
  PublicationRecord,
  ReconciliationChoices,
  ReconciliationRecord,
  WorkspaceExportBundle,
  WorkspaceRecord,
} from "./hostedTypes";
import type {
  AddCommentRequest,
  AddSuggestionRequest,
  ApplyAcceptedRequest,
  DecideRequest,
  DirectEditRequest,
  DocumentChangedPayload,
  DocumentFingerprint,
  DocumentView,
  GitCommitRequest,
  GitCommitSummary,
  GitCommitView,
  GitFetchMergeRequest,
  GitIdentityView,
  GitMergeView,
  GitPushRequest,
  GitPushView,
  GitStatusView,
  ReattachRequest,
  RecoveryRequest,
  RecoveryView,
  ReopenRequest,
  ReplyRequest,
  ResolveRequest,
  ResolveSemanticConflictsRequest,
  ReviewRequest,
  SemanticMergeRequest,
  SemanticMergeView,
  SuggestRequest,
  WorkspaceListing,
} from "./types";

export type Unsubscribe = () => void;

export interface BackendErrorShape {
  code: string;
  message: string;
}

export class BackendError extends Error {
  readonly code: string;

  constructor(code: string, message: string) {
    super(message);
    this.name = "BackendError";
    this.code = code;
  }
}

export function toBackendError(error: unknown): BackendError {
  if (error instanceof BackendError) {
    return error;
  }
  if (typeof error === "object" && error !== null) {
    const record = error as Record<string, unknown>;
    const code = typeof record["code"] === "string" ? record["code"] : "backend_error";
    const message =
      typeof record["message"] === "string" ? record["message"] : JSON.stringify(error);
    return new BackendError(code, message);
  }
  if (typeof error === "string") {
    return new BackendError("backend_error", error);
  }
  return new BackendError("backend_error", String(error));
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** Shared document/review/recovery operations supported across desktop, demo, and hosted workspaces. */
export interface DocumentBackend {
  openDocument(path: string): Promise<DocumentView>;
  reloadDocument(path: string): Promise<DocumentView>;
  addComment(
    path: string,
    expected: string,
    request: AddCommentRequest,
  ): Promise<DocumentView>;
  reply(path: string, expected: string, request: ReplyRequest): Promise<DocumentView>;
  reopen(path: string, expected: string, request: ReopenRequest): Promise<DocumentView>;
  resolve(path: string, expected: string, request: ResolveRequest): Promise<DocumentView>;
  suggest(path: string, expected: string, request: SuggestRequest): Promise<DocumentView>;
  addSuggestion(
    path: string,
    expected: string,
    request: AddSuggestionRequest,
  ): Promise<DocumentView>;
  reattach(
    path: string,
    expected: string,
    request: ReattachRequest,
  ): Promise<DocumentView>;
  decide(path: string, expected: string, request: DecideRequest): Promise<DocumentView>;
  applyAccepted(
    path: string,
    expected: string,
    request: ApplyAcceptedRequest,
  ): Promise<DocumentView>;
  review(
    path: string,
    expected: string,
    request: ReviewRequest,
  ): Promise<DocumentView>;
  directEdit(
    path: string,
    expected: string,
    request: DirectEditRequest,
  ): Promise<DocumentView>;
  recoverDocument(
    path: string,
    expected: string,
    request: RecoveryRequest,
  ): Promise<RecoveryView>;
  createDocument(path: string, initialContent?: string): Promise<DocumentView>;
  renameDocument(from: string, to: string): Promise<string>;
}

/** Capabilities specific to local filesystem + local Git backends (desktop and demo). */
export interface LocalWorkspaceCapabilities {
  gitStatus(repoPath: string): Promise<GitStatusView>;
  gitRepoRoot(path: string): Promise<string>;
  gitCommitSigned(repoPath: string, request: GitCommitRequest): Promise<GitCommitView>;
  gitFetchMergeMain(repoPath: string, request: GitFetchMergeRequest): Promise<GitMergeView>;
  gitPushMain(repoPath: string, request: GitPushRequest): Promise<GitPushView>;
  semanticMerge(repoPath: string, request: SemanticMergeRequest): Promise<SemanticMergeView>;
  resolveSemanticConflicts(
    repoPath: string,
    request: ResolveSemanticConflictsRequest,
  ): Promise<SemanticMergeView>;
  defaultWorkspacePath(): Promise<string | null>;
  listWorkspaceFiles(root: string): Promise<WorkspaceListing>;
  createDirectory(path: string): Promise<string>;
  gitUserIdentity(path?: string): Promise<GitIdentityView>;
  gitRemotes(repoPath: string): Promise<string[]>;
  gitRecentCommits(
    repoPath: string,
    relativePath?: string,
    limit?: number,
  ): Promise<GitCommitSummary[]>;
  documentFingerprint(path: string): Promise<DocumentFingerprint>;
  watchDocument(path: string | null, knownToken: string | null): Promise<void>;
  onDocumentChanged(handler: (payload: DocumentChangedPayload) => void): Promise<Unsubscribe>;
  pickWorkspaceFolder(defaultPath?: string): Promise<string | null>;
  pickMarkdownFile(defaultPath?: string): Promise<string | null>;
}

export interface DesktopBackend extends DocumentBackend, LocalWorkspaceCapabilities {
  readonly mode: "desktop";
}

export interface DemoBackend extends DocumentBackend, LocalWorkspaceCapabilities {
  readonly mode: "demo";
}

/** Bound adapter for one hosted browser workspace (IndexedDB + WASM, no fake filesystem/Git). */
export interface HostedWorkspaceBackend extends DocumentBackend {
  readonly workspace: WorkspaceRecord;
  readonly writerId: string;
  listTree(dirPath?: string): Promise<HostedTreeEntry[]>;
  history(path?: string, limit?: number): Promise<HostedHistoryResult>;
  fetchAssetBlob(repoPath: string): Promise<Blob | null>;
  reconcile(): Promise<
    | { status: "clean"; workspace: WorkspaceRecord }
    | { status: "conflicts"; reconciliation: ReconciliationRecord }
  >;
  applyReconciliation(
    reconciliation: ReconciliationRecord,
    choices: ReconciliationChoices,
  ): Promise<WorkspaceRecord>;
  getReconciliation(): Promise<ReconciliationRecord | null>;
  listPublications(): Promise<PublicationRecord[]>;
  publish(options: {
    strategy: "pr" | "direct";
    headline: string;
    body: string;
    pr_title?: string;
    pr_body?: string;
  }): Promise<{ publication: PublicationRecord; workspace: WorkspaceRecord }>;
  recoverPublication(
    publication: PublicationRecord,
    authorNodeId: string,
  ): Promise<{ status: "complete" | "uncertain" | "failed"; publication: PublicationRecord; workspace?: WorkspaceRecord }>;
  exportBundle(): Promise<WorkspaceExportBundle>;
  downloadRawMarkdown(path: string): Promise<void>;
  checkRemoteHead(): Promise<{ head_oid: string; changed: boolean }>;
  saveJournalDraft(path: string, pendingBody: string | null, composerText: string | null, localRevision: number): Promise<void>;
  listLocalDocs(): Promise<string[]>;
  listChangedPaths(): Promise<string[]>;
  getPersistenceStatus(): Promise<PersistenceStatus>;
  getRawDocumentBytes(path: string): Promise<Uint8Array | null>;
  commitRecoveryBody(path: string, body: string): Promise<DocumentView>;
  refreshWorkspaceRecord(): Promise<WorkspaceRecord>;
}

export interface HostedBackend {
  readonly mode: "hosted";
  readonly bootstrap: HostedBootstrap;
  readonly offline: boolean;
  readonly persistence: PersistenceStatus;
  getSession(): HostedSession;
  loadSession(): Promise<HostedSession>;
  onSessionChanged(handler: (session: HostedSession) => void): Unsubscribe;
  startLogin(): Promise<void>;
  logout(): Promise<{ signed_out: boolean; github_revoked: false }>;
  disconnect(confirmAllDevices: boolean): Promise<{ disconnected: boolean; github_revoked: true }>;
  listKnownAccounts(): Promise<AccountMetadataRecord[]>;
  listInstallations(): Promise<HostedInstallation[]>;
  listInstallationRepos(installationId: number): Promise<{
    node_id: string;
    name: string;
    full_name: string;
    owner: { login: string };
    default_branch: string;
    archived: boolean;
    disabled: boolean;
  }[]>;
  getRepository(target: { repository_id: string } | { owner: string; name: string }): Promise<HostedRepository>;
  listBranches(repositoryId: string): Promise<{ repository: HostedRepository; branches: HostedBranch[] }>;
  listWorkspaces(userId: string, repositoryId?: string): Promise<WorkspaceRecord[]>;
  createWorkspace(input: {
    userId: string;
    repository: HostedRepository;
    branch: HostedBranch;
  }): Promise<WorkspaceRecord>;
  bindWorkspace(workspace: WorkspaceRecord): HostedWorkspaceBackend;
  importWorkspaceBundle(bundle: WorkspaceExportBundle, userId: string): Promise<WorkspaceRecord>;
  forgetLocalData(userId: string): Promise<number>;
  getLatestCommits(repo: WorkspaceRecord, path?: string): Promise<HostedCommitNode[]>;
  onStorageEvent(handler: (event: { kind: string; workspace_id?: string; user_id?: string }) => void): Unsubscribe;
  dispose(): void;
}

export type TeffBackend = DesktopBackend | DemoBackend | HostedBackend;

export function createTauriBackend(): DesktopBackend {
  return {
    mode: "desktop",
    openDocument: (path) => invoke<DocumentView>("open_document", { path }),
    reloadDocument: (path) => invoke<DocumentView>("reload_document", { path }),
    addComment: (path, expected, request) =>
      invoke<DocumentView>("add_comment", { path, expected, request }),
    reply: (path, expected, request) =>
      invoke<DocumentView>("reply", { path, expected, request }),
    reopen: (path, expected, request) =>
      invoke<DocumentView>("reopen", { path, expected, request }),
    resolve: (path, expected, request) =>
      invoke<DocumentView>("resolve", { path, expected, request }),
    suggest: (path, expected, request) =>
      invoke<DocumentView>("suggest", { path, expected, request }),
    addSuggestion: (path, expected, request) =>
      invoke<DocumentView>("add_suggestion", { path, expected, request }),
    reattach: (path, expected, request) =>
      invoke<DocumentView>("reattach", { path, expected, request }),
    decide: (path, expected, request) =>
      invoke<DocumentView>("decide", { path, expected, request }),
    applyAccepted: (path, expected, request) =>
      invoke<DocumentView>("apply_accepted", { path, expected, request }),
    review: (path, expected, request) =>
      invoke<DocumentView>("review", { path, expected, request }),
    directEdit: (path, expected, request) =>
      invoke<DocumentView>("direct_edit", { path, expected, request }),
    recoverDocument: (path, expected, request) =>
      invoke<RecoveryView>("recover_document", { path, expected, request }),
    gitStatus: (repoPath) => invoke<GitStatusView>("git_status", { path: repoPath }),
    gitRepoRoot: (path) => invoke<string>("git_repo_root", { path }),
    gitCommitSigned: (repoPath, request) =>
      invoke<GitCommitView>("git_commit_signed", { repo_path: repoPath, request }),
    gitFetchMergeMain: (repoPath, request) =>
      invoke<GitMergeView>("git_fetch_merge_main", { repo_path: repoPath, request }),
    gitPushMain: (repoPath, request) =>
      invoke<GitPushView>("git_push_main", { repo_path: repoPath, request }),
    semanticMerge: (repoPath, request) =>
      invoke<SemanticMergeView>("semantic_merge", { repo_path: repoPath, request }),
    resolveSemanticConflicts: (repoPath, request) =>
      invoke<SemanticMergeView>("resolve_semantic_conflicts", { repo_path: repoPath, request }),
    defaultWorkspacePath: () => invoke<string | null>("default_workspace_path"),
    listWorkspaceFiles: (root) => invoke<WorkspaceListing>("list_workspace_files", { root }),
    createDocument: (path, initialContent) =>
      invoke<DocumentView>("create_document", { path, initial_content: initialContent ?? null }),
    createDirectory: (path) => invoke<string>("create_directory", { path }),
    renameDocument: (from, to) => invoke<string>("rename_document", { from, to }),
    gitUserIdentity: (path) =>
      invoke<GitIdentityView>("git_user_identity", { path: path ?? null }),
    gitRemotes: (repoPath) => invoke<string[]>("git_remotes", { repo_path: repoPath }),
    gitRecentCommits: (repoPath, relativePath, limit) =>
      invoke<GitCommitSummary[]>("git_recent_commits", {
        repo_path: repoPath,
        relative_path: relativePath ?? null,
        limit: limit ?? 20,
      }),
    documentFingerprint: (path) => invoke<DocumentFingerprint>("document_fingerprint", { path }),
    watchDocument: (path, knownToken) =>
      invoke<void>("watch_document", { path, known_token: knownToken }),
    onDocumentChanged: async (handler) => {
      if (!isTauriRuntime()) {
        return () => {};
      }
      return listen<DocumentChangedPayload>("teff://document-changed", (event) => {
        handler(event.payload);
      });
    },
    pickWorkspaceFolder: async (defaultPath) => {
      if (!isTauriRuntime()) return null;
      const result = await openDialog({
        directory: true,
        multiple: false,
        title: "Open Project Workspace",
        ...(defaultPath ? { defaultPath } : {}),
      });
      return typeof result === "string" ? result : null;
    },
    pickMarkdownFile: async (defaultPath) => {
      if (!isTauriRuntime()) return null;
      const result = await openDialog({
        directory: false,
        multiple: false,
        title: "Open Markdown Document",
        filters: [{ name: "Markdown", extensions: ["md", "markdown"] }],
        ...(defaultPath ? { defaultPath } : {}),
      });
      return typeof result === "string" ? result : null;
    },
  };
}
