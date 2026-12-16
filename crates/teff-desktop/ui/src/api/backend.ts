// Isolated Tauri IPC adapter. All UI code depends on the TeffBackend
// interface, so final command signatures only need wiring here.

import { invoke } from "@tauri-apps/api/core";

import type {
  AddCommentRequest,
  AddSuggestionRequest,
  ApplyAcceptedRequest,
  DecideRequest,
  DirectEditRequest,
  DocumentView,
  GitCommitRequest,
  GitCommitView,
  GitFetchMergeRequest,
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
  SemanticMergeRequest,
  SemanticMergeView,
  SuggestRequest,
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
  };
}
