# Teff review algebra

## Approved semantics (D1, D2a, D3a, D4a, D5d)

- **D1.** Body B removes Teff markers and the whole Teff footnotes, including summaries. Capture each marker position during removal. B retains ordinary footnotes and has no rendered normalization. The anchor endpoint comes from its captured marker position in B. The selection is the UTF-8 fragment B[end−n:end]. The anchor hash covers that fragment, not B.
- **D2a.** In each Teff footnote, human-readable text comes first, then hidden metadata in source. The public view shows the marker and human-readable footnote text, then no machine metadata. Teff keeps this view separate from B.
- **D3a.** One footnote serves each independent thread. Discussion status is separate from proposal decisions. Decisions include accept, reject, and withdraw. Discussion, occurrence, event, and version IDs use UUIDv7.
- **D4a.** Resolve retains the marker and history. Publication cleanup is explicit. A concurrent unseen reply reopens the thread.
- **D5d.** An accepted effect supersedes incompatible pending alternatives for the same occurrence. Superseded is a derived status, not a rejection. Incompatible independent acceptances remain explicit conflicts and have no automatic winner. Identical same-target, same-effect changes apply once and preserve contributors. An unexplained target change causes desync and preserves overlapping comments.

## Story

Alice and Bob work offline in separate clones of `main`. Both start with `30` and two pending proposals: `30 → 60` and `30 → 45`. Alice accepts `60`, so her copy shows `45` as superseded. Bob accepts `45`, so his copy shows `60` as superseded. Merging their commits exposes both acceptances as a conflict. Neither arrival order nor commit time selects a winner.

## Minimal vocabulary and observations

Actions: addThread, reply, resolve, propose, accept, reject, withdraw, directEdit, reopen, inspect, reconcile, merge, cleanup, recover. Values: revision, fragment anchor, thread, proposal, effect, occurrence, contributor, causal relation.

Observations: public view, discussion status, proposal decision, validity, overlap, conflict, desync, quarantine, recovery receipt. Causal order is a partial order, not a global ordering. Composition uses causal order. An action from the UI or MCP has the same domain effect for the same authorized review action at the same revision.

## Candidate projection laws

Definitions: d is a valid revision. B(d) is its body. P(d) is its public Markdown projection, which removes only machine metadata. render_v(d) is external viewer v's rendering of raw d. a is a permitted, successful review-only action, such as a comment. x and y are revisions with a common base. M(x,y) is a merge result, including conflicts. Q is a review observation, including conflicts and contributor identities, excluding raw ordering. Q applies to x, y, M(x,y), and M(y,x). The UI(d,a) and MCP(d,a) results use the same actor, action, authorization, and revision. Compare merges under the same trust policy and common base. The rendering law applies to supported viewers. Review actions require valid targets.

- `B(apply(d,a)) = B(d)`
- `render_v(d) = render_v(P(d))`
- `Q(M(x,y)) = Q(M(y,x))`
- `Q(M(x,x)) = Q(x)`
- `Q(UI(d,a)) = Q(MCP(d,a))`

## Unsettled cases

Unsettled cases remain policy questions, not decisions: opposed verdicts on one proposal, partial overlaps, and cleanup versus a concurrent reply.

## D6 — Git signs commits

A human or an agent can commit without a separate submission or human approval. A commit must use the expected revision. Git signs the resulting snapshot. Teff does not embed signatures. A valid commit signature does not establish who wrote each review or whether they used Teff.

Bob accepts Alice’s `30 → 60` proposal offline. His decision concerns that exact version. It cannot authorize Alice’s later `30 → 45` revision.

## D7 — Shared operations

The editor and MCP use the same validated operations. External edits to ordinary Markdown are allowed. A stale selection blocks applying the suggestion, not reading the discussion. A valid Git signature cannot turn invalid review metadata into valid metadata.

## D8 — One unsigned Merkle tree per discussion

Each footnote contains its own root. There is no shared Teff root. The canonical leaves bind schema `teff-review` version 1, discussion UUIDv7, visible summary, occurrence UUIDv7 with anchor byte length and expected fragment SHA-1, and each caller-ordered event. The absolute marker endpoint is excluded.

Check the current selection against the stored expectation separately. An external text edit must not rewrite the expectation. A successful change updates only the affected discussions, including uncommitted changes. A reply to A leaves B’s root unchanged. A merge checks the inputs and derives roots from the reconciled records. The roots themselves are not editorial decisions.

A writer can recompute unkeyed hashes. The remaining footnotes cannot reveal deletion of a complete marker and footnote pair. A trusted earlier Git snapshot can expose the deletion, but it does not by itself establish intent.

## D9b — Quarantine and explicit recovery

Check before changing a discussion. Never silently replace a failed root. If Teff can isolate a corrupt discussion, preserve its original bytes. Permit unrelated edits that leave those bytes intact. Block commits of the affected document until explicit recovery. If boundaries are ambiguous, ordinary writes to that document are disabled.

A changed selection with intact metadata is desynchronized, not corrupt. Preserve the discussion and block application to the changed target. Desynchronization alone does not block a commit.

Recovery is explicit and has no default mode. Every recovery request requires the current content token and non-empty actor and reason values.

- `restore_from_commit{commit}` validates historical bytes and overwrites the document.
- `remove_discussion{discussion_id}` requires unambiguous spans and a clean result.
- `accept_current_bytes{discussion_id}` appends a `recover` audit event and recomputes the root.

Recovery is covered by `model/Recovery.lean`, service tests, the MCP tool `recover_document`, and desktop recovery controls.

## D10 — CI check

`teff check [--strict] <file.md>...` checks one or more local files offline. It uses the same Teff integrity checks as the editor and MCP. It never writes files, repairs metadata, updates hashes, signs, or commits.

Check every input. Report the file, location when known, affected discussion when identifiable, and reason. Exit with the highest applicable code:

- `0`: All files passed. Open threads, pending suggestions, and ordinary Markdown without Teff data are valid in both modes. Desynchronized selections produce warnings by default.
- `1`: Invalid Teff metadata, an ambiguous or broken marker association, orphaned or duplicate Teff markers, or a Merkle mismatch. With `--strict`, desynchronized selections also fail.
- `2`: Invalid invocation, no input paths, or any file that could not be read.

The result does not depend on file order. A check of the current files cannot prove that nobody removed an entire marker and footnote. Git signature verification and historical comparisons are separate from this check.

## D11 — SHA-1

Fragment digests and per-discussion Merkle roots use SHA-1. SHA-1 is not collision-resistant against a determined attacker, and any writer can recompute an unkeyed root.

## D12 — Git interface

Teff uses the system Git command instead of a linked Git library. Git signing identity, key trust, and signature policy remain external.

## D13b — Desktop stack

The desktop application uses Tauri with a bundled ProseMirror and TypeScript editor.
