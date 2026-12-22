// Serializable request/response models shared with the Rust Tauri commands.
// Field names match the serde JSON emitted by teff-service (snake_case).

export type ContentToken = string;

export interface SpanView {
  start: number;
  end: number;
}

export interface DiagnosticView {
  kind: string;
  severity: string;
  span: SpanView | null;
  discussion_id: string | null;
  message: string;
}

export interface QuarantineSpanView {
  span: SpanView;
  kind: string;
}

export interface QuarantineView {
  affected_discussions: string[];
  commit_blocked: boolean;
  ordinary_writes_disabled: boolean;
  preserved_raw_document: boolean;
  spans: QuarantineSpanView[];
}

export interface AnchorView {
  marker_endpoint: number;
  byte_length: number;
  expected_sha1: string;
}

export interface ProposalVersionView {
  id: string;
  thread: string;
  revision: number;
  occurrence: string;
  anchor: AnchorView;
  effect: string;
}

export interface AttributeView {
  name: string;
  value: string;
}

export interface EventView {
  id: string;
  kind: string;
  actor: string | null;
  text: string | null;
  reason: string | null;
  version: ProposalVersionView | null;
  decision: string | null;
  seen_replies: string[];
  seen_versions: string[];
  attributes: AttributeView[];
}

export interface ProposalView {
  version: ProposalVersionView;
  verdict: string;
  superseded: boolean;
  rejected: boolean;
  accept_contributors: string[];
}

export interface ConflictEffectView {
  effect: string;
  contributors: string[];
}

export interface ConflictView {
  occurrence: string;
  effects: ConflictEffectView[];
}

export interface DiscussionView {
  id: string;
  occurrence: string;
  summary: string;
  anchor: AnchorView;
  actual_sha1: string | null;
  synced: boolean;
  health: string;
  root: string | null;
  computed_root: string | null;
  marker_span: SpanView | null;
  definition_span: SpanView | null;
  unresolved: boolean;
  thread_status: string;
  events: EventView[];
  proposals: ProposalView[];
  conflict: ConflictView | null;
  opaque_quarantined: boolean;
}

export type RecoveryMode =
  | { mode: "restore_from_commit"; commit: string }
  | { mode: "remove_discussion"; discussion_id: string }
  | { mode: "accept_current_bytes"; discussion_id: string };

export interface RecoveryRequest {
  actor: string;
  reason: string;
  mode: RecoveryMode;
}

export interface RecoveryReceipt {
  mode: RecoveryMode;
  target: string;
  actor: string;
  reason: string;
  remaining_quarantine: QuarantineView;
}

export interface RecoveryView {
  document: DocumentView;
  receipt: RecoveryReceipt;
}

export interface DiscussionSummaryView {
  id: string;
  occurrence: string;
  health: string;
  synced: boolean;
  root_valid: boolean;
  thread_status: string;
  unresolved: boolean;
}

export interface FileCheckView {
  path: string;
  readable: boolean;
  status: string;
  code: number;
  content_token: ContentToken | null;
  valid: boolean;
  has_stale: boolean;
  diagnostics: DiagnosticView[];
  discussions: DiscussionSummaryView[];
}

export interface DocumentView {
  path: string;
  content_token: ContentToken;
  revision: number;
  raw_bytes: number;
  body: string;
  public_markdown: string;
  valid: boolean;
  has_stale: boolean;
  ambiguous: boolean;
  structure_ok: boolean;
  outcome: string;
  quarantine: QuarantineView;
  diagnostics: DiagnosticView[];
  discussions: DiscussionView[];
  conflicts: ConflictView[];
}

export interface DocumentToken {
  path: string;
  content_token: ContentToken;
}

export type MergeBodyChoice = "base" | "ours" | "theirs" | "delete";

export type MergeDiscussionChoice = "base" | "ours" | "theirs" | "delete";

export interface SemanticMergeRequest {
  expected_head: string;
  remote: string;
  documents: DocumentToken[];
}

export interface ResolveSemanticConflictsRequest {
  expected_head: string;
  expected_theirs: string;
  remote: string;
  documents: DocumentToken[];
  plans: Record<string, SemanticConflictPlan>;
}

export interface BodyConflictResolution {
  index: number;
  choice: MergeBodyChoice;
}

export interface DiscussionConflictResolution {
  discussion_id: string;
  choice: MergeDiscussionChoice;
}

export interface SemanticConflictPlan {
  body: BodyConflictResolution[];
  discussions: DiscussionConflictResolution[];
}

export interface SemanticAnchorIdentityView {
  occurrence: string;
  byte_length: number;
  expected_sha1: string;
}

export type DiscussionConflictKindView =
  | {
      kind: "anchor_occurrence";
      base: SemanticAnchorIdentityView | null;
      ours: SemanticAnchorIdentityView;
      theirs: SemanticAnchorIdentityView;
    }
  | {
      kind: "summary";
      base: string | null;
      ours: string;
      theirs: string;
    }
  | {
      kind: "event_id_collision";
      event_id: string;
      ours: AttributeView[];
      theirs: AttributeView[];
    }
  | {
      kind: "event_id_across_discussions";
      event_id: string;
      first_discussion: string;
      second_discussion: string;
    }
  | { kind: "delete_vs_modify" }
  | { kind: "cleanup_vs_reply" }
  | { kind: "marker_association"; message: string };

export interface DiscussionConflictView {
  discussion_id: string;
  kind: DiscussionConflictKindView;
}

export interface BodyConflictView {
  base: string;
  ours: string;
  theirs: string;
}

export interface DocumentConflictReportView {
  path: string;
  body: BodyConflictView[];
  definitions: DiscussionConflictView[];
}

export interface SemanticConflictReportView {
  documents: DocumentConflictReportView[];
}

export interface SemanticDocumentMergeView {
  path: string;
  status: string;
  merged: number[] | null;
  conflict_report: DocumentConflictReportView | null;
}

export interface SemanticMergeView {
  status: string;
  ours: string;
  base: string;
  theirs: string;
  merge_commit: string | null;
  parents: string[];
  documents: SemanticDocumentMergeView[];
  conflict_report: SemanticConflictReportView | null;
}

export interface GitCommitRequest {
  expected_head: string | null;
  message: string;
  documents: DocumentToken[];
}

export interface GitPushRequest {
  expected_head: string;
  remote: string;
}

export interface GitFetchMergeRequest {
  expected_head: string;
  remote: string;
}

export interface GitStatusEntryView {
  path: string;
  original_path: string | null;
  kind: string;
  index_status: string | null;
  worktree_status: string | null;
}

export interface GitStatusView {
  on_main: boolean;
  branch: string | null;
  commit: string | null;
  detached: boolean;
  clean: boolean;
  upstream: string | null;
  ahead: number | null;
  behind: number | null;
  entries: GitStatusEntryView[];
}

export interface GitCommitView {
  commit: string;
  branch: string;
  staged_paths: string[];
  message: string;
}

export interface GitPushView {
  remote: string;
  refspec: string;
  status: string;
  summary: string;
}

export interface GitConflictView {
  path: string;
  stages: string[];
}

export interface GitMergeView {
  outcome: string;
  commit: string | null;
  previous: string | null;
  target: string | null;
  conflicts: GitConflictView[];
}

export type DecisionChoice = "accept" | "reject" | "withdraw";

export interface AddCommentRequest {
  actor: string;
  start: number;
  end: number;
  text: string;
}

export interface ReplyRequest {
  actor: string;
  discussion_id: string;
  body: string;
}

export interface ReopenRequest {
  actor: string;
  discussion_id: string;
  body: string;
}

export interface ResolveRequest {
  actor: string;
  discussion_id: string;
}

export interface SuggestRequest {
  actor: string;
  discussion_id: string;
  replacement: string;
  reason: string;
}

export interface AddSuggestionRequest {
  actor: string;
  start: number;
  end: number;
  replacement: string;
  reason: string;
  comment: string | null;
}

export interface ReattachRequest {
  actor: string;
  discussion_id: string;
  start: number;
  end: number;
  reason: string;
}

export interface DecideRequest {
  actor: string;
  discussion_id: string;
  version_id: string;
  decision: DecisionChoice;
  seen_versions: string[];
}

export interface ApplyAcceptedRequest {
  discussion_id: string;
}

export type ReviewStep =
  | {
      kind: "accept" | "reject" | "apply" | "withdraw";
      discussion_id: string;
      version_id: string;
    }
  | {
      kind: "revise";
      discussion_id: string;
      version_id: string;
      replacement: string;
    }
  | {
      kind: "edit" | "delete" | "react" | "assign";
      discussion_id: string;
      event_id: string;
      value: string;
    };

export interface ReviewRequest {
  actor: string;
  steps: ReviewStep[];
  preview: boolean;
}

export interface BodyEdit {
  start: number;
  end: number;
  replacement: number[];
}

export interface DirectEditRequest {
  edits: BodyEdit[];
}

export interface WorkspaceFileEntry {
  path: string;
  relative_path: string;
  name: string;
  is_dir: boolean;
  open_discussions: number;
  pending_suggestions: number;
  has_desync: boolean;
  valid: boolean;
  ambiguous: boolean;
  inspected: boolean;
  modified_ms: number | null;
}

export interface WorkspaceListing {
  root: string;
  name: string;
  repo_root: string | null;
  entries: WorkspaceFileEntry[];
}

export interface GitIdentityView {
  name: string | null;
  email: string | null;
}

export interface GitCommitSummary {
  sha: string;
  short_sha: string;
  author: string;
  relative_date: string;
  subject: string;
}

export interface DocumentFingerprint {
  path: string;
  content_token: string;
  modified_ms: number | null;
  size: number;
}

export interface DocumentChangedPayload {
  path: string;
  content_token: string;
}
