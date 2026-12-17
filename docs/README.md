# Teff documentation

Teff is an offline, local-first review tool for Markdown repositories. It stores
comments, suggestion versions, decisions, and integrity metadata in Markdown
footnotes. The raw Markdown file remains authoritative. Git provides commit
history and commit signatures; Teff embeds no signatures.

This directory contains the user documentation and the reference material for
the implementation. Start with the user guides if you want to review a document
or work with a repository. Use the reference documents when you need exact
semantics, formats, or interfaces.

## User documentation

- [User guide](user-guide.md): what Teff is; building and running the CLI, MCP
  server, and desktop app; opening and editing documents; rendered, source, and
  public views; comments, replies, resolution, and reopening; suggestions,
  decisions, supersession, reattachment, and desync; selection markers and
  footnotes; CI checks; and known limits.
- [Git workflow](git-workflow.md): main-only commit, fetch/merge, semantic merge,
  conflict choices, and push behavior; expected HEAD and content-token guards;
  signing configuration expectations; and what Git signatures do and do not
  prove.
- [Recovery](recovery.md): quarantine behavior, explicit recovery modes
  (`restore_from_commit`, `remove_discussion`, `accept_current_bytes`), required
  inputs, receipts, refusals, and post-recovery steps.
- [Troubleshooting](troubleshooting.md): diagnosing UI notices, CLI diagnostics,
  MCP errors, stale tokens and HEADs, non-main branches, signing failures,
  rendered-mode mapping issues, and quarantine/recovery refusals.

## Reference documentation

- [Architecture](architecture.md): workspace crates, boundaries, and how the
  CLI, MCP server, and desktop app share the `teff-service` boundary.
- [Data model](data-model.md): review domain types, histories, decisions,
  proposals, conflicts, supersession, and CI status aggregation.
- [Format](format.md): lossless Markdown footnote and XML encoding, body B,
  public Markdown, summaries, events, anchors, and canonical serialization.
- [Integrity](integrity.md): per-discussion Merkle roots, fragment digests,
  validation, quarantine, desync, and the limits of current-file checks.
- [Merge semantics](merge-semantics.md): three-way semantic merge, body and
  discussion conflict kinds, conflict plans, resolution rules, and the review
  algebra for merged histories.
- [Verification](verification.md): tests, Lean models, property checks, fuzz
  targets, and the scenario suite mapped to
  `model/FUNCTIONAL_SCENARIOS.md`.
- [CLI reference](cli.md): the read-only `teff check` command, output format,
  diagnostic kinds, and exit statuses.
- [MCP reference](mcp.md): the stdio MCP server, tool inventory, parameter
  schemas, validation rules, and structured success/error payloads.
- [CI checks](ci.md): using the checker in CI, `--strict` policy, status
  aggregation, and order independence.
- [Development](development.md): devshell, build and test commands, formatting,
  linting, frontend tooling, and fuzzing.
- [Building and releasing](releasing.md): CI checks, Linux and macOS bundle
  builds, release tags, and macOS signing secrets.

## Project and dependency notes

- [Dependencies](DEPENDENCIES.md): pinned Rust crates, frontend packages, Linux
  system libraries, fuzzing posture, and adoption evidence.
- [Root README](../README.md): project overview, architecture summary, format
  example, approved decisions D1–D13b, recovery summary, and verification
  status.
- [Teff review model](../model/teff-review-model.md): approved semantics D1–D13b
  and unsettled policy questions.
- [Functional scenario catalog](../model/FUNCTIONAL_SCENARIOS.md): black-box
  scenarios A01–A28 and B01–B09 used by the scenario suite.
