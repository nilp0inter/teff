// In-memory browser-preview backend used only when running outside Tauri
// (e.g. `pnpm dev` in a standalone browser). Real desktop execution always
// uses `createTauriBackend()`.

import type { DemoBackend } from "./backend";
import type {
  DiscussionView,
  DocumentView,
  EventView,
  GitCommitSummary,
  GitStatusView,
  ProposalView,
  ReviewRequest,
  WorkspaceListing,
} from "./types";
import { decodeUtf8, encodeUtf8 } from "../editor/offsets";

function fakeHash(text: string): string {
  let h1 = 0xdeadbeef;
  let h2 = 0x41c6ce57;
  for (let i = 0; i < text.length; i += 1) {
    const ch = text.charCodeAt(i);
    h1 = Math.imul(h1 ^ ch, 2654435761);
    h2 = Math.imul(h2 ^ ch, 1597334677);
  }
  const hex =
    ((h1 >>> 0).toString(16).padStart(8, "0") +
      (h2 >>> 0).toString(16).padStart(8, "0"))
      .repeat(3)
      .slice(0, 40);
  return hex;
}

function createUuidv7Generator(): () => string {
  let lastMillis = 0;
  let sequence = 0;
  const randomHex = (length: number): string => {
    let out = "";
    for (let i = 0; i < length; i += 1) {
      out += Math.floor(Math.random() * 16).toString(16);
    }
    return out;
  };
  return () => {
    let millis = Date.now();
    if (millis < lastMillis) {
      millis = lastMillis;
    }
    if (millis === lastMillis) {
      sequence += 1;
      if (sequence > 0xfff) {
        lastMillis += 1;
        sequence = 0;
      }
      millis = lastMillis;
    } else {
      lastMillis = millis;
      sequence = 0;
    }
    const timestamp = Math.max(0, millis)
      .toString(16)
      .padStart(12, "0")
      .slice(-12);
    const randA = sequence.toString(16).padStart(3, "0");
    const variant = "89ab"[Math.floor(Math.random() * 4)] ?? "8";
    return `${timestamp.slice(0, 8)}-${timestamp.slice(8, 12)}-7${randA}-${variant}${randomHex(3)}-${randomHex(12)}`;
  };
}

function findByteAnchor(body: string, needle: string): { end: number; len: number } {
  const idx = body.indexOf(needle);
  if (idx < 0) return { end: 0, len: 0 };
  const startBytes = encodeUtf8(body.slice(0, idx)).length;
  const lenBytes = encodeUtf8(needle).length;
  return { end: startBytes + lenBytes, len: lenBytes };
}

function concatBytes(chunks: Uint8Array[]): Uint8Array {
  let length = 0;
  for (const chunk of chunks) length += chunk.length;
  const output = new Uint8Array(length);
  let offset = 0;
  for (const chunk of chunks) {
    output.set(chunk, offset);
    offset += chunk.length;
  }
  return output;
}

interface DemoRawLayout {
  rawLength: number;
  publicMarkdown: string;
  markerSpans: Map<string, { start: number; end: number }>;
  definitionSpans: Map<string, { start: number; end: number }>;
}

function buildDemoRawLayout(
  body: string,
  discussions: DiscussionView[],
): DemoRawLayout {
  const bodyBytes = encodeUtf8(body);
  const orderedMarkers = discussions
    .map((discussion, index) => ({
      discussion,
      offset: Math.max(
        0,
        Math.min(bodyBytes.length, discussion.anchor.marker_endpoint),
      ),
      index,
    }))
    .sort((left, right) => left.offset - right.offset || left.index - right.index);
  const markerSpans = new Map<string, { start: number; end: number }>();
  const chunks: Uint8Array[] = [];
  let bodyCursor = 0;
  let rawLength = 0;
  for (const item of orderedMarkers) {
    const segment = bodyBytes.slice(bodyCursor, item.offset);
    chunks.push(segment);
    rawLength += segment.length;
    bodyCursor = item.offset;
    const tokenBytes = encodeUtf8(`[^teff-${item.discussion.id}]`);
    markerSpans.set(item.discussion.id, {
      start: rawLength,
      end: rawLength + tokenBytes.length,
    });
    chunks.push(tokenBytes);
    rawLength += tokenBytes.length;
  }
  const tail = bodyBytes.slice(bodyCursor);
  chunks.push(tail);
  rawLength += tail.length;
  const markerizedBody = decodeUtf8(concatBytes(chunks));

  let footer = "";
  if (discussions.length > 0) {
    footer += markerizedBody.endsWith("\n") ? "\n" : "\n\n";
  }
  let absoluteRawLength = rawLength + encodeUtf8(footer).length;
  const definitionSpans = new Map<string, { start: number; end: number }>();
  discussions.forEach((discussion, index) => {
    const block =
      `[^teff-${discussion.id}]: ${discussion.summary}\n\n` +
      "    <details>\n" +
      "    <summary>Teff metadata</summary>\n" +
      `    <teff-review version="1" root="${discussion.root ?? fakeHash(discussion.id)}">` +
      `<teff-anchor occurrence="${discussion.occurrence}" bytes="${discussion.anchor.byte_length}" sha1="${discussion.anchor.expected_sha1}"></teff-anchor>` +
      "</teff-review>\n" +
      "    </details>\n";
    const blockBytes = encodeUtf8(block);
    definitionSpans.set(discussion.id, {
      start: absoluteRawLength,
      end: absoluteRawLength + blockBytes.length,
    });
    absoluteRawLength += blockBytes.length;
    footer += block;
    if (index < discussions.length - 1) {
      footer += "\n";
      absoluteRawLength += 1;
    }
  });

  const summaryFooter =
    discussions.length > 0
      ? `${markerizedBody}${markerizedBody.endsWith("\n") ? "\n" : "\n\n"}` +
        discussions
          .map(
            (discussion) =>
              `[^teff-${discussion.id}]: ${discussion.summary}`,
          )
          .join("\n") +
        "\n"
      : markerizedBody;
  return {
    rawLength: absoluteRawLength,
    publicMarkdown: summaryFooter,
    markerSpans,
    definitionSpans,
  };
}

function refreshDiscussionSync(doc: DocumentView): void {
  const bytes = encodeUtf8(doc.body);
  for (const discussion of doc.discussions) {
    const end = Math.max(
      0,
      Math.min(bytes.length, discussion.anchor.marker_endpoint),
    );
    const start = Math.max(0, end - discussion.anchor.byte_length);
    const actual =
      discussion.anchor.byte_length <= discussion.anchor.marker_endpoint &&
      discussion.anchor.marker_endpoint <= bytes.length
        ? fakeHash(decodeUtf8(bytes.slice(start, end)))
        : null;
    discussion.actual_sha1 = actual;
    discussion.synced = actual === discussion.anchor.expected_sha1;
    if (discussion.synced) {
      if (discussion.health !== "bad") discussion.health = "clean";
    } else if (discussion.health !== "bad") {
      discussion.health = "desync";
    }
  }
}

function eventAttribute(event: EventView, name: string): string | null {
  const attribute = event.attributes.find((item) => item.name === name);
  return attribute ? attribute.value : null;
}

function isMessageActionEvent(event: EventView): boolean {
  return eventAttribute(event, "action") !== null;
}

function isBaseMessageEvent(event: EventView): boolean {
  return (
    (event.kind === "comment" || event.kind === "reply") &&
    !isMessageActionEvent(event) &&
    event.text !== null
  );
}

interface ProjectedMessage {
  text: string;
  deleted: boolean;
}

function projectMessageState(
  events: EventView[],
): Map<string, ProjectedMessage> {
  const projected = new Map<string, ProjectedMessage>();
  for (const event of events) {
    if (isMessageActionEvent(event)) {
      const action = eventAttribute(event, "action");
      const target = eventAttribute(event, "message_id");
      const value = eventAttribute(event, "value") ?? "";
      if (target === null) continue;
      const state = projected.get(target);
      if (state === undefined) continue;
      if (action === "edit" && !state.deleted) {
        state.text = value;
      } else if (action === "delete") {
        state.deleted = true;
      }
      continue;
    }
    if (isBaseMessageEvent(event)) {
      projected.set(event.id, { text: event.text ?? "", deleted: false });
    }
  }
  return projected;
}

function sanitizeSummary(text: string): string {
  const cleaned = text
    .replace(/[\u0000-\u001f\u007f\s]+/g, " ")
    .trim()
    .replace(/:$/, "")
    .trim();
  if (cleaned.length === 0) return "Discussion";
  const characters = Array.from(cleaned);
  if (characters.length <= 100) return cleaned;
  return `${characters.slice(0, 100).join("")}...`;
}

function summarizeEvent(event: EventView): string {
  const actor = event.actor ?? "unknown";
  if (event.kind === "comment" || event.kind === "reply") {
    const label = event.kind === "reply" ? "Reply" : "Comment";
    return sanitizeSummary(`${label} by ${actor}: ${event.text ?? ""}`);
  }
  if (event.kind === "propose") {
    const reason = event.reason?.trim() ?? "";
    const fallback = event.version?.effect ?? "";
    return sanitizeSummary(
      `Suggestion by ${actor}: ${
        reason.length > 0
          ? reason
          : fallback.length > 0
            ? fallback
            : "(delete)"
      }`,
    );
  }
  if (event.kind === "decide" || event.kind === "decision") {
    const word =
      event.decision === "accept"
        ? "Accepted"
        : event.decision === "reject"
          ? "Rejected"
          : event.decision === "withdraw"
            ? "Withdrawn"
            : event.decision ?? "Decided";
    return sanitizeSummary(`${word} by ${actor}`);
  }
  if (event.kind === "resolve") return sanitizeSummary(`Resolved by ${actor}`);
  if (event.kind === "reattach") {
    return sanitizeSummary(`Reattached by ${actor}: ${event.reason ?? ""}`);
  }
  if (event.kind === "recover") {
    return sanitizeSummary(`Recovered by ${actor}: ${event.reason ?? ""}`);
  }
  return sanitizeSummary(`${event.kind} by ${actor}`);
}

function renderDiscussionSummary(discussion: DiscussionView): string {
  const projected = projectMessageState(discussion.events);
  let summary: string | null = null;
  for (const event of discussion.events) {
    if (isMessageActionEvent(event)) continue;
    if (event.kind === "comment" || event.kind === "reply") {
      const state = projected.get(event.id);
      if (state?.deleted) continue;
      const actor = event.actor ?? "unknown";
      const body = state ? state.text : event.text ?? "";
      const label = event.kind === "reply" ? "Reply" : "Comment";
      summary = sanitizeSummary(`${label} by ${actor}: ${body}`);
      continue;
    }
    summary = summarizeEvent(event);
  }
  if (summary !== null) return summary;
  const actions = discussion.events.filter(isMessageActionEvent);
  const lastDelete = [...actions]
    .reverse()
    .find((event) => eventAttribute(event, "action") === "delete");
  if (lastDelete !== undefined) {
    const actor = lastDelete.actor ?? "unknown";
    const targetId = eventAttribute(lastDelete, "message_id");
    const target = targetId
      ? discussion.events.find(
          (event) =>
            event.id === targetId &&
            (event.kind === "comment" || event.kind === "reply"),
        )
      : undefined;
    const label = target?.kind === "reply" ? "Reply" : "Comment";
    return sanitizeSummary(`${label} deleted by ${actor}`);
  }
  const lastAction = actions.at(-1);
  if (lastAction !== undefined) {
    const actor = lastAction.actor ?? "unknown";
    const name = eventAttribute(lastAction, "action") ?? "action";
    return sanitizeSummary(`${name} by ${actor}`);
  }
  return "Discussion";
}

function bytesEqual(left: Uint8Array, right: Uint8Array): boolean {
  if (left.length !== right.length) return false;
  for (let i = 0; i < left.length; i += 1) {
    if (left[i] !== right[i]) return false;
  }
  return true;
}

function proposalIsApplied(
  doc: DocumentView,
  discussion: DiscussionView,
  proposal: ProposalView,
): boolean {
  if (
    proposal.verdict !== "accepted" ||
    proposal.version.occurrence !== discussion.occurrence ||
    !discussion.synced
  ) {
    return false;
  }
  const bytes = encodeUtf8(doc.body);
  const effect = encodeUtf8(proposal.version.effect);
  if (discussion.anchor.byte_length !== effect.length) return false;
  const end = discussion.anchor.marker_endpoint;
  const start = end - discussion.anchor.byte_length;
  if (start < 0 || end > bytes.length || start > end) return false;
  return bytesEqual(bytes.slice(start, end), effect);
}

function isOrdinaryCommentAnchor(
  discussion: DiscussionView,
): boolean {
  if (
    !discussion.synced ||
    discussion.health !== "clean" ||
    discussion.opaque_quarantined
  ) {
    return false;
  }
  return !discussion.proposals.some(
    (proposal) =>
      proposal.verdict === "pending" ||
      proposal.verdict === "opposed" ||
      proposal.verdict === "accepted",
  );
}

interface FollowEdit {
  start: number;
  end: number;
  replacement: number[];
}

function followCommentAnchorRange(
  start: number,
  end: number,
  edits: FollowEdit[],
): { start: number; end: number } {
  const mapBoundary = (position: number, isEnd: boolean): number => {
    let deltaBefore = 0;
    for (const edit of edits) {
      const delta = edit.replacement.length - (edit.end - edit.start);
      if (edit.start === edit.end && edit.start === position) {
        if (isEnd) break;
        deltaBefore += delta;
      } else if (edit.end <= position) {
        deltaBefore += delta;
        if (edit.end === position) break;
      } else if (edit.start < position) {
        return Math.max(
          0,
          isEnd
            ? edit.start + deltaBefore + edit.replacement.length
            : edit.start + deltaBefore,
        );
      } else {
        break;
      }
    }
    return Math.max(0, position + deltaBefore);
  };
  return {
    start: mapBoundary(start, false),
    end: mapBoundary(end, true),
  };
}

function mapSelectionEnd(original: number, edits: FollowEdit[]): number {
  let deltaBefore = 0;
  for (const edit of edits) {
    const delta = edit.replacement.length - (edit.end - edit.start);
    if (edit.end <= original) {
      if (edit.start === edit.end && edit.start === original) break;
      deltaBefore += delta;
      if (edit.end === original) break;
    } else if (edit.start < original) {
      return Math.max(
        0,
        edit.start + deltaBefore + edit.replacement.length,
      );
    } else {
      break;
    }
  }
  return Math.max(0, original + deltaBefore);
}

function mapPointRight(original: number, edits: FollowEdit[]): number {
  let deltaBefore = 0;
  for (const edit of edits) {
    const delta = edit.replacement.length - (edit.end - edit.start);
    if (edit.end <= original) {
      deltaBefore += delta;
    } else if (edit.start < original) {
      return Math.max(
        0,
        edit.start + deltaBefore + edit.replacement.length,
      );
    } else {
      break;
    }
  }
  return Math.max(0, original + deltaBefore);
}

export function createDemoBackend(): DemoBackend {
  const nextId = createUuidv7Generator();

  const root = "/workspace/acme-docs";

  const designBody = [
    "# Q4 Platform Architecture",
    "",
    "This document defines the offline-first collaboration pipeline for our engineering specifications and design reviews.",
    "",
    "## Core Goals",
    "",
    "* [x] Store review metadata inside standard Markdown footnotes",
    "* [x] Keep Git commit signatures as the single trust root",
    "* [ ] Replace external web docs for daily engineering collaboration",
    "",
    "## Sync Protocol",
    "",
    "Clients synchronize over the primary branch using semantic three-way merging. Incompatible suggestions are never resolved silently; both proposals stay visible until a reviewer decides.",
    "",
    "| Component | Owner | Target Latency |",
    "| --- | --- | --- |",
    "| Editor Core | Platform | < 16ms |",
    "| Semantic Merge | Storage | < 120ms |",
    "| MCP Bridge | AI Agents | Offline stdio |",
    "",
    "```rust",
    "let merged = teff_merge::merge_three_way(&base, &ours, &theirs)?;",
    "```",
    "",
    "> All edits remain plain Markdown readable in any Git viewer.",
    "",
  ].join("\n");

  const rfcBody = [
    "# RFC-014: Agent Review Workflow",
    "",
    "AI coding assistants connect to Teff via `teff-mcp` over stdio and leave anchored comments alongside human reviewers.",
    "",
    "## Open Questions",
    "",
    "1. Should CI fail on desynchronized targets by default?",
    "2. How should teams archive resolved discussions before publication?",
    "",
  ].join("\n");

  const a1 = findByteAnchor(designBody, "offline-first collaboration pipeline");
  const a2 = findByteAnchor(designBody, "primary branch");
  const d1Id = nextId();
  const d2Id = nextId();
  const occ1 = nextId();
  const occ2 = nextId();
  const p2Id = nextId();

  const docs = new Map<string, DocumentView>();
  const directories = new Set<string>([`${root}/docs`]);
  let head = "a91c4e0f12b7834c0192837465ab112233445566";

  const buildView = (
    path: string,
    body: string,
    discussions: DiscussionView[],
  ): DocumentView => {
    const layout = buildDemoRawLayout(body, discussions);
    const enriched = discussions.map((discussion) => ({
      ...discussion,
      marker_span: layout.markerSpans.get(discussion.id) ?? null,
      definition_span: layout.definitionSpans.get(discussion.id) ?? null,
    }));
    const token = fakeHash(path + body + JSON.stringify(enriched));
    const valid = enriched.every(
      (discussion) =>
        discussion.health !== "bad" && !discussion.opaque_quarantined,
    );
    const hasStale = enriched.some((discussion) => !discussion.synced);
    const badIds = enriched
      .filter(
        (discussion) =>
          discussion.health === "bad" || discussion.opaque_quarantined,
      )
      .map((discussion) => discussion.id);
    const conflicts: DocumentView["conflicts"] = [];
    for (const discussion of enriched) {
      if (
        discussion.conflict !== null &&
        !conflicts.some(
          (conflict) =>
            conflict.occurrence === discussion.conflict?.occurrence,
        )
      ) {
        conflicts.push(structuredClone(discussion.conflict));
      }
    }
    return {
      path,
      content_token: token,
      revision: 0,
      raw_bytes: layout.rawLength,
      body,
      public_markdown: layout.publicMarkdown,
      valid,
      has_stale: hasStale,
      ambiguous: false,
      structure_ok: true,
      outcome: !valid ? "invalid" : hasStale ? "desynchronized" : "clean",
      quarantine: {
        affected_discussions: badIds,
        commit_blocked: badIds.length > 0,
        ordinary_writes_disabled: badIds.length > 0,
        preserved_raw_document: false,
        spans: [],
      },
      diagnostics: [],
      discussions: enriched,
      conflicts,
    };
  };

  docs.set(
    `${root}/docs/architecture.md`,
    buildView(`${root}/docs/architecture.md`, designBody, [
      {
        id: d1Id,
        occurrence: occ1,
        summary: "Reply by Elena: Agreed, adding a benchmark note.",
        anchor: {
          marker_endpoint: a1.end,
          byte_length: a1.len,
          expected_sha1: fakeHash("offline-first collaboration pipeline"),
        },
        actual_sha1: fakeHash("offline-first collaboration pipeline"),
        synced: true,
        health: "clean",
        root: fakeHash(d1Id),
        computed_root: fakeHash(d1Id),
        marker_span: { start: a1.end, end: a1.end + 44 },
        definition_span: { start: 800, end: 1120 },
        unresolved: true,
        thread_status: "open",
        events: [
          {
            id: nextId(),
            kind: "comment",
            actor: "Marcus",
            text: "Should we call out that MCP agents share the exact same pipeline?",
            reason: null,
            version: null,
            decision: null,
            seen_replies: [],
            seen_versions: [],
            attributes: [],
          },
          {
            id: nextId(),
            kind: "reply",
            actor: "Elena",
            text: "Agreed, adding a benchmark note and MCP link in the table below.",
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
      },
      {
        id: d2Id,
        occurrence: occ2,
        summary: "Suggestion by Elena: `main` branch",
        anchor: {
          marker_endpoint: a2.end,
          byte_length: a2.len,
          expected_sha1: fakeHash("primary branch"),
        },
        actual_sha1: fakeHash("primary branch"),
        synced: true,
        health: "clean",
        root: fakeHash(d2Id),
        computed_root: fakeHash(d2Id),
        marker_span: { start: a2.end, end: a2.end + 44 },
        definition_span: { start: 1125, end: 1480 },
        unresolved: true,
        thread_status: "open",
        events: [
          {
            id: nextId(),
            kind: "propose",
            actor: "Elena",
            text: null,
            reason: "Match the Git main-only rule",
            version: {
              id: p2Id,
              thread: d2Id,
              revision: 1,
              occurrence: occ2,
              anchor: {
                marker_endpoint: 0,
                byte_length: a2.len,
                expected_sha1: fakeHash("primary branch"),
              },
              effect: "`main` branch",
            },
            decision: null,
            seen_replies: [],
            seen_versions: [],
            attributes: [],
          },
        ],
        proposals: [
          {
            version: {
              id: p2Id,
              thread: d2Id,
              revision: 1,
              occurrence: occ2,
              anchor: {
                marker_endpoint: 0,
                byte_length: a2.len,
                expected_sha1: fakeHash("primary branch"),
              },
              effect: "`main` branch",
            },
            verdict: "pending",
            superseded: false,
            rejected: false,
            accept_contributors: [],
          },
        ],
        conflict: null,
        opaque_quarantined: false,
      },
    ]),
  );

  docs.set(`${root}/docs/rfc-014.md`, buildView(`${root}/docs/rfc-014.md`, rfcBody, []));
  docs.set(
    `${root}/README.md`,
    buildView(
      `${root}/README.md`,
      "# Acme Engineering Docs\n\nWelcome to the local-first documentation workspace.\n",
      [],
    ),
  );

  const commits: GitCommitSummary[] = [
    {
      sha: "a91c4e0f12b7834c0192837465ab112233445566",
      short_sha: "a91c4e0",
      author: "Elena Vance",
      relative_date: "2 hours ago",
      subject: "docs: draft Q4 platform architecture",
    },
    {
      sha: "7f03b219c8e1204d99887766554433221100aabb",
      short_sha: "7f03b21",
      author: "Marcus Chen",
      relative_date: "yesterday",
      subject: "docs: add RFC-014 agent review workflow",
    },
  ];

  const getDoc = (path: string, expected?: string): DocumentView => {
    const doc = docs.get(path);
    if (doc === undefined) {
      throw { code: "io_error", message: `Document not found: ${path}` };
    }
    if (expected !== undefined && expected !== doc.content_token) {
      throw {
        code: "stale_content_token",
        message: `stale content token: expected ${expected}, actual ${doc.content_token}`,
      };
    }
    return structuredClone(doc);
  };

  const requireDiscussion = (
    doc: DocumentView,
    discussionId: string,
  ): DiscussionView => {
    const discussion = doc.discussions.find(
      (item) => item.id === discussionId,
    );
    if (discussion === undefined) {
      throw { code: "invalid_input", message: "discussion not found" };
    }
    return discussion;
  };

  const ensureParentDirectories = (path: string): void => {
    let cursor = path;
    while (true) {
      const slash = cursor.lastIndexOf("/");
      if (slash <= root.length) break;
      cursor = cursor.slice(0, slash);
      if (cursor.startsWith(root)) directories.add(cursor);
    }
  };

  const saveDoc = (doc: DocumentView): DocumentView => {
    const updated = buildView(doc.path, doc.body, doc.discussions);
    docs.set(doc.path, updated);
    return structuredClone(updated);
  };

  const validateBodyRange = (body: string, start: number, end: number): void => {
    const bytes = encodeUtf8(body);
    if (start < 0 || end < start || end > bytes.length) {
      throw {
        code: "invalid_input",
        message: "body range is outside the document body",
      };
    }
  };

  const fail = (code: string, message: string): never => {
    throw { code, message };
  };

  const ensureMutableDiscussion = (discussion: DiscussionView): void => {
    if (discussion.opaque_quarantined || discussion.health === "bad") {
      fail("domain_refusal", "target discussion is corrupt or quarantined");
    }
  };

  const findProposal = (
    doc: DocumentView,
    discussion: DiscussionView,
    versionId: string,
  ): ProposalView => {
    const proposal = discussion.proposals.find(
      (item) => item.version.id === versionId,
    );
    if (proposal !== undefined) {
      if (proposal.version.thread !== discussion.id) {
        fail("invalid_input", "proposal version belongs to another discussion");
      }
      return proposal;
    }
    for (const other of doc.discussions) {
      if (
        other.id !== discussion.id &&
        other.proposals.some((item) => item.version.id === versionId)
      ) {
        fail("invalid_input", "proposal version belongs to another discussion");
      }
    }
    return fail("invalid_input", "proposal version is not present in history");
  };

  const requirePendingCurrentProposal = (
    discussion: DiscussionView,
    proposal: ProposalView,
    allowSuperseded = false,
  ): void => {
    if (proposal.verdict !== "pending") {
      fail("invalid_input", "proposal version is no longer pending");
    }
    if (!allowSuperseded && proposal.superseded) {
      fail("invalid_input", "proposal version is superseded");
    }
    if (
      proposal.version.occurrence !== discussion.occurrence ||
      proposal.version.anchor.byte_length !==
        discussion.anchor.byte_length ||
      proposal.version.anchor.expected_sha1 !==
        discussion.anchor.expected_sha1
    ) {
      fail(
        "invalid_input",
        "proposal version target is stale for the current selection",
      );
    }
  };

  const proposalAuthor = (
    discussion: DiscussionView,
    versionId: string,
  ): string | null => {
    const propose = discussion.events.find(
      (event) => event.kind === "propose" && event.version?.id === versionId,
    );
    return propose?.actor ?? null;
  };

  const collectAcceptedEffects = (
    doc: DocumentView,
    occurrence: string,
  ): { effects: Map<string, Set<string>>; opposed: boolean } => {
    const effects = new Map<string, Set<string>>();
    let opposed = false;
    for (const discussion of doc.discussions) {
      for (const proposal of discussion.proposals) {
        if (proposal.version.occurrence !== occurrence) continue;
        if (proposal.verdict === "opposed") opposed = true;
        if (proposal.verdict !== "accepted") continue;
        const contributors =
          effects.get(proposal.version.effect) ?? new Set<string>();
        for (const contributor of proposal.accept_contributors) {
          contributors.add(contributor);
        }
        effects.set(proposal.version.effect, contributors);
      }
    }
    return { effects, opposed };
  };

  const appendDecisionEvent = (
    discussion: DiscussionView,
    actor: string,
    proposal: ProposalView,
    decision: "accept" | "reject" | "withdraw",
    seenVersions: string[],
  ): void => {
    discussion.events.push({
      id: nextId(),
      kind: "decide",
      actor,
      text: null,
      reason: null,
      version: proposal.version,
      decision,
      seen_replies: [],
      seen_versions: seenVersions,
      attributes: [],
    });
    discussion.summary = renderDiscussionSummary(discussion);
  };

  const canResolveDiscussion = (
    doc: DocumentView,
    discussion: DiscussionView,
  ): boolean => {
    if (discussion.thread_status === "resolved") return false;
    if (discussion.conflict !== null || discussion.opaque_quarantined) {
      return false;
    }
    const accepted = collectAcceptedEffects(doc, discussion.occurrence);
    if (accepted.opposed || accepted.effects.size > 1) return false;
    return !discussion.proposals.some((proposal) => {
      if (proposal.superseded) return false;
      if (proposal.version.occurrence !== discussion.occurrence) return false;
      if (proposal.verdict === "pending" || proposal.verdict === "opposed") {
        return true;
      }
      return (
        proposal.verdict === "accepted" &&
        !proposalIsApplied(doc, discussion, proposal)
      );
    });
  };

  const autoResolveDiscussion = (
    discussion: DiscussionView,
    actor: string,
  ): void => {
    discussion.thread_status = "resolved";
    discussion.unresolved = false;
    const seenReplies = discussion.events
      .filter((event) => event.kind === "reply")
      .map((event) => event.id);
    discussion.events.push({
      id: nextId(),
      kind: "resolve",
      actor,
      text: null,
      reason: null,
      version: null,
      decision: null,
      seen_replies: seenReplies,
      seen_versions: [],
      attributes: [],
    });
    discussion.summary = renderDiscussionSummary(discussion);
  };

  const applyAcceptedVersion = (
    doc: DocumentView,
    discussion: DiscussionView,
    versionId: string,
  ): ProposalView => {
    const proposal = findProposal(doc, discussion, versionId);
    if (proposal.verdict !== "accepted" || proposal.superseded) {
      fail("invalid_input", "proposal version is not approved for application");
    }
    if (proposal.version.occurrence !== discussion.occurrence) {
      fail(
        "invalid_input",
        "proposal version does not match the current occurrence",
      );
    }
    ensureMutableDiscussion(discussion);
    refreshDiscussionSync(doc);
    if (proposalIsApplied(doc, discussion, proposal)) {
      return proposal;
    }
    if (!discussion.synced || discussion.health !== "clean") {
      fail("domain_refusal", "target is not synced or has a conflict");
    }
    const accepted = collectAcceptedEffects(doc, discussion.occurrence);
    if (accepted.opposed) {
      fail("domain_refusal", "opposed verdicts for this occurrence");
    }
    if (accepted.effects.size !== 1) {
      fail("domain_refusal", "no unique accepted effect for this occurrence");
    }
    const [soleEffect] = accepted.effects.keys();
    if (soleEffect !== proposal.version.effect) {
      fail("domain_refusal", "no unique accepted effect for this occurrence");
    }
    const bytes = encodeUtf8(doc.body);
    const start =
      discussion.anchor.marker_endpoint - discussion.anchor.byte_length;
    const end = discussion.anchor.marker_endpoint;
    if (start < 0 || end > bytes.length || start > end) {
      fail("domain_refusal", "target anchor is out of bounds");
    }
    for (const other of doc.discussions) {
      if (other.id === discussion.id) continue;
      if (
        other.anchor.marker_endpoint > start &&
        other.anchor.marker_endpoint < end
      ) {
        fail("domain_refusal", "apply target contains another discussion marker");
      }
    }
    if (discussion.anchor.byte_length > 0) {
      for (const other of doc.discussions) {
        if (other.id === discussion.id || other.anchor.byte_length === 0) {
          continue;
        }
        const otherEnd = other.anchor.marker_endpoint;
        const otherStart = otherEnd - other.anchor.byte_length;
        if (start < otherEnd && otherStart < end) {
          fail("domain_refusal", "apply target overlaps another discussion");
        }
      }
    }
    const replacement = encodeUtf8(proposal.version.effect);
    const fragment = bytes.slice(start, end);
    if (!bytesEqual(fragment, replacement)) {
      const nextBytes = new Uint8Array(
        start + replacement.length + (bytes.length - end),
      );
      nextBytes.set(bytes.slice(0, start), 0);
      nextBytes.set(replacement, start);
      nextBytes.set(bytes.slice(end), start + replacement.length);
      const delta = replacement.length - (end - start);
      doc.body = decodeUtf8(nextBytes);
      discussion.anchor = {
        marker_endpoint: start + replacement.length,
        byte_length: replacement.length,
        expected_sha1: fakeHash(proposal.version.effect),
      };
      for (const other of doc.discussions) {
        if (other.id === discussion.id) continue;
        if (other.anchor.marker_endpoint >= end) {
          other.anchor.marker_endpoint = Math.max(
            0,
            other.anchor.marker_endpoint + delta,
          );
        }
      }
      refreshDiscussionSync(doc);
    }
    return proposal;
  };

  const runReview = (
    doc: DocumentView,
    request: ReviewRequest,
  ): DocumentView => {
    if (request.actor.trim().length === 0) {
      fail("invalid_input", "review requires a non-empty actor");
    }
    if (!Array.isArray(request.steps) || request.steps.length === 0) {
      fail("invalid_input", "review requires at least one step");
    }
    const actor = request.actor;
    const maybeResolve = new Set<string>();
    const revised = new Set<string>();
    for (const step of request.steps) {
      switch (step.kind) {
        case "accept": {
          const discussion = requireDiscussion(doc, step.discussion_id);
          ensureMutableDiscussion(discussion);
          const proposal = findProposal(doc, discussion, step.version_id);
          requirePendingCurrentProposal(discussion, proposal);
          refreshDiscussionSync(doc);
          if (!discussion.synced || discussion.health !== "clean") {
            fail("domain_refusal", "target is not synced or has a conflict");
          }
          proposal.verdict = "accepted";
          if (!proposal.accept_contributors.includes(actor)) {
            proposal.accept_contributors.push(actor);
          }
          for (const other of discussion.proposals) {
            if (other.version.id === proposal.version.id) continue;
            if (
              other.verdict === "pending" &&
              !other.superseded &&
              other.version.occurrence === proposal.version.occurrence &&
              other.version.effect !== proposal.version.effect
            ) {
              other.superseded = true;
            }
          }
          appendDecisionEvent(
            discussion,
            actor,
            proposal,
            "accept",
            discussion.proposals
              .filter((item) => item.version.id !== proposal.version.id)
              .map((item) => item.version.id),
          );
          const hasPendingAlternative = discussion.proposals.some(
            (other) =>
              other.version.id !== proposal.version.id &&
              !other.superseded &&
              other.version.occurrence === discussion.occurrence &&
              other.verdict === "pending",
          );
          if (!hasPendingAlternative) {
            applyAcceptedVersion(doc, discussion, proposal.version.id);
            maybeResolve.add(discussion.id);
          }
          break;
        }
        case "reject": {
          const discussion = requireDiscussion(doc, step.discussion_id);
          ensureMutableDiscussion(discussion);
          const proposal = findProposal(doc, discussion, step.version_id);
          requirePendingCurrentProposal(discussion, proposal, true);
          proposal.verdict = "rejected";
          proposal.rejected = true;
          appendDecisionEvent(discussion, actor, proposal, "reject", []);
          maybeResolve.add(discussion.id);
          break;
        }
        case "withdraw": {
          const discussion = requireDiscussion(doc, step.discussion_id);
          ensureMutableDiscussion(discussion);
          const proposal = findProposal(doc, discussion, step.version_id);
          requirePendingCurrentProposal(discussion, proposal, true);
          proposal.verdict = "withdrawn";
          appendDecisionEvent(discussion, actor, proposal, "withdraw", []);
          maybeResolve.add(discussion.id);
          break;
        }
        case "apply": {
          const discussion = requireDiscussion(doc, step.discussion_id);
          applyAcceptedVersion(doc, discussion, step.version_id);
          maybeResolve.add(discussion.id);
          break;
        }
        case "revise": {
          const discussion = requireDiscussion(doc, step.discussion_id);
          ensureMutableDiscussion(discussion);
          const proposal = findProposal(doc, discussion, step.version_id);
          requirePendingCurrentProposal(discussion, proposal);
          if (discussion.thread_status === "resolved") {
            fail("invalid_input", "cannot revise a resolved discussion");
          }
          const author = proposalAuthor(discussion, proposal.version.id);
          if (author === null || author !== actor) {
            fail("invalid_input", "only the author can revise this proposal");
          }
          if (typeof step.replacement !== "string") {
            fail("invalid_input", "revised replacement must be text");
          }
          refreshDiscussionSync(doc);
          if (!discussion.synced || discussion.health !== "clean") {
            fail("domain_refusal", "target is not synced or has a conflict");
          }
          proposal.verdict = "withdrawn";
          appendDecisionEvent(discussion, actor, proposal, "withdraw", []);
          const nextRevision =
            Math.max(
              0,
              ...discussion.proposals.map((item) => item.version.revision),
            ) + 1;
          const version = {
            id: nextId(),
            thread: discussion.id,
            revision: nextRevision,
            occurrence: discussion.occurrence,
            anchor: {
              marker_endpoint: 0,
              byte_length: discussion.anchor.byte_length,
              expected_sha1: discussion.anchor.expected_sha1,
            },
            effect: step.replacement,
          };
          discussion.proposals.push({
            version,
            verdict: "pending",
            superseded: false,
            rejected: false,
            accept_contributors: [],
          });
          discussion.events.push({
            id: nextId(),
            kind: "propose",
            actor,
            text: null,
            reason: null,
            version,
            decision: null,
            seen_replies: [],
            seen_versions: [],
            attributes: [],
          });
          discussion.summary = renderDiscussionSummary(discussion);
          maybeResolve.delete(discussion.id);
          revised.add(discussion.id);
          break;
        }
        case "edit":
        case "delete":
        case "react":
        case "assign": {
          const discussion = requireDiscussion(doc, step.discussion_id);
          ensureMutableDiscussion(discussion);
          const target = discussion.events.find(
            (event) => event.id === step.event_id,
          );
          if (target === undefined) {
            throw { code: "invalid_input", message: "message event not found" };
          }
          if (!isBaseMessageEvent(target)) {
            throw {
              code: "invalid_input",
              message: "target event is not a comment or reply",
            };
          }
          const projected = projectMessageState(discussion.events).get(
            target.id,
          );
          if (projected?.deleted) {
            fail("invalid_input", "message has been deleted");
          }
          let value: string;
          if (step.kind === "edit") {
            if (target.actor !== actor) {
              fail("invalid_input", "only the author can edit this message");
            }
            if (typeof step.value !== "string" || step.value.trim().length === 0) {
              fail("invalid_input", "edited message must not be empty");
            }
            value = step.value;
          } else if (step.kind === "delete") {
            if (target.actor !== actor) {
              fail("invalid_input", "only the author can delete this message");
            }
            value = "";
          } else if (step.kind === "react") {
            if (typeof step.value !== "string" || step.value.trim().length === 0) {
              fail("invalid_input", "reaction must not be empty");
            }
            value = step.value;
          } else {
            if (typeof step.value !== "string") {
              fail("invalid_input", "assignee must be text");
            }
            value = step.value.trim().length === 0 ? "" : step.value;
          }
          discussion.events.push({
            id: nextId(),
            kind: "comment",
            actor,
            text: null,
            reason: null,
            version: null,
            decision: null,
            seen_replies: [],
            seen_versions: [],
            attributes: [
              { name: "action", value: step.kind },
              { name: "message_id", value: target.id },
              { name: "value", value },
            ],
          });
          discussion.summary = renderDiscussionSummary(discussion);
          break;
        }
      }
    }
    for (const discussionId of maybeResolve) {
      if (revised.has(discussionId)) continue;
      const discussion = doc.discussions.find(
        (item) => item.id === discussionId,
      );
      if (
        discussion !== undefined &&
        canResolveDiscussion(doc, discussion)
      ) {
        autoResolveDiscussion(discussion, actor);
      }
    }
    return doc;
  };

  return {
    mode: "demo",
    openDocument: async (path) => getDoc(path),
    reloadDocument: async (path) => getDoc(path),
    addComment: async (path, expected, request) => {
      const doc = getDoc(path, expected);
      if (
        request.actor.trim().length === 0 ||
        request.text.trim().length === 0
      ) {
        throw {
          code: "invalid_input",
          message: "add comment requires non-empty actor and text",
        };
      }
      validateBodyRange(doc.body, request.start, request.end);
      const id = nextId();
      const occ = nextId();
      const fragment = decodeUtf8(
        encodeUtf8(doc.body).slice(request.start, request.end),
      );
      const hash = fakeHash(fragment);
      doc.discussions.push({
        id,
        occurrence: occ,
        summary: `Comment by ${request.actor}: ${request.text}`,
        anchor: {
          marker_endpoint: request.end,
          byte_length: request.end - request.start,
          expected_sha1: hash,
        },
        actual_sha1: hash,
        synced: true,
        health: "clean",
        root: fakeHash(id),
        computed_root: fakeHash(id),
        marker_span: null,
        definition_span: null,
        unresolved: true,
        thread_status: "open",
        events: [
          {
            id: nextId(),
            kind: "comment",
            actor: request.actor,
            text: request.text,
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
      });
      const created = doc.discussions[doc.discussions.length - 1]!;
      created.summary = renderDiscussionSummary(created);
      return saveDoc(doc);
    },
    reply: async (path, expected, request) => {
      const doc = getDoc(path, expected);
      const d = requireDiscussion(doc, request.discussion_id);
      if (request.actor.trim().length === 0 || request.body.trim().length === 0) {
        throw {
          code: "invalid_input",
          message: "reply requires non-empty actor and body",
        };
      }
      d.events.push({
        id: nextId(),
        kind: "reply",
        actor: request.actor,
        text: request.body,
        reason: null,
        version: null,
        decision: null,
        seen_replies: [],
        seen_versions: [],
        attributes: [],
      });
      d.summary = renderDiscussionSummary(d);
      return saveDoc(doc);
    },
    reopen: async (path, expected, request) => {
      const doc = getDoc(path, expected);
      const d = requireDiscussion(doc, request.discussion_id);
      if (request.actor.trim().length === 0) {
        throw {
          code: "invalid_input",
          message: "reopen requires a non-empty actor",
        };
      }
      d.thread_status = "reopened";
      d.unresolved = true;
      d.events.push({
        id: nextId(),
        kind: "reply",
        actor: request.actor,
        text: request.body,
        reason: null,
        version: null,
        decision: null,
        seen_replies: [],
        seen_versions: [],
        attributes: [],
      });
      d.summary = renderDiscussionSummary(d);
      return saveDoc(doc);
    },
    resolve: async (path, expected, request) => {
      const doc = getDoc(path, expected);
      const d = requireDiscussion(doc, request.discussion_id);
      if (request.actor.trim().length === 0) {
        throw {
          code: "invalid_input",
          message: "resolve requires a non-empty actor",
        };
      }
      d.thread_status = "resolved";
      d.unresolved = false;
      d.events.push({
        id: nextId(),
        kind: "resolve",
        actor: request.actor,
        text: null,
        reason: null,
        version: null,
        decision: null,
        seen_replies: [],
        seen_versions: [],
        attributes: [],
      });
      d.summary = renderDiscussionSummary(d);
      return saveDoc(doc);
    },
    suggest: async (path, expected, request) => {
      const doc = getDoc(path, expected);
      const d = requireDiscussion(doc, request.discussion_id);
      if (request.actor.trim().length === 0) {
        throw {
          code: "invalid_input",
          message: "suggest requires a non-empty actor",
        };
      }
      const versionId = nextId();
      const proposal: ProposalView = {
        version: {
          id: versionId,
          thread: d.id,
          revision: d.proposals.length + 1,
          occurrence: d.occurrence,
          anchor: {
            marker_endpoint: 0,
            byte_length: d.anchor.byte_length,
            expected_sha1: d.anchor.expected_sha1,
          },
          effect: request.replacement,
        },
        verdict: "pending",
        superseded: false,
        rejected: false,
        accept_contributors: [],
      };
      d.proposals.push(proposal);
      d.events.push({
        id: nextId(),
        kind: "propose",
        actor: request.actor,
        text: null,
        reason: request.reason || null,
        version: proposal.version,
        decision: null,
        seen_replies: [],
        seen_versions: [],
        attributes: [],
      });
      d.summary = renderDiscussionSummary(d);
      return saveDoc(doc);
    },
    addSuggestion: async (path, expected, request) => {
      const doc = getDoc(path, expected);
      if (request.actor.trim().length === 0) {
        throw {
          code: "invalid_input",
          message: "add suggestion requires a non-empty actor",
        };
      }
      validateBodyRange(doc.body, request.start, request.end);
      const id = nextId();
      const occ = nextId();
      const versionId = nextId();
      const fragment = decodeUtf8(
        encodeUtf8(doc.body).slice(request.start, request.end),
      );
      const hash = fakeHash(fragment);
      const anchor = {
        marker_endpoint: request.end,
        byte_length: request.end - request.start,
        expected_sha1: hash,
      };
      const version = {
        id: versionId,
        thread: id,
        revision: 1,
        occurrence: occ,
        anchor: {
          marker_endpoint: 0,
          byte_length: anchor.byte_length,
          expected_sha1: anchor.expected_sha1,
        },
        effect: request.replacement,
      };
      const events: DiscussionView["events"] = [];
      if (request.comment) {
        events.push({
          id: nextId(),
          kind: "comment",
          actor: request.actor,
          text: request.comment,
          reason: null,
          version: null,
          decision: null,
          seen_replies: [],
          seen_versions: [],
          attributes: [],
        });
      }
      events.push({
        id: nextId(),
        kind: "propose",
        actor: request.actor,
        text: null,
        reason: request.reason || null,
        version,
        decision: null,
        seen_replies: [],
        seen_versions: [],
        attributes: [],
      });
      doc.discussions.push({
        id,
        occurrence: occ,
        summary: `Suggestion by ${request.actor}: ${request.reason || request.replacement || "(delete)"}`,
        anchor,
        actual_sha1: hash,
        synced: true,
        health: "clean",
        root: fakeHash(id),
        computed_root: fakeHash(id),
        marker_span: null,
        definition_span: null,
        unresolved: true,
        thread_status: "open",
        events,
        proposals: [
          {
            version,
            verdict: "pending",
            superseded: false,
            rejected: false,
            accept_contributors: [],
          },
        ],
        conflict: null,
        opaque_quarantined: false,
      });
      const created = doc.discussions[doc.discussions.length - 1]!;
      created.summary = renderDiscussionSummary(created);
      return saveDoc(doc);
    },
    reattach: async (path, expected, request) => {
      const doc = getDoc(path, expected);
      const d = requireDiscussion(doc, request.discussion_id);
      if (
        request.actor.trim().length === 0 ||
        request.reason.trim().length === 0
      ) {
        throw {
          code: "invalid_input",
          message: "reattach requires an explicit actor and reason",
        };
      }
      validateBodyRange(doc.body, request.start, request.end);
      if (request.end === request.start) {
        throw {
          code: "invalid_input",
          message: "reattach range must not be empty",
        };
      }
      const fragment = decodeUtf8(
        encodeUtf8(doc.body).slice(request.start, request.end),
      );
      const hash = fakeHash(fragment);
      d.occurrence = nextId();
      d.anchor = {
        marker_endpoint: request.end,
        byte_length: request.end - request.start,
        expected_sha1: hash,
      };
      d.actual_sha1 = hash;
      d.synced = true;
      d.health = "clean";
      d.events.push({
        id: nextId(),
        kind: "reattach",
        actor: request.actor,
        text: null,
        reason: request.reason,
        version: null,
        decision: null,
        seen_replies: [],
        seen_versions: [],
        attributes: [],
      });
      d.summary = renderDiscussionSummary(d);
      return saveDoc(doc);
    },
    decide: async (path, expected, request) => {
      const doc = getDoc(path, expected);
      const d = requireDiscussion(doc, request.discussion_id);
      const p = d.proposals.find(
        (item) => item.version.id === request.version_id,
      );
      if (p === undefined) {
        throw {
          code: "invalid_input",
          message: "proposal version is not present in history",
        };
      }
      if (
        request.decision !== "accept" &&
        request.decision !== "reject" &&
        request.decision !== "withdraw"
      ) {
        throw { code: "invalid_input", message: "invalid decision" };
      }
      for (const seen of request.seen_versions) {
        if (!d.proposals.some((item) => item.version.id === seen)) {
          throw {
            code: "invalid_input",
            message: "seen proposal version is not present",
          };
        }
      }
      if (request.decision === "accept") {
        p.verdict = "accepted";
        if (!p.accept_contributors.includes(request.actor)) {
          p.accept_contributors.push(request.actor);
        }
        for (const other of d.proposals) {
          if (
            other.version.id !== p.version.id &&
            other.verdict === "pending"
          ) {
            other.superseded = true;
          }
        }
      } else if (request.decision === "reject") {
        p.verdict = "rejected";
        p.rejected = true;
      } else {
        p.verdict = "withdrawn";
      }
      d.events.push({
        id: nextId(),
        kind: "decide",
        actor: request.actor,
        text: null,
        reason: null,
        version: p.version,
        decision: request.decision,
        seen_replies: [],
        seen_versions: request.seen_versions,
        attributes: [],
      });
      d.summary = renderDiscussionSummary(d);
      return saveDoc(doc);
    },
    review: async (path, expected, request) => {
      const doc = getDoc(path, expected);
      const updated = runReview(doc, request);
      if (request.preview === true) {
        return structuredClone(
          buildView(updated.path, updated.body, updated.discussions),
        );
      }
      return saveDoc(updated);
    },
    applyAccepted: async (path, expected, request) => {
      const doc = getDoc(path, expected);
      const d = requireDiscussion(doc, request.discussion_id);
      if (!d.synced || d.health !== "clean") {
        throw {
          code: "domain_refusal",
          message: "target is not synced or has a conflict",
        };
      }
      const accepted = d.proposals.find((p) => p.verdict === "accepted");
      if (accepted === undefined) {
        throw {
          code: "domain_refusal",
          message: "no unique accepted effect for this occurrence",
        };
      }
      const bytes = encodeUtf8(doc.body);
      const start = d.anchor.marker_endpoint - d.anchor.byte_length;
      const end = d.anchor.marker_endpoint;
      if (start < 0 || end > bytes.length || start > end) {
        throw {
          code: "domain_refusal",
          message: "target anchor is out of bounds",
        };
      }
      for (const other of doc.discussions) {
        if (
          other.id !== d.id &&
          other.anchor.marker_endpoint > start &&
          other.anchor.marker_endpoint < end
        ) {
          throw {
            code: "invalid_input",
            message: "apply target contains another discussion marker",
          };
        }
      }
      const rep = encodeUtf8(accepted.version.effect);
      const nextBytes = new Uint8Array(start + rep.length + (bytes.length - end));
      nextBytes.set(bytes.slice(0, start), 0);
      nextBytes.set(rep, start);
      nextBytes.set(bytes.slice(end), start + rep.length);
      const delta = rep.length - (end - start);
      doc.body = decodeUtf8(nextBytes);
      d.anchor = {
        marker_endpoint: start + rep.length,
        byte_length: rep.length,
        expected_sha1: fakeHash(accepted.version.effect),
      };
      for (const other of doc.discussions) {
        if (other.id !== d.id && other.anchor.marker_endpoint > end) {
          other.anchor.marker_endpoint += delta;
        }
      }
      refreshDiscussionSync(doc);
      return saveDoc(doc);
    },
    directEdit: async (path, expected, request) => {
      const doc = getDoc(path, expected);
      if (request.edits.length === 0) {
        throw {
          code: "invalid_input",
          message: "direct edit requires at least one edit",
        };
      }
      const bytes = encodeUtf8(doc.body);
      const ordered = [...request.edits].sort(
        (left, right) => left.start - right.start || left.end - right.end,
      );
      let previousEnd = 0;
      for (const edit of ordered) {
        if (
          edit.start < 0 ||
          edit.start > edit.end ||
          edit.end > bytes.length
        ) {
          throw {
            code: "invalid_input",
            message: "body edit range is outside the body",
          };
        }
        if (edit.start < previousEnd) {
          throw {
            code: "invalid_input",
            message: "body edit ranges must be ordered and non-overlapping",
          };
        }
        previousEnd = edit.end;
      }
      const chunks: Uint8Array[] = [];
      let cursor = 0;
      for (const edit of ordered) {
        chunks.push(bytes.slice(cursor, edit.start));
        chunks.push(Uint8Array.from(edit.replacement));
        cursor = edit.end;
      }
      chunks.push(bytes.slice(cursor));
      const nextBytes = concatBytes(chunks);
      refreshDiscussionSync(doc);
      const ordinaryCommentAnchors = new Map<string, boolean>();
      for (const discussion of doc.discussions) {
        ordinaryCommentAnchors.set(
          discussion.id,
          isOrdinaryCommentAnchor(discussion),
        );
      }
      for (const discussion of doc.discussions) {
        if (ordinaryCommentAnchors.get(discussion.id) === true) {
          const originalEnd = Math.max(0, discussion.anchor.marker_endpoint);
          const originalStart = Math.max(
            0,
            originalEnd - discussion.anchor.byte_length,
          );
          let start: number;
          let end: number;
          if (originalStart === originalEnd) {
            const point = Math.max(
              0,
              Math.min(nextBytes.length, mapPointRight(originalEnd, ordered)),
            );
            start = point;
            end = point;
          } else {
            const mapped = followCommentAnchorRange(
              originalStart,
              originalEnd,
              ordered,
            );
            start = Math.max(0, Math.min(nextBytes.length, mapped.start));
            end = Math.max(start, Math.min(nextBytes.length, mapped.end));
          }
          const fragment = decodeUtf8(nextBytes.slice(start, end));
          discussion.anchor = {
            marker_endpoint: end,
            byte_length: end - start,
            expected_sha1: fakeHash(fragment),
          };
        } else {
          discussion.anchor = {
            ...discussion.anchor,
            marker_endpoint: mapSelectionEnd(
              discussion.anchor.marker_endpoint,
              ordered,
            ),
          };
        }
      }
      doc.body = decodeUtf8(nextBytes);
      refreshDiscussionSync(doc);
      return saveDoc(doc);
    },
    recoverDocument: async (path, expected, request) => {
      const doc = getDoc(path, expected);
      if (
        request.actor.trim().length === 0 ||
        request.reason.trim().length === 0
      ) {
        throw {
          code: "invalid_recovery_request",
          message: "document recovery requires non-empty actor and reason",
        };
      }
      if (request.mode.mode === "restore_from_commit") {
        const commit = request.mode.commit.trim();
        if (commit.length === 0) {
          throw {
            code: "invalid_restore_target",
            message: "commit must not be empty",
          };
        }
        if (
          !commits.some(
            (item) => item.sha === commit || item.short_sha === commit,
          )
        ) {
          throw {
            code: "invalid_restore_target",
            message: `cannot read document from commit \`${commit}\``,
          };
        }
        return {
          document: doc,
          receipt: {
            mode: request.mode,
            target: commit,
            actor: request.actor,
            reason: request.reason,
            remaining_quarantine: doc.quarantine,
          },
        };
      }
      const discussionId = request.mode.discussion_id;
      const discussion = doc.discussions.find(
        (item) => item.id === discussionId,
      );
      if (discussion === undefined) {
        throw {
          code: "recovery_target_not_found",
          message: `discussion not found: ${discussionId}`,
        };
      }
      if (discussion.health !== "bad" && !discussion.opaque_quarantined) {
        throw {
          code: "invalid_recovery_request",
          message: "discussion root is already valid; recovery is not needed",
        };
      }
      if (request.mode.mode === "remove_discussion") {
        doc.discussions = doc.discussions.filter(
          (item) => item.id !== discussionId,
        );
      } else {
        discussion.opaque_quarantined = false;
        discussion.health = "clean";
        refreshDiscussionSync(doc);
      }
      const saved = saveDoc(doc);
      return {
        document: saved,
        receipt: {
          mode: request.mode,
          target: discussionId,
          actor: request.actor,
          reason: request.reason,
          remaining_quarantine: saved.quarantine,
        },
      };
    },
    gitStatus: async (): Promise<GitStatusView> => ({
      on_main: true,
      branch: "main",
      commit: head,
      detached: false,
      clean: false,
      upstream: "origin/main",
      ahead: 1,
      behind: 0,
      entries: [
        {
          path: "docs/architecture.md",
          original_path: null,
          kind: "ordinary",
          index_status: null,
          worktree_status: "M",
        },
      ],
    }),
    gitRepoRoot: async (path) => {
      if (path !== root && !path.startsWith(`${root}/`)) {
        throw { code: "io_error", message: `not inside repository: ${path}` };
      }
      return root;
    },
    gitCommitSigned: async (_repo, request) => {
      if ((request.expected_head ?? null) !== head) {
        throw {
          code: "stale_head",
          message: `commit refused: HEAD changed (expected ${request.expected_head}, actual ${head})`,
        };
      }
      for (const document of request.documents) {
        const stored = docs.get(`${root}/${document.path}`);
        if (stored === undefined) {
          throw {
            code: "stale_document",
            message: `document not found: ${document.path}`,
          };
        }
        if (stored.content_token !== document.content_token) {
          throw {
            code: "stale_document",
            message: `stale content token for ${document.path}`,
          };
        }
      }
      const commit = fakeHash(request.message + Date.now());
      head = commit;
      commits.unshift({
        sha: commit,
        short_sha: commit.slice(0, 7),
        author: "Elena Vance",
        relative_date: "just now",
        subject: request.message,
      });
      return {
        commit,
        branch: "main",
        staged_paths: request.documents.map((item) => item.path),
        message: request.message,
      };
    },
    gitFetchMergeMain: async (_repo, request) => {
      if (request.expected_head !== head) {
        throw {
          code: "stale_head",
          message: `fetch refused: HEAD changed (expected ${request.expected_head}, actual ${head})`,
        };
      }
      return {
        outcome: "up_to_date",
        commit: head,
        previous: head,
        target: head,
        conflicts: [],
      };
    },
    gitPushMain: async (_repo, request) => {
      if (request.expected_head !== head) {
        throw {
          code: "stale_head",
          message: `push refused: HEAD changed (expected ${request.expected_head}, actual ${head})`,
        };
      }
      return {
        remote: request.remote,
        refspec: "refs/heads/main:refs/heads/main",
        status: "up_to_date",
        summary: "Pushed to origin/main",
      };
    },
    semanticMerge: async (_repo, request) => {
      if (request.expected_head !== head) {
        throw {
          code: "stale_head",
          message: `merge refused: HEAD changed (expected ${request.expected_head}, actual ${head})`,
        };
      }
      for (const document of request.documents) {
        const stored = docs.get(`${root}/${document.path}`);
        if (stored === undefined || stored.content_token !== document.content_token) {
          throw {
            code: "stale_document",
            message: `stale content token for ${document.path}`,
          };
        }
      }
      return {
        status: "up_to_date",
        ours: head,
        base: head,
        theirs: head,
        merge_commit: null,
        parents: [],
        documents: request.documents.map((document) => ({
          path: document.path,
          status: "up_to_date",
          merged: [],
          conflict_report: null,
        })),
        conflict_report: null,
      };
    },
    resolveSemanticConflicts: async (_repo, request) => {
      if (request.expected_head !== head) {
        throw {
          code: "stale_head",
          message: `merge resolution refused: HEAD changed (expected ${request.expected_head}, actual ${head})`,
        };
      }
      const previous = head;
      const mergeCommit = fakeHash(`merged:${Date.now()}`);
      head = mergeCommit;
      commits.unshift({
        sha: mergeCommit,
        short_sha: mergeCommit.slice(0, 7),
        author: "Elena Vance",
        relative_date: "just now",
        subject: "Merge remote changes",
      });
      return {
        status: "clean",
        ours: previous,
        base: previous,
        theirs: request.expected_theirs,
        merge_commit: mergeCommit,
        parents: [previous, request.expected_theirs],
        documents: request.documents.map((document) => ({
          path: document.path,
          status: "clean",
          merged: [],
          conflict_report: null,
        })),
        conflict_report: null,
      };
    },
    defaultWorkspacePath: async () => root,
    listWorkspaceFiles: async (requestedRoot?: string): Promise<WorkspaceListing> => {
      if (
        requestedRoot !== undefined &&
        requestedRoot.trim().length > 0 &&
        requestedRoot.trim() !== root
      ) {
        throw {
          code: "io_error",
          message: `Cannot open workspace folder '${requestedRoot}'`,
        };
      }
      const directoryEntries = Array.from(directories)
        .filter((directory) => directory !== root)
        .sort((left, right) => left.localeCompare(right))
        .map((directory) => ({
          path: directory,
          relative_path: directory.slice(root.length + 1),
          name: directory.split("/").pop() ?? directory,
          is_dir: true,
          open_discussions: 0,
          pending_suggestions: 0,
          has_desync: false,
          valid: true,
          ambiguous: false,
          inspected: true,
          modified_ms: Date.now(),
        }));
      const documentEntries = Array.from(docs.values())
        .sort((left, right) => left.path.localeCompare(right.path))
        .map((doc) => ({
          path: doc.path,
          relative_path: doc.path.slice(root.length + 1),
          name: doc.path.split("/").pop() ?? doc.path,
          is_dir: false,
          open_discussions: doc.discussions.filter(
            (discussion) => discussion.thread_status !== "resolved",
          ).length,
          pending_suggestions: doc.discussions.reduce(
            (sum, discussion) =>
              sum +
              discussion.proposals.filter(
                (proposal) =>
                  proposal.verdict === "pending" && !proposal.superseded,
              ).length,
            0,
          ),
          has_desync: doc.has_stale,
          valid: doc.valid,
          ambiguous: doc.ambiguous,
          inspected: true,
          modified_ms: Date.now(),
        }));
      return {
        root,
        name: "acme-docs",
        repo_root: root,
        entries: [...directoryEntries, ...documentEntries],
      };
    },
    createDocument: async (path, initialContent) => {
      if (!/\.(md|markdown)$/i.test(path)) {
        throw {
          code: "invalid_path",
          message: "New documents must use a .md or .markdown extension.",
        };
      }
      if (docs.has(path)) {
        throw {
          code: "io_error",
          message: `Cannot create document '${path}': File exists`,
        };
      }
      ensureParentDirectories(path);
      const fileName = path.split("/").pop() ?? "";
      const stem = fileName.replace(/\.(md|markdown)$/i, "");
      const title = (stem.length > 0 ? stem : "Untitled").replace(
        /[-_]/g,
        " ",
      );
      const created = buildView(path, initialContent ?? `# ${title}\n\n`, []);
      docs.set(path, created);
      return structuredClone(created);
    },
    createDirectory: async (path) => {
      if (path !== root && !path.startsWith(`${root}/`)) {
        throw {
          code: "invalid_path",
          message: `Directory is outside workspace: ${path}`,
        };
      }
      ensureParentDirectories(`${path}/placeholder.md`);
      if (path !== root) directories.add(path);
      return path;
    },
    renameDocument: async (from, to) => {
      const existing = docs.get(from);
      if (existing === undefined) {
        throw {
          code: "io_error",
          message: `Source path does not exist: ${from}`,
        };
      }
      if (docs.has(to) || directories.has(to)) {
        throw {
          code: "io_error",
          message: `Destination already exists: ${to}`,
        };
      }
      if (!/\.(md|markdown)$/i.test(to)) {
        throw {
          code: "invalid_path",
          message: "Renamed documents must use a .md or .markdown extension.",
        };
      }
      ensureParentDirectories(to);
      docs.delete(from);
      existing.path = to;
      docs.set(to, buildView(to, existing.body, existing.discussions));
      return to;
    },
    gitUserIdentity: async () => ({ name: "Elena Vance", email: "elena@acme.dev" }),
    gitRemotes: async () => ["origin"],
    gitRecentCommits: async () => commits,
    documentFingerprint: async (path) => {
      const doc = getDoc(path);
      return {
        path,
        content_token: doc.content_token,
        modified_ms: Date.now(),
        size: doc.raw_bytes,
      };
    },
    watchDocument: async () => {},
    onDocumentChanged: async () => () => {},
    pickWorkspaceFolder: async () => null,
    pickMarkdownFile: async () => null,
  };
}
