import type {
  AnchorView,
  DiscussionView,
  DocumentView,
  ProposalView,
} from "../src/api/types";

export function anchorAt(end: number, length: number): AnchorView {
  return {
    marker_endpoint: end,
    byte_length: length,
    expected_sha1: "0".repeat(40),
  };
}

export function proposalOf(
  id: string,
  thread: string,
  occurrence: string,
  anchor: AnchorView,
  effect: string,
  overrides: Partial<ProposalView> = {},
): ProposalView {
  return {
    version: {
      id,
      thread,
      revision: 1,
      occurrence,
      anchor,
      effect,
    },
    verdict: "pending",
    superseded: false,
    rejected: false,
    accept_contributors: [],
    ...overrides,
  };
}

export function discussionOf(
  id: string,
  anchor: AnchorView,
  overrides: Partial<DiscussionView> = {},
): DiscussionView {
  return {
    id,
    occurrence: "0190a5e0-0000-7000-8000-0000000000c1",
    summary: "Comment thread",
    anchor,
    actual_sha1: anchor.expected_sha1,
    synced: true,
    health: "clean",
    root: "1".repeat(40),
    computed_root: "1".repeat(40),
    marker_span: null,
    definition_span: null,
    unresolved: true,
    thread_status: "open",
    events: [
      {
        id: "0190a5e0-0000-7000-8000-0000000000e1",
        kind: "comment",
        actor: "alice",
        text: "Hello",
        reason: null,
        version: null,
        decision: null,
        seen_replies: [],
        seen_versions: [],
        attributes: [],
      },
    ],
    proposals: [],
    conflict: null,
    opaque_quarantined: false,
    ...overrides,
  };
}

export function documentOf(
  body: string,
  discussions: DiscussionView[],
  overrides: Partial<DocumentView> = {},
): DocumentView {
  return {
    path: "/tmp/doc.md",
    content_token: "a".repeat(40),
    revision: 1,
    raw_bytes: body.length,
    body,
    public_markdown: body,
    valid: true,
    has_stale: false,
    ambiguous: false,
    structure_ok: true,
    outcome: "clean",
    quarantine: {
      affected_discussions: [],
      commit_blocked: false,
      ordinary_writes_disabled: false,
      preserved_raw_document: false,
      spans: [],
    },
    diagnostics: [],
    discussions,
    conflicts: [],
    ...overrides,
  };
}
