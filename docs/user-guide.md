# Teff user guide

## What Teff is

Teff is an offline, local-first review tool for Markdown documents. It adds
comments, suggestion versions, decisions, resolution state, and integrity
metadata to an ordinary Markdown file. All review data lives in that Markdown
file as Teff footnote markers and footnote definitions. Teff needs no server,
account, or network service.

The raw Markdown bytes are authoritative. Teff derives three views from them:

- **Body B** is the ordinary Markdown content after all Teff markers and whole
  Teff footnotes are removed. Ordinary Markdown and ordinary footnotes stay in
  body B. Teff does not normalize rendered Markdown.
- **Public view** is the Markdown with the hidden Teff metadata blocks removed,
  while the inline Teff markers and their human-readable footnote summaries
  remain. It is what a reader can see without machine metadata.
- **Raw document** is the exact file on disk. It contains body B, inline Teff
  markers, and the Teff footnote definitions at the document end.

Each independent discussion has one footnote, one unsigned SHA-1 Merkle root,
and its own history. Git provides commit history and commit signatures; Teff
embeds no signatures. A Git commit signature binds the committed snapshot, not
the individual review actions or their claimed actors.

## Requirements, build, and run

Teff builds from this repository. There is no separate package installation
step in the repository.

### Nix devshell

The flake devshell provides Rust, Cargo, Node.js, pnpm, Git, pkg-config, and
the Linux system libraries needed for the desktop app.

```sh
nix develop
```

The checked-in `flake.nix` is generated from `flake-file.nix`. Do not edit
`flake.nix` by hand. Regenerate it after changing the devshell definition with:

```sh
nix run .#write-flake
```

### Build the workspace, CLI, and MCP server

From the repository root inside the devshell:

```sh
cargo build --workspace
```

The read-only check binary is `teff` (from the `teff-cli` crate). Run it through
Cargo or directly from the build output:

```sh
cargo run -p teff-cli -- check [--strict] path/to/file.md
target/debug/teff check [--strict] path/to/file.md
```

The MCP server is `teff-mcp` (from the `teff-mcp` crate):

```sh
cargo run -p teff-mcp
```

It speaks the Model Context Protocol over standard input and standard output. It
opens no network port.

### Run and build the desktop app

Install frontend dependencies once from `crates/teff-desktop/ui`:

```sh
cd crates/teff-desktop/ui
pnpm install --frozen-lockfile
cd ..
```

From the Tauri crate root `crates/teff-desktop`, run the app in development:

```sh
ui/node_modules/.bin/tauri dev
```

Build the desktop bundle from the same directory:

```sh
ui/node_modules/.bin/tauri build
```

Tauri runs `pnpm dev` and `pnpm build` in `ui/` through `beforeDevCommand` and
`beforeBuildCommand` in `tauri.conf.json`. The desktop shell is Tauri with a
bundled ProseMirror and TypeScript editor.

## Open and edit a Markdown document

In the desktop app:

1. Enter the document path in the path field at the top and click **Open**, or
   press Enter. **Reload** re-reads the same path and observes external edits.
2. Enter an **Actor** label in the header. The actor is a caller-supplied
   attribution label, not an authenticated identity. It defaults to `local-user`
   when no saved value exists, and the desktop app stores the last value in
   browser local storage. Review actions that require an actor refuse an empty or
   whitespace-only label.
3. Select text in the editor. The **Review** sidebar shows the selection's byte
   range and preview under **Selection**.

Opening or reloading a document never writes the file. The header shows:

- **valid** or **invalid** for Teff integrity;
- **rev** followed by the document view's revision number;
- **token** followed by the shortened content token (the lowercase SHA-1 of the
  exact raw file bytes);
- **desync** when a stored selection target no longer matches its expected
  fragment digest;
- **read-only** when ambiguous Teff boundaries make the document uneditable.

The **Review** panel also shows document health badges, diagnostics, quarantine
information, and independent acceptance conflicts. When a document path is first
opened inside a Git repository, the **Git** panel fills in the repository root
and the document's repository-relative path automatically.

### Rendered mode, Source mode, and Public view

The editor surface has three tabs:

- **Rendered** edits body B as rendered CommonMark through ProseMirror. Use the
  formatting toolbar or shortcuts: Bold (`Mod-B`), Italic (`Mod-I`), inline code
  (Mod-\`), headings H1/H2, paragraph, bullet list, numbered list, code block,
  blockquote, and link/unlink. Rendered edits are converted to source-preserving
  UTF-8 byte edits against body B. If a rendered edit cannot be mapped safely to
  the Markdown source, Teff refuses it and shows: "This rendered edit cannot be
  mapped safely to the Markdown source. Use Source mode for byte-exact edits."
- **Source** edits body B as an exact single-text Markdown source block. Use
  Source mode for byte-exact edits, unusual Markdown, or anchors that cannot be
  resolved in the rendered view. The formatting toolbar is hidden in Source
  mode.
- **Public view** is a read-only view of `public_markdown`: markers, summaries,
  ordinary Markdown, and ordinary footnotes, with hidden Teff metadata omitted.
  It never writes bytes.

Both editing surfaces operate on body B. Teff markers, Teff footnotes, and
hidden metadata are managed by Teff's backend and are not editable text in the
editor. Use the Review panel to change review state, and edit the raw file
outside Teff only when you intend to change Markdown or Teff metadata directly.

Edits are saved through the shared service's direct-edit operation. Each change
reloads the file, checks the current content token, validates the result, and
writes atomically. If the service rejects an edit, the UI shows
`Edit rejected [code]: message` and restores the editor body to the last
confirmed body. Ordinary body edits are allowed, but an edit that changes a
discussion's selected bytes desynchronizes that discussion; metadata is never
rewritten to hide that change. Edits that overlap quarantined regions are
refused.

## Selection markers and footnotes as users see them

A selection is a UTF-8 fragment of body B, identified in a discussion anchor by
its byte length and SHA-1 digest. The absolute marker endpoint is captured when
body B is derived and is not part of the Merkle root.

When you add a comment or suggestion, Teff inserts a Teff footnote marker at the
end of the selection in the raw Markdown:

```markdown
Selected claim[^teff-0190a5e0-0000-7000-8000-0000000000a1].
```

At the document end, Teff stores one footnote definition per discussion. The
first line is the human-readable summary; hidden metadata follows in an indented
`<details>` block:

```markdown
[^teff-0190a5e0-0000-7000-8000-0000000000a1]: Comment by alice: Keep this wording.

    <details>
    <summary>Teff metadata</summary>
    <teff-review version="1" root="..."><teff-anchor ...></teff-anchor><teff-event ...></teff-event></teff-review>
    </details>
```

Users see the document in four ways:

- **Raw file or Public view**: the inline `[^teff-...]` marker sits after the
  selected fragment, and the footnote's first line shows the summary. The Public
  view omits the indented `<details>` metadata block; the raw file retains it.
  Definitions are kept sorted at the document end by discussion UUID.
- **Rendered editor**: body B is shown without Teff markers. A discussion's
  selected range is highlighted with a clickable pin `#N` at its end. A pending
  or decided suggestion range is highlighted, and a zero-length suggestion (for
  example an insertion) uses a `Δ` marker. Hover titles show the summary and
  status. If anchor text is ambiguous or unmapped in the rendered view, the
  discussion is flagged **unresolved in rendered view** and cannot be selected
  there; use **Source** mode or reattach it.
- **Source editor**: body B appears as exact Markdown source, without Teff
  markers or Teff footnotes. Anchors map directly to UTF-8 byte ranges.
- **Review panel**: each discussion card shows its `#N` summary, thread status
  (`open`, `resolved`, `reopened`), health (`clean`, `desync`, `bad`), optional
  `desynced` and `quarantined` badges, occurrence ID, anchor byte range,
  expected fragment preview, stored and computed root, marker and definition
  raw spans, events, proposals, and action controls. **Select range** selects the
  anchor in the editor. Clicking a pin or a discussion title selects the
  discussion card and highlights it.

The summary line is generated from the latest event and is not edited directly.
Typical summaries are:

- `Comment by <actor>: <text>`
- `Reply by <actor>: <text>`
- `Suggestion by <actor>: <reason or replacement>`
- `Accepted by <actor>`, `Rejected by <actor>`, or `Withdrawn by <actor>`
- `Resolved by <actor>`
- `Reattached by <actor>: <reason>`
- `Recovered by <actor>: <reason>`

## Comments, replies, resolution, and reopening

### Add a comment thread

1. Select body text in the editor.
2. In the **Selection** card, open **Add comment on selection**.
3. Write the comment and click **Add comment**.

Teff creates one discussion footnote. Body B is unchanged; the raw file gains
the marker, the footnote definition, and the new event. The discussion starts
`open`, and its marker and summary appear in the Public view. The comment becomes
the first `comment` event in the thread history.

### Reply

Open a discussion card's **Reply** section, write a reply, and click **Send
reply**. Teff appends a `reply` event to that discussion, updates its summary and
root, and leaves other discussions' bytes, records, and roots unchanged. A reply
is allowed even when the target is desynchronized; desync blocks applying a
suggestion, not reading, replying, resolving, or recording a decision.

### Resolve

Click **Resolve** on an open or reopened discussion. Teff records a `resolve`
event carrying the reply event IDs already seen by the resolver. The marker and
full history remain; nothing is deleted. Resolved discussions are still valid
for commits and checks. Open threads and unresolved status never fail
`teff check`.

### Reopen

When a thread is resolved, the card offers **Reopen with reply**. Write a
follow-up and click **Reopen with reply**. The reply is added as a normal thread
event and the thread status becomes `reopened`.

Resolution is based on the replies the resolver had seen. If a concurrent or
merged history contains a same-thread reply that the resolver did not see, the
thread reopens when the histories are combined, while the original resolution
and all replies remain visible. A reply on a different discussion, even one
sharing the same occurrence, does not reopen a resolved thread. The history
disclosure **History (N)** lists events; clicking a card header selects the
discussion.

## Suggestions, decisions, supersession, and reattachment

### Create a suggestion

1. Select a body range.
2. Open **Create suggestion on selection**.
3. Enter the replacement Markdown (empty means delete the selection), an optional
   reason, and an optional comment.
4. Click **Create suggestion**.

The new discussion has a pending proposal version at the current document
revision. Body B is unchanged until the effect is applied. The proposal records
its own immutable anchor snapshot (byte length and SHA-1 digest), not the live
discussion anchor. The proposal card shows its verdict badge (`pending`,
`accepted`, `rejected`, `withdrawn`, or `opposed`), version number and ID, anchor
byte range, replacement preview, and accepting contributors when present.

### Add a proposal revision

In an existing discussion, open **Suggest revision**, enter a replacement and
optional reason, and click **Add proposal revision**. This adds a new distinct
proposal version. A new version does not inherit decisions from earlier
versions; all pending alternatives remain visible as separate proposals. A
suggestion revision requires a clean, synchronized target.

### Accept, reject, or withdraw an exact version

Each proposal card has **Accept**, **Reject**, and **Withdraw** buttons. The
decision is recorded for the exact proposal version shown on that card. A
decision for one version never transfers to another revision, and a later
revision cannot be authorized by a decision on an earlier version.

The desktop app sends the other proposal version IDs in the same discussion as
`seen_versions`. Supersession is derived from history, not recorded as a
rejection:

- If an acceptance saw an undecided pending alternative at the same occurrence
  with a different effect, that pending alternative is displayed with a
  `superseded` badge. It is not a `rejected` decision, and no rejecting actor is
  attributed.
- Identical same-target, same-effect acceptances apply once and keep all
  contributing actor labels under `accepted by: ...`.
- If independent histories contain incompatible acceptances for one occurrence,
  the document shows **Independent acceptance conflicts** and each discussion
  shows **Acceptance conflict** with the competing effects and contributors.
  No arrival order, commit time, or merge order selects a winner. Applying is
  refused until the conflict is resolved outside that automatic path.
- Contradictory decisions (for example accept and reject) on the same proposal
  version produce the verdict `opposed`. This is an unsettled policy case: Teff
  selects no winner and refuses to apply it.

### Apply the accepted effect

When a discussion has at least one accepted proposal, the discussion card shows
**Apply accepted effect**. This is a separate step from recording the decision.
Application succeeds only when:

- the discussion has one sole accepted effect for its occurrence and no
  independent acceptance conflict or opposed verdict;
- the target is synchronized (the selected bytes still match the stored
  fragment digest);
- the discussion's metadata health is `clean` (not corrupt);
- the document is not ambiguous;
- the target byte range does not contain another discussion marker or overlap a
  quarantined region;
- the application does not partially overlap or nest another discussion in an
  unsettled way.

Applying replaces the selected body range with the accepted replacement, updates
the discussion's anchor to the new fragment, recomputes its root, and shifts
marker endpoints after the edit. Only the affected discussion's record and root
change; other discussions remain independent. If the target changed externally,
application is refused and the discussion shows **Target desynchronized**.
Recording a decision on a stale or changed target does not authorize applying
the old version to the new bytes.

### Reattach a desynchronized discussion

An external edit inside a discussion's selected fragment keeps the metadata
intact but desynchronizes the anchor (`health: desync`, `synced: false`). The
discussion remains readable; replies, resolutions, and decision recording are
allowed, but creating a new proposal revision requires a synchronized target and
applying is refused.

To move the discussion to the current bytes:

1. Select the new body range in the editor.
2. Open **Reattach to selection**.
3. Enter an explicit **Reason**.
4. Click **Reattach to selection**.

Reattachment gives the discussion a new occurrence ID and anchor computed from
the new selection, appends a `reattach` event with actor and reason, and updates
the discussion root and definition. Prior proposal versions remain in history,
but their target snapshots are tied to the previous occurrence; create a fresh
proposal version for the new target and decide it there. Reattachment does not
remove history.

## Desync, corruption, and ambiguous boundaries

| State | UI indication | Reading and replies | Apply and writes | Commit | `teff check` |
|---|---|---|---|---|---|
| Clean, synchronized | `valid`, `clean` | Allowed | Allowed | Allowed | Exit 0 both modes |
| Desynchronized target | `valid`, `desync` badge, `health: desync`, **Target desynchronized** | Reading, replies, resolve allowed | Apply and new proposal revisions refused until reattach | Allowed | Exit 0 default with warning; exit 1 with `--strict` |
| Corrupt metadata (for example bad Merkle root or malformed XML) | `invalid`, `health: bad`, quarantine warning, **Corrupt or quarantined discussion metadata** | Reading allowed; edits to the corrupt target refused | Refused for the corrupt target; unrelated clean discussions can still be edited if bytes outside quarantine are untouched | Blocked until explicit recovery | Exit 1 both modes |
| Ambiguous boundaries or invalid UTF-8 | `invalid`, `read-only`, `ambiguous` | Reading allowed; all ordinary writes disabled | All document writes refused | Refused | Exit 1 both modes |

Desync is not corruption: Teff preserves the stored expectation and blocks
application to the changed target. Corruption means the bytes or metadata fail
validation; Teff preserves the corrupt bytes and records them as quarantine.
Ambiguous boundaries make the whole document read-only because Teff cannot
safely isolate Teff regions. External edits never repair metadata silently.

## Semantic merge and explicit conflict choices

The **Git** panel's **Fetch and semantically merge main** performs a three-way
semantic merge of the listed documents between your `main` and remote `main`.
The merge uses the Git merge base, the body B three-way diff, and per-discussion
record merging.

- A clean divergent merge writes the merged documents, stages them, and creates
  one signed merge commit with your commit and the fetched remote commit as
  parents. Up-to-date or fast-forward results create no new merge commit.
- If body hunks or discussion records conflict, the repository is left clean and
  unchanged, and **Semantic conflicts** lists **Body hunk** entries and
  **Discussion** groups. For every hunk and discussion you must choose one of
  **Base**, **Ours**, **Theirs**, or **Delete** (**Delete hunk** for body
  hunks). **Resolve all conflicts and complete merge** stays disabled until every
  reported conflict across all merged documents has a choice. **Clear conflict
  choices** discards the choices.
- Resolution requires the conflict report's remote target SHA (`expected_theirs`)
  to still match after re-fetching. A moved remote main is refused with
  `stale_remote_head`, leaving the repository unchanged. Incomplete plans,
  unavailable choices (for example base when the discussion did not exist in
  base), invalid merged documents, or signing failures abort the merge and
  restore the pre-merge state.

The desktop UI uses the semantic merge path. The separate Git fetch-and-merge
operation in the service and MCP server runs plain Git merge and can leave
ordinary Git merge conflicts and a merge in progress; see
[Git workflow](git-workflow.md).

Incompatible offline acceptances are not necessarily a semantic conflict: the
merge can complete cleanly while recording an **Acceptance conflict** in the
document. Both effects and their contributors remain, and applying is refused.
See [Merge semantics](merge-semantics.md) for all conflict kinds and resolution
rules.

## Git workflow and signing

Teff's commit, fetch/merge, semantic merge, and push operations require the
current branch to be `main`. They refuse a feature branch or detached HEAD.
Commit and merge operations pass `-S` to Git; signing keys, identity, trust, and
signature policy are configured in Git outside Teff. Teff embeds no signatures
in Markdown metadata and does not verify review authorship.

The desktop **Git** panel provides **Repository root path**, **Remote**,
**Refresh status**, **Commit signed**, **Fetch and semantically merge main**,
and **Push main**. Teff stages only the listed repository-relative document
paths and checks each document's current content token and validity before a
commit. See [Git workflow](git-workflow.md) for command equivalents, guards,
signing setup, and failure behavior.

## Recovery

Recovery never runs automatically and has no default mode. When a document
shows quarantine or invalid metadata, the **Review** panel shows **Document
recovery**. Choose one explicit mode, its target commit or discussion, a
non-empty **Recovery actor**, and a non-empty **Recovery reason**, then click
**Recover document**. The resulting **Recovery receipt** records the mode,
target, actor, reason, and remaining quarantine. See [Recovery](recovery.md) for
each mode's preconditions and refusals.

## CI check

The CLI is read-only and validates one or more local files offline using the
same core checks as the editor and MCP server. It never writes, repairs, signs,
or commits.

```sh
cargo run -p teff-cli -- check --strict path/to/file.md
cargo run -p teff-cli -- check docs/*.md
```

Exit statuses:

- `0`: every input passed. Open threads, pending suggestions, empty documents,
  and plain Markdown without Teff data pass in both modes. Desynchronized
  selections produce warnings and pass by default.
- `1`: invalid Teff metadata, ambiguous or broken marker association, orphaned
  or duplicate markers, malformed XML, or a Merkle mismatch. With `--strict`,
  desynchronized selections also fail.
- `2`: invalid invocation, no input paths, or any input file could not be read.
  A read error dominates invalid metadata and yields exit 2. Every readable input
  is still checked and reported.

Each input produces a line `<path>: ok`, `<path>: invalid`, or `<path>:
unreadable`. Diagnostics follow as:

```text
<path>: bytes <start>..<end>: <severity> [<Kind>]: <message> (discussion <uuid>)
```

The byte span is omitted when unknown and the discussion suffix is omitted when
no discussion is identifiable. Read failures appear as
`<path>: error [ReadError]: <message>`. Status aggregation depends only on the
inputs, not their order; file order in the report follows the supplied paths.
With `--strict`, a desynchronized, otherwise valid file is reported as
`invalid` while its `DesynchronizedTarget` diagnostic remains a warning.
See [CLI reference](cli.md) and [CI checks](ci.md).

## MCP server and shared operations

The MCP server exposes the same validated service operations over stdio. Tool
names in this tree are:

`check`, `open`, `reload`, `add_comment`, `add_suggestion`, `reply`,
`suggest_revision`, `reattach`, `decide`, `resolve`, `reopen`, `apply_accepted`,
`direct_edit`, `recover_document`, `git_status`, `git_commit_signed`,
`git_fetch_merge`, `git_push`, `semantic_merge`, and
`resolve_semantic_conflicts`.

Document mutations require the latest `content_token` and an attribution
`actor`. Git mutations require an `expected_head` guard. Recovery requires an
explicit `mode` and non-empty actor/reason. Successful calls return structured
content; failures return an error envelope with `code`, `message`, and optional
`details`. Paths must be absolute normalized paths for document tools, and
normalized repository-relative paths for document tokens and conflict plans.
The MCP server is transport-only over stdio and requires no agent identity or
separate human approval step. See [MCP reference](mcp.md) for schemas and
validation rules.

The desktop app, MCP server, and CLI all call the shared `teff-service` layer.
Editor and MCP review operations use the same validation and domain operations,
so the same document, actor, and review action produce the same domain result
and refusals through either channel. The CLI exposes only the read-only check.

## Known limits and unsettled policies

- **No publication cleanup.** Removing resolved discussions for publication is
  not implemented. The core returns a typed refusal for cleanup versus a
  concurrent reply.
- **Opposed verdicts.** Accept, reject, or withdraw decisions on one exact
  version are an explicit opposed verdict with no automatic winner and no
  application.
- **Partial overlap.** Applying a suggestion across partially overlapping or
  nested selections is refused. Both discussions are preserved; the overlap
  ownership policy is unsettled.
- **Whole pair deletion cannot be detected current-file-only.** A current-file
  check cannot prove that nobody removed an entire Teff marker and footnote
  pair. Use a trusted earlier Git snapshot or history to compare.
- **SHA-1 limits.** SHA-1 is used for fragment digests and per-discussion
  Merkle roots. SHA-1 is not collision-resistant against a determined attacker,
  and any writer can recompute an unkeyed discussion root.
- **No per-action signatures or authenticated actors.** Teff embeds no
  signatures. Git signatures bind commit snapshots, not individual reviews, and
  do not prove that a review author used Teff. Actor values are caller-supplied
  attribution labels.
- **Git signing and remote policy are external.** Key trust, branch protection,
  authorization, and signature verification remain Git/remote responsibilities.
- **Rendered editing coverage.** Rendered ProseMirror editing maps changes back
  to exact Markdown source and refuses edits it cannot map safely. Source mode
  is the byte-exact fallback.
- **Diagnostic presentation.** Status and exit codes are the stable contract;
  exact diagnostic ordering, path aliasing, and text presentation in reports
  should not be treated as a parsing API.
- **Offline only.** The MCP server uses stdio and opens no network port. There
  is no Teff server or remote storage.
