// In-memory browser-preview backend used only when running outside Tauri
// (e.g. `pnpm dev` in a standalone browser). Real desktop execution always
// uses `createTauriBackend()`.

import type { TeffBackend } from "./backend";
import type {
  DiscussionView,
  DocumentView,
  GitCommitSummary,
  GitStatusView,
  ProposalView,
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

function makeUuid(seed: number): string {
  return `0190a5e0-0000-7000-8000-${seed.toString(16).padStart(12, "0")}`;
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

export function createDemoBackend(): TeffBackend {
  let idCounter = 100;
  const nextId = () => makeUuid(++idCounter);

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

  return {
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
      if (request.end === request.start) {
        throw {
          code: "invalid_input",
          message: "comment range must not be empty",
        };
      }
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
      d.summary = `Reply by ${request.actor}: ${request.body}`;
      return saveDoc(doc);
    },
    reopen: async (path, expected, request) => {
      const doc = getDoc(path, expected);
      const d = requireDiscussion(doc, request.discussion_id);
      if (request.actor.trim().length === 0 || request.body.trim().length === 0) {
        throw {
          code: "invalid_input",
          message: "reopen requires non-empty actor and body",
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
      return saveDoc(doc);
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
      const adjustEndpoint = (original: number): number => {
        let deltaBefore = 0;
        for (const edit of ordered) {
          const editDelta =
            edit.replacement.length - (edit.end - edit.start);
          if (edit.end <= original) {
            deltaBefore += editDelta;
          } else if (edit.start < original && original < edit.end) {
            return Math.max(
              0,
              edit.start + deltaBefore + edit.replacement.length,
            );
          } else if (edit.start >= original) {
            break;
          }
        }
        return Math.max(0, original + deltaBefore);
      };
      for (const discussion of doc.discussions) {
        discussion.anchor = {
          ...discussion.anchor,
          marker_endpoint: adjustEndpoint(discussion.anchor.marker_endpoint),
        };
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
