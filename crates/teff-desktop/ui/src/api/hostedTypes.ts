// Types for the hosted browser mode: stateless OAuth proxy, fixed GitHub
// operations, scoped IndexedDB storage, reconciliation, and publication intent.

import type {
  ContentToken,
  DocumentConflictReportView,
  SemanticConflictPlan,
} from "./types";

export interface HostedBootstrap {
  mode: "hosted";
  instance_id: string;
  version: string;
  github_install_url: string;
  engine_url: string;
  engine_revision: string;
}

export interface HostedUser {
  id: string; // decimal string from GitHub GET /user
  node_id: string; // immutable GitHub GraphQL ID
  login: string;
  actor: string; // "github:<id>"
}

export interface HostedSession {
  user: HostedUser | null;
  csrf_token?: string;
  access_expires_at?: number;
  refresh_expires_at?: number;
  session_expires_at?: number;
  refresh_required?: boolean;
}

export interface WorkspaceScope {
  instance_id: string;
  user_id: string;
  repository_id: string;
  workspace_id: string;
}

export type WorkspaceContext =
  | {
      mode: "desktop";
      root_path: string;
    }
  | {
      mode: "demo";
      root_path: string;
    }
  | {
      mode: "hosted";
      scope: WorkspaceScope;
      repository_full_name: string;
      owner: string;
      name: string;
      ref_id: string;
      ref_name: string;
      base_head_oid: string;
      base_tree_oid: string;
    };

export interface HostedInstallation {
  id: number;
  account: { login: string };
}

export interface HostedRepository {
  repository_id: string;
  owner: string;
  name: string;
  full_name: string;
  default_branch: string | null;
  is_empty: boolean;
  archived: boolean;
  disabled: boolean;
  viewer_permission: string;
  can_push: boolean;
}

export interface HostedBranch {
  ref_id: string;
  name: string;
  head_oid: string;
  tree_oid: string;
}

export interface HostedTreeEntry {
  name: string;
  path: string;
  kind: "file" | "dir" | "symlink" | "submodule";
  mode: string;
  oid: string;
  size: number | null;
}

export interface HostedDocumentResult {
  repository_id: string;
  commit_oid: string;
  path: string;
  mode: string;
  blob_oid: string;
  contents_base64: string;
  size: number;
}

export interface HostedAssetResult {
  repository_id: string;
  commit_oid: string;
  path: string;
  blob_oid: string;
  mime_type: string;
  contents_base64: string;
  size: number;
}

export interface HostedCommitNode {
  oid: string;
  message: string;
  messageHeadline: string;
  messageBody: string;
  committedDate: string;
  parents: { nodes: { oid: string }[] };
  author: {
    name: string;
    user: { id: string; login: string } | null;
  };
}

export interface HostedHistoryResult {
  pageInfo: { hasNextPage: boolean; endCursor: string | null };
  nodes: HostedCommitNode[];
}

export interface HostedRefResult {
  repository_id: string;
  ref_id: string;
  name: string;
  head_oid: string;
  tree_oid: string;
}

export interface HostedRestCommitResult {
  sha: string;
  tree: { sha: string };
  parents: { sha: string }[];
  message: string;
  author?: { name?: string; date?: string };
  tree_entries?: { path: string; mode: string; type: string; sha: string; size?: number }[];
}

export interface HostedPullRequestItem {
  node_id: string;
  number: number;
  html_url: string;
  state: "open" | "closed";
  merged_at: string | null;
  title: string;
  body: string | null;
  base: { ref: string };
  head: { ref: string; sha: string };
  user: { node_id?: string } | null;
}

// ---------- IndexedDB `teff-browser` records ----------

export interface SnapshotRecord {
  id: string; // SHA-256 hex digest of raw bytes
  bytes: Uint8Array;
  byte_length: number;
}

export interface WorkspacePrInfo {
  id: string;
  number: number;
  url: string;
  state: "OPEN" | "CLOSED" | "MERGED";
  base_ref_name: string;
  head_ref_name: string;
}

export interface WorkspaceRecord {
  workspace_id: string;
  instance_id: string;
  user_id: string;
  repository_id: string;
  repository_full_name: string;
  owner: string;
  name: string;
  ref_id: string;
  ref_name: string;
  base_head_oid: string;
  base_tree_oid: string;
  draft_revision: number;
  busy_publication_id: string | null;
  pull_request: WorkspacePrInfo | null;
  imported_from_other_owner: boolean;
  created_at: number;
  updated_at: number;
}

export interface DocumentRecord {
  workspace_id: string;
  path: string;
  base_mode: string | null; // "100644" or null if absent from base
  base_oid: string | null;
  base_snapshot_id: string | null; // null == absent from base
  current_snapshot_id: string | null; // null == deleted / absent in draft
  content_token: ContentToken | null;
  updated_at: number;
}

export interface JournalRecord {
  workspace_id: string;
  writer_id: string;
  path: string;
  acknowledged_snapshot_id: string | null;
  acknowledged_token: ContentToken | null;
  pending_body: string | null;
  composer_text: string | null;
  submitted_operation: unknown | null;
  local_revision: number;
  updated_at: number;
}

export type WholeFileChoice = "ours" | "theirs";

export type ReconciliationEntryKind =
  | "semantic"
  | "create_create"
  | "delete_modify"
  | "modify_delete";

export interface ReconciliationEntry {
  path: string;
  kind: ReconciliationEntryKind;
  base_snapshot_id: string | null;
  ours_snapshot_id: string | null;
  theirs_snapshot_id: string | null;
  theirs_mode: string | null;
  theirs_oid: string | null;
  conflict_report: DocumentConflictReportView | null;
}

export interface ReconciliationRecord {
  workspace_id: string;
  expected_draft_revision: number;
  remote_head_oid: string;
  remote_tree_oid: string;
  clean_snapshot_ids: Record<string, string | null>;
  clean_base_meta: Record<string, { mode: string | null; oid: string | null }>;
  conflicts: ReconciliationEntry[];
  created_at: number;
}

export type PublicationPhase =
  | "prepared"
  | "branch_ready"
  | "commit_pending"
  | "committed"
  | "pr_pending"
  | "complete"
  | "failed"
  | "uncertain";

export interface PublicationChangeRef {
  path: string;
  kind: "addition" | "deletion";
  snapshot_id: string | null;
}

export interface PublicationRecord {
  publication_id: string;
  workspace_id: string;
  scope: WorkspaceScope;
  expected_draft_revision: number;
  parent_head_oid: string;
  target_ref_name: string;
  target_ref_id: string | null;
  strategy: "pr" | "direct";
  base_ref_name: string;
  headline: string;
  body: string;
  pr_title: string;
  pr_body: string;
  changes: PublicationChangeRef[];
  phase: PublicationPhase;
  commit_oid: string | null;
  commit_url: string | null;
  pull_request: WorkspacePrInfo | null;
  error_code: string | null;
  error_message: string | null;
  created_at: number;
  updated_at: number;
}

export interface ReconciliationChoices {
  semantic: Record<string, SemanticConflictPlan>;
  whole_file: Record<string, WholeFileChoice>;
}

export interface WorkspaceExportBundle {
  schema_version: 1;
  exported_at: number;
  workspace: WorkspaceRecord;
  snapshots_base64: Record<string, string>;
  documents: DocumentRecord[];
  journals: JournalRecord[];
  reconciliation: ReconciliationRecord | null;
  publications: PublicationRecord[];
}

export interface PersistenceStatus {
  supported: boolean;
  persisted: boolean | null;
  last_error: string | null;
}

export interface AccountMetadataRecord {
  key: string; // "account:<instance_id>:<user_id>"
  instance_id: string;
  user: HostedUser;
  updated_at: number;
}
