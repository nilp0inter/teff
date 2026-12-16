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

  const buildView = (
    path: string,
    body: string,
    discussions: DiscussionView[],
    revision = 1,
  ): DocumentView => {
    const token = fakeHash(path + body + JSON.stringify(discussions));
    const publicLines = discussions.map(
      (d) => `[^teff-${d.id.slice(0, 8)}]: ${d.summary}`,
    );
    return {
      path,
      content_token: token,
      revision,
      raw_bytes: encodeUtf8(body).length + 420 * discussions.length,
      body,
      public_markdown:
        publicLines.length > 0 ? `${body}\n${publicLines.join("\n")}\n` : body,
      valid: discussions.every((d) => d.health !== "bad"),
      has_stale: discussions.some((d) => !d.synced),
      ambiguous: false,
      structure_ok: true,
      outcome: "valid",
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

  const getDoc = (path: string): DocumentView => {
    const doc = docs.get(path);
    if (doc === undefined) {
      throw { code: "io_error", message: `Document not found: ${path}` };
    }
    return structuredClone(doc);
  };

  const saveDoc = (doc: DocumentView): DocumentView => {
    const updated = buildView(doc.path, doc.body, doc.discussions, doc.revision + 1);
    docs.set(doc.path, updated);
    return structuredClone(updated);
  };

  return {
    openDocument: async (path) => getDoc(path),
    reloadDocument: async (path) => getDoc(path),
    addComment: async (path, _expected, request) => {
      const doc = getDoc(path);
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
    reply: async (path, _expected, request) => {
      const doc = getDoc(path);
      const d = doc.discussions.find((item) => item.id === request.discussion_id);
      if (d) {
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
      }
      return saveDoc(doc);
    },
    reopen: async (path, _expected, request) => {
      const doc = getDoc(path);
      const d = doc.discussions.find((item) => item.id === request.discussion_id);
      if (d) {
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
      }
      return saveDoc(doc);
    },
    resolve: async (path, _expected, request) => {
      const doc = getDoc(path);
      const d = doc.discussions.find((item) => item.id === request.discussion_id);
      if (d) {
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
      }
      return saveDoc(doc);
    },
    suggest: async (path, _expected, request) => {
      const doc = getDoc(path);
      const d = doc.discussions.find((item) => item.id === request.discussion_id);
      if (d) {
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
      }
      return saveDoc(doc);
    },
    addSuggestion: async (path, _expected, request) => {
      const doc = getDoc(path);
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
    reattach: async (path, _expected, request) => {
      const doc = getDoc(path);
      const d = doc.discussions.find((item) => item.id === request.discussion_id);
      if (d) {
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
      }
      return saveDoc(doc);
    },
    decide: async (path, _expected, request) => {
      const doc = getDoc(path);
      const d = doc.discussions.find((item) => item.id === request.discussion_id);
      const p = d?.proposals.find((item) => item.version.id === request.version_id);
      if (d && p) {
        if (request.decision === "accept") {
          p.verdict = "accepted";
          if (!p.accept_contributors.includes(request.actor)) {
            p.accept_contributors.push(request.actor);
          }
          for (const other of d.proposals) {
            if (other.version.id !== p.version.id && other.verdict === "pending") {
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
      }
      return saveDoc(doc);
    },
    applyAccepted: async (path, _expected, request) => {
      const doc = getDoc(path);
      const d = doc.discussions.find((item) => item.id === request.discussion_id);
      const accepted = d?.proposals.find((p) => p.verdict === "accepted");
      if (d && accepted) {
        const bytes = encodeUtf8(doc.body);
        const start = d.anchor.marker_endpoint - d.anchor.byte_length;
        const end = d.anchor.marker_endpoint;
        const rep = encodeUtf8(accepted.version.effect);
        const nextBytes = new Uint8Array(start + rep.length + (bytes.length - end));
        nextBytes.set(bytes.slice(0, start), 0);
        nextBytes.set(rep, start);
        nextBytes.set(bytes.slice(end), start + rep.length);
        const delta = rep.length - (end - start);
        doc.body = decodeUtf8(nextBytes);
        const nextHash = fakeHash(accepted.version.effect);
        d.anchor = {
          marker_endpoint: start + rep.length,
          byte_length: rep.length,
          expected_sha1: nextHash,
        };
        d.actual_sha1 = nextHash;
        for (const other of doc.discussions) {
          if (other.id !== d.id && other.anchor.marker_endpoint > end) {
            other.anchor.marker_endpoint += delta;
          }
        }
      }
      return saveDoc(doc);
    },
    directEdit: async (path, _expected, request) => {
      const doc = getDoc(path);
      let bytes = encodeUtf8(doc.body);
      for (let i = request.edits.length - 1; i >= 0; i -= 1) {
        const edit = request.edits[i]!;
        const rep = Uint8Array.from(edit.replacement);
        const next = new Uint8Array(edit.start + rep.length + (bytes.length - edit.end));
        next.set(bytes.slice(0, edit.start), 0);
        next.set(rep, edit.start);
        next.set(bytes.slice(edit.end), edit.start + rep.length);
        const delta = rep.length - (edit.end - edit.start);
        for (const d of doc.discussions) {
          const dStart = d.anchor.marker_endpoint - d.anchor.byte_length;
          const dEnd = d.anchor.marker_endpoint;
          if (edit.end <= dStart) {
            d.anchor.marker_endpoint += delta;
          } else if (edit.start < dEnd && edit.end > dStart) {
            d.synced = false;
            d.health = "desync";
          }
        }
        bytes = next;
      }
      doc.body = decodeUtf8(bytes);
      return saveDoc(doc);
    },
    recoverDocument: async (path, _expected, request) => {
      const doc = getDoc(path);
      return {
        document: doc,
        receipt: {
          mode: request.mode,
          target: "demo",
          actor: request.actor,
          reason: request.reason,
          remaining_quarantine: doc.quarantine,
        },
      };
    },
    gitStatus: async (): Promise<GitStatusView> => ({
      on_main: true,
      branch: "main",
      commit: commits[0]!.sha,
      detached: false,
      clean: false,
      upstream: "origin/main",
      ahead: 1,
      behind: 0,
      entries: [
        {
          path: "docs/architecture.md",
          original_path: null,
          kind: "modified",
          index_status: null,
          worktree_status: "M",
        },
      ],
    }),
    gitRepoRoot: async () => root,
    gitCommitSigned: async (_repo, request) => ({
      commit: fakeHash(request.message + Date.now()),
      branch: "main",
      staged_paths: request.documents.map((d) => d.path),
      message: request.message,
    }),
    gitFetchMergeMain: async () => ({
      outcome: "up_to_date",
      commit: commits[0]!.sha,
      previous: commits[0]!.sha,
      target: commits[0]!.sha,
      conflicts: [],
    }),
    gitPushMain: async (_repo, request) => ({
      remote: request.remote,
      refspec: "refs/heads/main:refs/heads/main",
      status: "fast_forward",
      summary: "Pushed to origin/main",
    }),
    semanticMerge: async () => ({
      status: "up_to_date",
      ours: commits[0]!.sha,
      base: commits[0]!.sha,
      theirs: commits[0]!.sha,
      merge_commit: null,
      parents: [],
      documents: [],
      conflict_report: null,
    }),
    resolveSemanticConflicts: async () => ({
      status: "clean",
      ours: commits[0]!.sha,
      base: commits[0]!.sha,
      theirs: commits[0]!.sha,
      merge_commit: fakeHash("merged"),
      parents: [commits[0]!.sha, commits[1]!.sha],
      documents: [],
      conflict_report: null,
    }),
    defaultWorkspacePath: async () => root,
    listWorkspaceFiles: async (): Promise<WorkspaceListing> => ({
      root,
      name: "acme-docs",
      repo_root: root,
      entries: [
        {
          path: `${root}/docs`,
          relative_path: "docs",
          name: "docs",
          is_dir: true,
          open_discussions: 0,
          pending_suggestions: 0,
          has_desync: false,
          valid: true,
          ambiguous: false,
          modified_ms: Date.now(),
        },
        ...Array.from(docs.values()).map((doc) => ({
          path: doc.path,
          relative_path: doc.path.replace(`${root}/`, ""),
          name: doc.path.split("/").pop() ?? doc.path,
          is_dir: false,
          open_discussions: doc.discussions.filter((d) => d.thread_status !== "resolved").length,
          pending_suggestions: doc.discussions.reduce(
            (sum, d) => sum + d.proposals.filter((p) => p.verdict === "pending" && !p.superseded).length,
            0,
          ),
          has_desync: doc.has_stale,
          valid: doc.valid,
          ambiguous: doc.ambiguous,
          modified_ms: Date.now(),
        })),
      ],
    }),
    createDocument: async (path, initialContent) => {
      const created = buildView(path, initialContent ?? "# Untitled\n\n", []);
      docs.set(path, created);
      return structuredClone(created);
    },
    createDirectory: async (path) => path,
    renameDocument: async (from, to) => {
      const existing = docs.get(from);
      if (existing) {
        docs.delete(from);
        existing.path = to;
        docs.set(to, existing);
      }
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
