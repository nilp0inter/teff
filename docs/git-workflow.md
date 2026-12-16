# Git workflow

Teff runs local Git operations through the system `git` command. It does not
link a Git library. Git identity, signing keys, credential helpers, remote
authorization, branch protection, and signature verification remain external
Git and hosting policy.

## Main-only rule

Teff's Git write operations (commit, fetch/merge, semantic merge, and push)
require the current branch to be `main`. A feature branch or detached HEAD is
refused with a `git_error` (`current branch is <name>; Teff writes require main`
or `HEAD is detached ...; main is required`). The desktop **Git** panel warns
when the repository is not on `main`.

Document editing itself is not branch-guarded: you can open and edit a Teff
document on any branch. The main-only check applies when Teff stages and commits,
merges, or pushes through its Git operations. Remote policy and branch
protection still apply server-side after a push.

## Signing configuration expectations

Teff asks Git to sign commits and merge commits explicitly with `-S`:

- commit: `git commit -S -m <message>`
- plain fetch/merge: `git merge --no-edit -S --no-autostash -- <tracking ref>`
- semantic merge completion: `git commit --no-edit -S`

Configure signing in Git before using **Commit signed** or a semantic merge that
must create a merge commit. Teff does not create, store, or manage keys, and it
never changes `gpg.format`, `user.signingkey`, trust stores, or allowed-signers
files. If Git cannot sign, the operation fails with `git_error` and no commit is
created; a signing failure during semantic conflict resolution aborts the merge
and restores the pre-merge working tree and HEAD.

An SSH-signing configuration matching the test setup looks like this inside each
clone:

```sh
git config user.name "Your Name"
git config user.email "you@example.com"
git config gpg.format ssh
git config user.signingkey /path/to/id_ed25519
git config gpg.ssh.allowedSignersFile /path/to/allowed_signers
```

OpenPGP signing works through Git's GPG configuration (`user.signingkey` and the
GPG trust/keyring setup); Teff simply invokes Git with `-S`. Teff does not
require `commit.gpgSign=true` because it passes `-S` explicitly, though setting
`false` is harmless and appears in the test fixtures.

Signatures are Git commit signatures, not Teff metadata:

- Teff embeds no standalone signatures in the Markdown file.
- A Git signature binds a committed snapshot. It does not prove who authored an
  individual review event, whether that actor used Teff, or that metadata is
  valid.
- A Git signature cannot make corrupt or invalid Teff metadata valid.
- `teff check` and Teff's document validation do not verify Git signatures.
- Actor values in review events and recovery receipts are caller-supplied
  attribution labels, not authenticated identities.

## Desktop Git panel

Open the **Git** sidebar tab. The panel has:

- **Repository**: **Repository root path**, **Remote** (defaults to `origin`),
  and **Refresh status**. Status shows `main` or the current branch/detached
  state, `clean` or `dirty`, ahead/behind counts when an upstream exists,
  `HEAD`, upstream, branch, and pending status entries. Invalid repository paths
  show the backend error code and message.
- **Signed commit and documents**: **Document paths (one per line, relative to
  repository root; used for commit and semantic merge)**, **Message**, and
  **Commit signed**. Paths must be normalized repository-relative document
  paths. The panel auto-fills the repository root and relative path when a
  document is opened.
- **Fetch, merge, and push**: **Fetch and semantically merge main** and **Push
  main**. Semantic merge uses the document paths listed above and one signed
  merge commit; conflicts require explicit choices in the panel.
- **Semantic conflicts** (when a merge reports conflicts): body hunks and
  discussion conflicts with **Base**, **Ours**, **Theirs**, and **Delete**/
  **Delete hunk** choices. **Resolve all conflicts and complete merge** becomes
  enabled only when every conflict is chosen; **Clear conflict choices** clears
  local selections.

The panel shows the last commit, last semantic merge summary
(`status`, merge commit, `ours`, `base`, `theirs`, parents), and last push
result.

## Commit

The desktop command is **Commit signed**. The service operation is
`TeffService::git_commit_signed`; the MCP tool is `git_commit_signed`; the
Tauri command is `git_commit_signed`.

A commit request contains:

- `expected_head`: the full commit SHA currently expected at `HEAD`, or `null`
  for an unborn branch;
- `message`: non-empty commit message without NUL;
- `documents`: a list of `{ path, content_token }`, where `path` is a normalized
  repository-relative document path and `content_token` is the current exact
  raw-byte token.

Guards and behavior:

1. The current branch must be `main`.
2. The current `HEAD` must equal `expected_head`; otherwise `stale_head`.
3. Each document path must be a relative normalized path with only normal
   components. It must name an exact regular file, not a directory, symlink,
   path traversing a symlink, or `.git` path. Missing documents fail with
   `io_error`.
4. Documents are locked with Teff's advisory document locks. Each file is read
   and its token must match the request token; otherwise `stale_document`.
   The document must be valid (structure and all discussion roots intact).
   Desynchronized-but-intact documents are valid and commit-eligible; corrupt or
   ambiguous documents fail with `validation_error`.
5. `HEAD` is checked again, then Teff stages only the listed paths with
   `git --literal-pathspecs add -- <paths>`.
6. Git creates the commit with `git commit -S -m <message>`. Git refuses while
   a merge is in progress or unmerged paths remain; Teff surfaces this as
   `git_error`.

Because Git commits the current index, avoid having unrelated changes already
staged when you run **Commit signed**; Teff stages the listed documents but does
not clear your existing index.

On success the result contains the new commit SHA, branch `main`, staged paths,
and message. Desynchronized documents can be committed, matching the model rule
that desync is not corruption. Ambiguous or corrupt documents are refused
unchanged.

## Push

The desktop command is **Push main**. The service operation is
`TeffService::git_push_main`; MCP tool `git_push`; Tauri command
`git_push_main`.

A push request contains `expected_head` and `remote`. Guards:

- current branch must be `main`;
- `HEAD` must equal `expected_head`; otherwise `stale_head`;
- no merge may be in progress and no unmerged paths may remain (`git_error`);
- remote name must be non-empty and contain only ASCII letters, digits, `.`,
  `_`, or `-`, and must not start with `-`.

Teff runs:

```sh
git push --porcelain --no-tags --no-follow-tags --no-force --no-mirror \
  <remote> refs/heads/main:refs/heads/main
```

It never force-pushes, pushes tags, or mirrors other refs. Results report remote,
refspec, status (`new_branch`, `fast_forward`, or `up_to_date`), and Git's
summary. Rejected updates, forced updates, deletions, or other Git failures
produce `git_error`. Remote authentication, hooks, and branch protection are
external.

## Plain fetch and merge

The service operation `TeffService::git_fetch_merge_main`, MCP tool
`git_fetch_merge`, and Tauri command `git_fetch_merge_main` perform a plain Git
fetch-and-merge of remote `main`. The desktop UI does not expose this path; it
uses semantic merge instead.

The request contains `expected_head` and `remote`. Teff requires:

- current branch `main`;
- `HEAD` equal to `expected_head`;
- a completely clean worktree (including no untracked files);
- no merge already in progress and no unmerged paths.

It fetches `+refs/heads/main:refs/remotes/<remote>/main` with `--no-tags
--no-prune --no-recurse-submodules`, then runs `git merge --no-edit -S
--no-autostash -- refs/remotes/<remote>/main`. The result `outcome` is one of:

- `up_to_date`: HEAD already contains the remote commit;
- `fast_forward`: HEAD advances to the fetched commit;
- `merged`: Git created a signed merge commit;
- `conflicts`: Git left ordinary merge conflicts; the result lists conflicting
  paths and index stages, and the repository remains in a merge state for manual
  Git resolution. Teff does not resolve these conflicts and does not run Teff
  semantic merging on this path.

Use semantic merge when Teff documents are involved and you want structured
conflict reports and explicit Teff choices.

## Semantic merge of Teff documents

The desktop command is **Fetch and semantically merge main**. The service
operations are `TeffService::semantic_merge` and
`TeffService::resolve_semantic_conflicts`; the MCP tools are `semantic_merge`
and `resolve_semantic_conflicts`; the Tauri commands have the same names.

### Preview and complete a clean merge

A `semantic_merge` request contains:

- `expected_head`: current `HEAD` commit SHA;
- `remote`: remote name;
- `documents`: non-empty, duplicate-free list of `{ path, content_token }` for
  repository-relative documents. Each file's current worktree bytes must match
  its `content_token`, and the `ours` commit content must match the same token.

Guards: current branch `main`, HEAD equals `expected_head`, clean worktree, no
merge in progress or unmerged paths, valid normalized paths, and document
tokens matching the worktree.

Teff fetches remote `main`, computes the merge base between `expected_head` and
the fetched remote commit, and performs a pure three-way merge for each listed
document using base, ours, and theirs bytes:

- **Body B** is merged as text with conflict markers parsed into
  `{ base, ours, theirs }` hunks.
- **Discussion records** are merged per discussion by merging anchors, events,
  summaries, and checking marker association. Compatible changes are unioned;
  discussion-level conflicts are reported with a kind.

If all documents merge cleanly, Teff completes the Git merge. For a divergent
merge it writes the merged bytes, stages the listed documents, checks that no
Git conflict entries remain and that `MERGE_HEAD` matches the fetched remote
commit, and commits with `git commit --no-edit -S` as one signed two-parent
commit. The result has `status: "clean"`, `merge_commit`, `parents`
(`[ours, theirs]`), and per-document merged results.

Outcomes `status: "up_to_date"` and `status: "fast_forward"` mean Git did not
need a new merge commit; the worktree already has the fetched commit (up to
date) or advances to it (fast-forward). They report `merge_commit: null` for
`up_to_date` and the target commit for `fast_forward`. A divergent clean merge
reports `status: "clean"`, `merge_commit` (the new signed commit), `parents`
(`[ours, theirs]`), and per-document merged results.

If any document has conflicts, the result has `status: "conflicts"`,
`merge_commit: null`, no merge in progress, and an unchanged clean worktree,
plus a report:

```json
{
  "status": "conflicts",
  "ours": "<expected_head>",
  "base": "<merge-base>",
  "theirs": "<fetched remote main>",
  "merge_commit": null,
  "parents": [],
  "documents": [
    {
      "path": "docs/doc.md",
      "status": "conflicts",
      "merged": null,
      "conflict_report": {
        "path": "docs/doc.md",
        "body": [{ "base": "...", "ours": "...", "theirs": "..." }],
        "definitions": [
          { "discussion_id": "<uuidv7>", "kind": { "kind": "delete_vs_modify" } }
        ]
      }
    }
  ],
  "conflict_report": { "documents": [ "... same document reports ..." ] }
}
```

Discussion conflict kinds include `anchor_occurrence`, `summary`,
`event_id_collision`, `event_id_across_discussions`, `delete_vs_modify`,
`cleanup_vs_reply`, and `marker_association`. Body conflicts are indexed from 0
in report order.

### Resolve conflicts explicitly

A `resolve_semantic_conflicts` request contains:

- `expected_head`: the original expected HEAD SHA;
- `expected_theirs`: the conflict report's `theirs` SHA;
- `remote`: remote name;
- `documents`: the same document tokens;
- `plans`: a map keyed by repository-relative document path.

Every listed document path needs exactly one plan; missing or extra document
plans fail with `invalid_conflict_plan`. A plan has:

- `body`: a choice for every body hunk index: `base`, `ours`, `theirs`, or
  `delete`;
- `discussions`: a choice for every conflicting discussion ID: `base`, `ours`,
  `theirs`, or `delete`.

Duplicate choices, missing choices, extra choices, or unavailable choices (such
as `base` when the discussion did not exist in base) fail with
`invalid_conflict_plan`. The desktop UI builds these plans from the radio
choices in **Semantic conflicts**; the **Clear conflict choices** button
discards local selections. All conflicting documents are resolved together in
one signed merge commit, with no arrival-order winner.

Resolution re-fetches remote `main` and verifies that the fetched commit equals
`expected_theirs`; a moved remote main fails with `stale_remote_head`. It
re-checks the expected HEAD, clean worktree, and document tokens, resolves every
document's body and discussion plan, validates each merged document, writes and
stages the results, verifies `MERGE_HEAD` and conflict entries, and completes
one signed merge commit. Any failure aborts the merge and restores the pre-merge
state; incomplete or invalid plans leave HEAD, files, and worktree unchanged.

`base`/`ours`/`theirs`/`delete` choices select the corresponding side of a body
hunk or discussion conflict. Exact discussion reconstruction rules (event
unions, event ID collisions, marker association, cleanup-versus-reply handling,
and review-history merge algebra) are documented in
[Merge semantics](merge-semantics.md).

## Incompatible acceptances across branches

Two clones can each accept a different suggestion for the same occurrence.
Semantic merge unions the discussion event histories; if the acceptances are
incompatible, the merged document remains valid and creates a clean merge
commit, but the document view shows an **Acceptance conflict** for that
occurrence with each effect and its contributors. No merge order selects a
winner and **Apply accepted effect** is refused. Identical same-target,
same-effect acceptances apply once and preserve all contributors. Contradictory
verdicts on one exact version (`opposed`) also have no automatic winner.

This is distinct from a semantic merge conflict: a conflict stops the merge
before writing; an incompatible acceptance can be merged cleanly and remains an
explicit conflict in the merged document. See
[Merge semantics](merge-semantics.md).

## Guard summary

| Operation | Branch | HEAD guard | Worktree | Document tokens | Signing |
|---|---|---|---|---|---|
| `git_commit_signed` / **Commit signed** | `main` required | `expected_head` (null allowed unborn) | Not required globally; listed docs staged | Every listed doc must match | `git commit -S` |
| `git_fetch_merge_main` / MCP `git_fetch_merge` | `main` required | `expected_head` | Must be clean | Not applicable | `git merge -S` for a new merge commit |
| `semantic_merge` | `main` required | `expected_head` | Must be clean | Listed docs must match | Signed merge commit when one is created |
| `resolve_semantic_conflicts` | `main` required | `expected_head` and `expected_theirs` | Must be clean | Listed docs must match | `git commit --no-edit -S` |
| `git_push_main` / MCP `git_push` / **Push main** | `main` required | `expected_head` | Not required; no merge in progress or unmerged paths | Not applicable | Push does not create signatures |

Git `stash`, rebase, branch creation, tags, and remote configuration are outside
Teff; use ordinary Git for those. Teff refuses work while a merge is in progress
or unmerged paths remain.

## Errors and recovery

Common Git errors (`git_error`, `stale_head`, `stale_document`, `dirty_worktree`,
`stale_remote_head`, `unresolved_conflicts`, `invalid_conflict_plan`) and their
remedies are covered in [Troubleshooting](troubleshooting.md). Document-level
corruption is handled through [Recovery](recovery.md), not by rewriting
metadata in a merge or commit.
