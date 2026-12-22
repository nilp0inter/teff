#!/usr/bin/env node
// Engine parity harness. Runs the same fixture sequence as the ignored Rust
// test `crates/teff-service/tests/wire_parity.rs` against the WASM engine and
// compares the two JSON dumps.
//
// Usage:
//   cargo test -p teff-service --test wire_parity -- --ignored  # with TEFF_PARITY_OUT set
//   wasm-bindgen --target nodejs --out-dir <dir> target/wasm32-unknown-unknown/release/teff_wasm.wasm
//   node crates/teff-wasm/scripts/node-parity.mjs --bindings <dir> --native <dump.json>
//
// Exits 0 when the dumps are deep-equal after UUID normalization.

import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

function argument(name) {
  const index = process.argv.indexOf(name);
  if (index === -1 || index + 1 >= process.argv.length) {
    console.error(`missing ${name} argument`);
    process.exit(2);
  }
  return process.argv[index + 1];
}

const bindingsDir = argument("--bindings");
const nativePath = argument("--native");
const engine = await import(`${bindingsDir}/teff_wasm.js`);

const sha1 = (bytes) => createHash("sha1").update(bytes).digest("hex");

// Event identifiers embed UUID v7 millisecond timestamps and are sorted by
// full id. Each event-producing operation gets its own millisecond bucket so
// id order equals creation order in every run, matching the native dump.
function tick() {
  const end = Date.now() + 3;
  while (Date.now() < end) {
    // busy wait: keeps ordering identical to the native fixture
  }
}
const bytes = (text) => new TextEncoder().encode(text);
const toArray = (value) => (value instanceof Uint8Array ? Array.from(value) : value);

// serde-wasm-bindgen renders absent options as undefined; JSON dumps use null.
function absentToNull(value) {
  if (Array.isArray(value)) return value.map(absentToNull);
  if (value && typeof value === "object") {
    const out = {};
    for (const [key, item] of Object.entries(value)) out[key] = absentToNull(item);
    return out;
  }
  return value === undefined ? null : value;
}

const uuidPattern = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi;
const compare = (left, right) => (left < right ? -1 : left > right ? 1 : 0);

// Maximal runs of exactly 40 lowercase hex characters are content digests
// (tokens, anchor and root digests) computed over text that embeds run-local
// UUIDs. Runs of other lengths, including encoded byte payloads, stay intact.
const maskDigestRuns = (text) =>
  text.replace(/[0-9a-f]+/g, (run) => (run.length === 40 ? "sha1-stable" : run));

// Raw bytes embed run-local UUIDs and digests. UUIDs are fixed-length ASCII,
// so masking before hex-encoding keeps all offsets consistent. The native
// dump applies the identical two masks before encoding.
function stableHex(value) {
  const text = Buffer.from(value).toString("latin1");
  const normalized = maskDigestRuns(text.replace(uuidPattern, "uuid-stable"));
  return Buffer.from(normalized, "latin1").toString("hex");
}

// Event and proposal ordering follows per-run identifiers, so those arrays
// are sorted by content-derived tuple keys (same keys the native dump uses).
function normalize(value) {
  if (Array.isArray(value)) return value.map(normalize);
  if (value && typeof value === "object") {
    const out = {};
    for (const [key, item] of Object.entries(value)) {
      if (key === "bytes" || key === "merged") {
        out[key] = item === null || item === undefined ? null : stableHex(item);
      } else {
        out[key] = normalize(item);
      }
    }
    if (Array.isArray(out.events)) {
      const key = (e) => [e.kind ?? "", e.actor ?? "", e.text ?? ""];
      out.events = out.events.slice().sort((a, b) => {
        const ka = key(a);
        const kb = key(b);
        return compare(ka[0], kb[0]) || compare(ka[1], kb[1]) || compare(ka[2], kb[2]);
      });
    }
    if (Array.isArray(out.proposals)) {
      const key = (p) => [
        p.version?.effect ?? "",
        p.version?.occurrence ?? "",
        String(p.version?.revision ?? ""),
      ];
      out.proposals = out.proposals.slice().sort((a, b) => {
        const ka = key(a);
        const kb = key(b);
        return compare(ka[0], kb[0]) || compare(ka[1], kb[1]) || compare(ka[2], kb[2]);
      });
    }
    for (const key of ["seen_versions", "seen_replies", "accept_contributors"]) {
      if (Array.isArray(out[key])) {
        out[key] = out[key].map((item) => (typeof item === "string" ? item.replace(uuidPattern, "uuid-stable") : item));
        out[key].sort();
      }
    }
    return out;
  }
  return value === undefined ? null : value;
}

function expectError(run) {
  try {
    run();
    return "ok";
  } catch (error) {
    if (error && typeof error === "object" && typeof error.code === "string") {
      return error.code;
    }
    return `unexpected:${String(error)}`;
  }
}

const fixtures = [];
const plain = bytes("# Title\n\nShared paragraph text here.\n");
const unicode = bytes("Ünïcödé 🌍 wörld\n");
const malformed = new Uint8Array([
  ...bytes("Not markdown 🌍"),
  0x00,
  0xff,
  ...bytes(" end\n"),
]);

for (const [name, raw] of [
  ["plain", plain],
  ["unicode", unicode],
  ["malformed", malformed],
]) {
  fixtures.push({
    case: `view-${name}`,
    view: engine.document_view("docs/file one.md", raw),
    check: engine.check("docs/file one.md", raw, true),
  });
  fixtures.push({
    case: `validate-${name}`,
    code: expectError(() => engine.validate_for_commit("docs/file one.md", raw, sha1(raw))),
  });
  fixtures.push({
    case: `validate-wrong-token-${name}`,
    code: expectError(() =>
      engine.validate_for_commit("docs/file one.md", raw, sha1(bytes("other"))),
    ),
  });
}

const base = bytes("Hello world\nSecond line\n");
tick();
const commented = engine.prepare("doc.md", base, sha1(base), "add_comment", {
  actor: "alice",
  start: 6,
  end: 11,
  text: "first\nnew <tag> & more",
});
fixtures.push({
  case: "add-comment",
  bytes: commented.bytes,
  preview: commented.preview,
  view: commented.view,
});
const discussionId = commented.view.discussions[0].id;
const eventId = commented.view.discussions[0].events[0].id;
const commentedToken = sha1(commented.bytes);

tick();
const reply = engine.prepare("doc.md", commented.bytes, commentedToken, "reply", {
  actor: "bob",
  discussion_id: discussionId,
  body: "agreed ✓",
});
fixtures.push({ case: "reply", bytes: reply.bytes, view: reply.view });
const replyToken = sha1(reply.bytes);

const reviewStep = {
  kind: "react",
  discussion_id: discussionId,
  event_id: eventId,
  value: "👍",
};
tick();
const preview = engine.prepare("doc.md", reply.bytes, replyToken, "review", {
  actor: "carol",
  steps: [reviewStep],
  preview: true,
});
fixtures.push({
  case: "review-preview",
  bytes: preview.bytes,
  preview: preview.preview,
});

tick();
const applied = engine.prepare("doc.md", reply.bytes, replyToken, "review", {
  actor: "carol",
  steps: [reviewStep],
  preview: false,
});
fixtures.push({
  case: "review-apply",
  bytes: applied.bytes,
  preview: applied.preview,
  view: applied.view,
});
const appliedToken = sha1(applied.bytes);

tick();
const edit = engine.prepare("doc.md", applied.bytes, appliedToken, "desktop_direct_edit", {
  edits: [{ start: 0, end: 0, replacement: Array.from(bytes("Ünïcödé ")) }],
});
fixtures.push({ case: "desktop-edit", bytes: edit.bytes, view: edit.view });

fixtures.push({
  case: "desktop-edit-stale",
  code: expectError(() =>
    engine.prepare("doc.md", applied.bytes, sha1(bytes("wrong")), "desktop_direct_edit", {
      edits: [{ start: 0, end: 0, replacement: [0x78] }],
    }),
  ),
});

const restoreRequest = {
  actor: "alice",
  reason: "restore",
  mode: { mode: "restore_from_commit", commit: "deadbeef" },
};
let restoreFixture;
try {
  const restored = engine.recover("doc.md", edit.bytes, sha1(edit.bytes), restoreRequest, plain);
  restoreFixture = {
    case: "recover-restore",
    code: "ok",
    bytes: restored.bytes,
    receipt: restored.receipt,
  };
} catch (failure) {
  restoreFixture = {
    case: "recover-restore",
    code: expectError(() => {
      throw failure;
    }),
    bytes: null,
    receipt: null,
  };
}
fixtures.push(restoreFixture);
fixtures.push({
  case: "recover-missing-restore",
  code: expectError(() =>
    engine.recover(
      "doc.md",
      edit.bytes,
      sha1(edit.bytes),
      {
        actor: "alice",
        reason: "restore",
        mode: { mode: "restore_from_commit", commit: "deadbeef" },
      },
      undefined,
    ),
  ),
});
fixtures.push({
  case: "recover-blank-actor",
  code: expectError(() =>
    engine.recover(
      "doc.md",
      edit.bytes,
      sha1(edit.bytes),
      {
        actor: " ",
        reason: "restore",
        mode: { mode: "accept_current_bytes", discussion_id: "d" },
      },
      undefined,
    ),
  ),
});

const ours = bytes("# Title\n\nOurs paragraph rewritten differently.\n");
const theirs = bytes("# Title\n\nTheir paragraph reworded entirely.\n");
const clean = engine.semantic_merge("doc.md", plain, ours, plain);
fixtures.push({ case: "merge-clean", view: clean });
const conflicted = engine.semantic_merge("doc.md", plain, ours, theirs);
fixtures.push({ case: "merge-conflict", view: conflicted });

const report = conflicted.conflict_report;
const plan = {
  body: (report.body ?? []).map((_, index) => ({ index, choice: "ours" })),
  discussions: (report.definitions ?? []).map((conflict) => ({
    discussion_id: conflict.discussion_id,
    choice: "ours",
  })),
};
const resolved = engine.resolve_semantic_conflicts("doc.md", plain, ours, theirs, plan);
fixtures.push({ case: "resolve-plan", bytes: resolved });
fixtures.push({
  case: "resolve-empty-plan",
  code: expectError(() =>
    engine.resolve_semantic_conflicts("doc.md", plain, ours, theirs, {
      body: [],
      discussions: [],
    }),
  ),
});

const stabilizeText = (text) => maskDigestRuns(text.replace(uuidPattern, "uuid-stable"));
const oursDump = stabilizeText(JSON.stringify(normalize(fixtures)));
const nativeDump = stabilizeText(readFileSync(nativePath, "utf8"));

try {
  assert.deepStrictEqual(JSON.parse(oursDump), JSON.parse(nativeDump));
} catch (failure) {
  console.error("parity mismatch between native service and WASM engine");
  console.error(String(failure).slice(0, 4000));
  process.exit(1);
}
console.log(`engine parity ok: ${fixtures.length} fixtures match`);
