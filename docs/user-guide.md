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
- **Rendered editor**: Teff shows your document with highlights for comments and proposed edits.
  For a comment on Markdown punctuation, Teff marks its position in the rendered document.
- **Source editor**: Teff shows the exact Markdown text without the review footnotes.
- **Comment history**: Click the comment icon or press `Ctrl+Alt+Shift+A`.
  Search by author or text. Select **For you** to find conversations that involve you.

Use **Expanded** for cards beside the text, **Minimized** for highlights only, or **Hidden** for an unmarked document.
To see the integrity details, click the status at the bottom of the document.

## Comments, replies, resolution, and reopening

### Add a comment thread

1. Select text or put the cursor where you want the comment.
2. Press `Ctrl+Alt+M` or click **Add comment** on the toolbar.
3. Type your comment.
4. Press `Ctrl+Enter` or click **Comment**.

Teff adds a discussion footnote. The body text stays the same.

### Reply

1. Click the comment or suggestion card.
2. Type your reply. For a new line in any comment, press `Enter`.
3. Press `Ctrl+Enter` or click the send button.

To leave a reply unfinished, press `Esc`. The card keeps your draft while you review this file.
With the card in focus, press `J` or `K` for the next or previous card.
Press `R` to reply or `U` to return to the document.

### Notify a reviewer

Type `@` and the reviewer's full display name. You can also assign a message to a reviewer.
The notification bell shows unread activity for the current file and review name.
Other reviewers receive the changes through Git sync, not email.

You can react to a message, or edit and delete your own messages.
Teff keeps earlier text in the file history. Deletion does not erase confidential information from the file or Git.
The review name identifies the author in the interface. It does not authenticate the author.

### Resolve

Click **Resolve discussion** on a comment, or press `E` with its card in focus.
Teff keeps the discussion history and removes the highlight.
For a suggestion, first accept or reject the change.

### Reopen

1. In **Comment history**, select **Resolved**.
2. Click **Reopen discussion** or send a reply.

Teff shows the thread under **Open**. A new reply from a merge also reopens the thread
if the reviewer did not see that reply before resolution. Replies on other threads do not affect it.

## Suggest and review changes

1. Select text and click **Suggest**. For an insertion, switch to **Suggesting** at the cursor.
2. Type in the document or press `Delete` to suggest a deletion.
3. To comment on the suggestion, press `Ctrl+Alt+M`.

Teff saves suggestions automatically. To change your suggestion, click its inserted text and type.
Use `Ctrl+Z` to undo a change or `Ctrl+Shift+Z` to redo it.
To change the document directly, switch to **Editing**.

### Review a suggestion

Click **Accept** to apply the change or **Reject** to keep the original text.
If the edit is unsafe, Teff does not record an acceptance.
If a passage has alternatives, review them one at a time in the document.
An acceptance replaces the other known alternatives. It does not record rejections for them.
If reviewers accepted incompatible edits independently, Teff does not choose a winner.

### Review all suggestions

1. Click **Preview & accept all** or **Reject all**.
2. Read the document preview.
3. Click **Accept all** or **Reject all** to confirm. To leave the file unchanged, click **Back**.

If a passage has competing alternatives, choose the change for that passage before you accept all suggestions.
If the file changed after the preview, open a new preview.

### Move a comment

Teff tracks the quoted passage during ordinary edits.
If an external edit changes the passage, the conversation stays available.
Use the card to move the comment. Select the new text and click **Move here**.
Old suggestions do not apply to a new passage. Suggest a new change there.

## Desync, corruption, and ambiguous boundaries

| State | UI indication | Reading and replies | Apply and writes | Commit | `teff check` |
|---|---|---|---|---|---|
| Clean, synchronized | `valid`, `clean` | Allowed | Allowed | Allowed | Exit 0 both modes |
| Desynchronized target | **Text changed** | Reading, replies, resolve allowed | Move the comment before you suggest another change | Allowed | Exit 0 default with warning, exit 1 with `--strict` |
| Corrupt metadata (for example bad Merkle root or malformed XML) | Document repair notice | Use the document inspector for details | Teff protects damaged data and permits unrelated edits outside the affected area | Blocked until explicit recovery | Exit 1 both modes |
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
