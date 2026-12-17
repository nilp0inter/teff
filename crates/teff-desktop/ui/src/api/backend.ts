// Isolated Tauri IPC adapter. All UI code depends on the TeffBackend
// interface, so command signatures and browser-preview fallbacks stay isolated here.

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";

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
      typeof record["message"] === "string"
        ? record["message"]
        : JSON.stringify(error);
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

export interface TeffBackend {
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
  gitStatus(repoPath: string): Promise<GitStatusView>;
  gitRepoRoot(path: string): Promise<string>;
  gitCommitSigned(
    repoPath: string,
    request: GitCommitRequest,
  ): Promise<GitCommitView>;
  gitFetchMergeMain(
    repoPath: string,
    request: GitFetchMergeRequest,
  ): Promise<GitMergeView>;
  gitPushMain(repoPath: string, request: GitPushRequest): Promise<GitPushView>;
  semanticMerge(
    repoPath: string,
    request: SemanticMergeRequest,
  ): Promise<SemanticMergeView>;
  resolveSemanticConflicts(
    repoPath: string,
    request: ResolveSemanticConflictsRequest,
  ): Promise<SemanticMergeView>;
  defaultWorkspacePath(): Promise<string | null>;
  listWorkspaceFiles(root: string): Promise<WorkspaceListing>;
  createDocument(path: string, initialContent?: string): Promise<DocumentView>;
  createDirectory(path: string): Promise<string>;
  renameDocument(from: string, to: string): Promise<string>;
  gitUserIdentity(path?: string): Promise<GitIdentityView>;
  gitRemotes(repoPath: string): Promise<string[]>;
  gitRecentCommits(
    repoPath: string,
    relativePath?: string,
    limit?: number,
  ): Promise<GitCommitSummary[]>;
  documentFingerprint(path: string): Promise<DocumentFingerprint>;
  watchDocument(path: string | null, knownToken: string | null): Promise<void>;
  onDocumentChanged(
    handler: (payload: DocumentChangedPayload) => void,
  ): Promise<UnlistenFn>;
  pickWorkspaceFolder(defaultPath?: string): Promise<string | null>;
  pickMarkdownFile(defaultPath?: string): Promise<string | null>;
}

export function createTauriBackend(): TeffBackend {
  return {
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
      invoke<GitCommitView>("git_commit_signed", {
        repo_path: repoPath,
        request,
      }),
    gitFetchMergeMain: (repoPath, request) =>
      invoke<GitMergeView>("git_fetch_merge_main", {
        repo_path: repoPath,
        request,
      }),
    gitPushMain: (repoPath, request) =>
      invoke<GitPushView>("git_push_main", { repo_path: repoPath, request }),
    semanticMerge: (repoPath, request) =>
      invoke<SemanticMergeView>("semantic_merge", {
        repo_path: repoPath,
        request,
      }),
    resolveSemanticConflicts: (repoPath, request) =>
      invoke<SemanticMergeView>("resolve_semantic_conflicts", {
        repo_path: repoPath,
        request,
      }),
    defaultWorkspacePath: () => invoke<string | null>("default_workspace_path"),
    listWorkspaceFiles: (root) =>
      invoke<WorkspaceListing>("list_workspace_files", { root }),
    createDocument: (path, initialContent) =>
      invoke<DocumentView>("create_document", {
        path,
        initial_content: initialContent ?? null,
      }),
    createDirectory: (path) => invoke<string>("create_directory", { path }),
    renameDocument: (from, to) =>
      invoke<string>("rename_document", { from, to }),
    gitUserIdentity: (path) =>
      invoke<GitIdentityView>("git_user_identity", { path: path ?? null }),
    gitRemotes: (repoPath) =>
      invoke<string[]>("git_remotes", { repo_path: repoPath }),
    gitRecentCommits: (repoPath, relativePath, limit) =>
      invoke<GitCommitSummary[]>("git_recent_commits", {
        repo_path: repoPath,
        relative_path: relativePath ?? null,
        limit: limit ?? 20,
      }),
    documentFingerprint: (path) =>
      invoke<DocumentFingerprint>("document_fingerprint", { path }),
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
