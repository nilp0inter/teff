# CI validation with Teff

`teff check` is the CI entry point for Teff documents. It runs the same
integrity checks as the desktop editor and the MCP server, entirely offline,
without modifying any file. See [cli.md](cli.md) for the complete command and
output reference.

## Validation command

From the Nix devshell:

```bash
nix develop
cargo build --workspace
target/debug/teff check --strict crates/teff-cli/tests/fixtures/valid.md
```

Without a prior build:

```bash
cargo run -p teff-cli -- check --strict crates/teff-cli/tests/fixtures/valid.md
```

The check needs only file paths. It opens no network port, contacts no server,
does not use Git, and does not create or update any file. The `--strict` flag
turns desynchronized target warnings into validation failures; omit it to allow
desynchronized targets while still failing broken metadata and unreadable
inputs.

## Exit statuses

| Exit code | Meaning | Typical CI handling |
|---|---|---|
| `0` | Every input is `ok`. Plain Markdown, open threads, resolved threads, and pending suggestions pass. In default mode, desynchronized targets are warnings and pass. | Success. |
| `1` | At least one input is `invalid`: invalid metadata, structure, XML, marker/footnote association, or Merkle root, ambiguous boundaries, or a desynchronized target under `--strict`. No input is unreadable. | Fail the job as a document validation error. |
| `2` | At least one input is `unreadable` (missing file, directory, permissions, and similar I/O failures), or the invocation itself failed (missing paths, unknown arguments, internal error, report write failure). | Fail the job as an input or invocation error. |

Any non-zero exit status fails a CI gate. Use the three-way distinction when the
pipeline should report validation failures differently from missing or
unreadable files.

```bash
if teff check --strict crates/teff-cli/tests/fixtures/valid.md; then
  echo "Teff validation passed"
else
  status=$?
  case "$status" in
    1) echo "Teff validation failed: invalid metadata or stale target" >&2 ;;
    2) echo "Teff validation could not run: unreadable input or invocation error" >&2 ;;
    *) echo "Teff validation failed with exit status $status" >&2 ;;
  esac
  exit "$status"
fi
```

## Offline behavior

CI does not need network access, credentials, Git history, signing keys, or a
running service.

- The option, path, and document format handling are local. `teff check` reads
  only the supplied files.
- There are no configuration files or environment settings to provision.
- The check is read-only: it does not lock, write, repair, re-sign, or commit
  documents and leaves file bytes and directory contents unchanged.
- Stored expectations are never rewritten. A document whose target bytes changed
  remains valid with a desynchronization warning in default mode and fails under
  `--strict`.
- A current-file check cannot detect deletion of a complete marker and footnote
  pair, and SHA-1 roots are unkeyed. Use a trusted earlier Git snapshot when that
  property is required.

## Multi-file aggregation

Pass every document that needs validation as a separate path argument:

```bash
teff check --strict \
  README.md \
  crates/teff-cli/tests/fixtures/valid.md
```

Aggregation rules:

- Every supplied path is checked and reported, including duplicates and paths
  after an invalid or unreadable input.
- File output order follows argument order; diagnostics within each file are
  sorted deterministically.
- The aggregate status and exit code are the maximum rank across inputs:
  `ok` (`0`) < `invalid` (`1`) < `unreadable` (`2`).
- Aggregation is order-independent. Unreadable input dominates invalid input,
  and invalid input dominates `ok`.
- `--strict` never lowers a result. It only changes a valid, desynchronized
  input from `ok` to `invalid`.

Examples:

- `valid.md` with `--strict`: exit `0`.
- `stale-target.md` without `--strict`: `ok` with a
  `warning [DesynchronizedTarget]`, exit `0`.
- `stale-target.md` with `--strict`: `invalid`, exit `1`.
- `root-mismatch.md` or `malformed-xml.md` with or without `--strict`:
  `invalid`, exit `1`.
- `missing.md` with `root-mismatch.md` and `valid.md` in any order: all three
  are reported (`unreadable`, `invalid`, `ok`), exit `2`.
- `teff check` with no paths: invocation error on stderr, exit `2`.

## Scenario coverage

CI behavior is covered by the black-box scenarios in
`crates/teff-scenarios/tests/scenarios_ci.rs` (catalog entries A19–A24 in
`crates/teff-scenarios/README.md`):

- clean, open, pending, and plain Markdown pass both modes;
- stale targets warn by default and fail under `--strict`;
- multi-file highest-status aggregation is order-independent;
- all invalid metadata categories are rejected;
- unreadable and empty inputs dominate; and
- the check is read-only and reports every input.

Run the scenario suite from the devshell:

```bash
cargo test -p teff-scenarios
```
