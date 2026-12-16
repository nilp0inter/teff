# Teff CLI

The `teff` binary is built from `crates/teff-cli`. It is an offline, read-only
validator for Teff Markdown documents. It shares the integrity checks of the
editor and the MCP server through `teff-service` and never writes, repairs,
signs, or commits files.

## Invocation

```text
teff [--help] [--version]
teff check [--strict] <PATH>...
```

There is one subcommand, `check`.

| Argument or option | Required | Meaning |
|---|---|---|
| `--strict` | No | Treat desynchronized targets as validation failures. |
| `<PATH>...` | Yes, at least one | Markdown files to check. Paths are passed to the filesystem as given; relative paths, aliases such as `sub/../file.md`, and duplicate paths are all accepted and preserved in the report. |
| `--help`, `-h` | No | Clap-generated usage for `teff` or `teff check`. |
| `--version`, `-V` | No | Clap-generated version (workspace version `0.1.0`). |

There are no configuration files, environment variables, or state directories.
Each path is read once. Directories and missing files are reported as
unreadable inputs rather than aborting the run.

### Building and running

```bash
cargo build --workspace
cargo run -p teff-cli -- check [--strict] crates/teff-cli/tests/fixtures/valid.md
```

The compiled binary is `target/debug/teff` (or `target/release/teff` with
`--release`).

## Exit status

`teff check` exits with one of three codes. The aggregate code is the highest
rank across all input files.

| Exit code | Report status | Meaning |
|---|---|---|
| `0` | `ok` | Every readable input is valid. In default mode, desynchronized targets are warnings and still pass. Plain Markdown, open discussions, and pending suggestions pass in both modes. |
| `1` | `invalid` | At least one input has invalid Teff metadata, structure, or a broken root, or a desynchronized target under `--strict`. No input is unreadable. |
| `2` | `unreadable` | At least one input could not be read (missing, permission denied, directory, and similar I/O failures). This dominates `invalid` and `ok`. Also used for invocation errors (for example, no `<PATH>` or unknown options), internal service errors, and a failure to write the report to stdout. |

Clap usage errors print their message to stderr and exit `2` without producing a
report. A service error before a report exists prints `error: <message>` to
stderr and exits `2`. A stdout write failure prints
`error: failed to write report: <error>` to stderr and exits `2`.

## Output format

The report is written to stdout. Normal checks produce no stderr output.

For each input path, in argument order, the CLI prints one status line:

```text
<PATH>: <STATUS>
```

`<PATH>` is the path exactly as supplied on the command line. `<STATUS>` is
`ok`, `invalid`, or `unreadable`.

Then the CLI prints every diagnostic for that file, sorted by:

1. `span.start` (diagnostics without a span sort first),
2. `span.end`,
3. diagnostic kind,
4. severity,
5. discussion id,
6. message.

Each diagnostic line has this form:

```text
<PATH>: [bytes <START>..<END>: ]<SEVERITY> [<KIND>]: <MESSAGE>[ (discussion <ID>)]
```

- `bytes <START>..<END>:` appears only when the diagnostic has a byte span.
  Offsets are byte offsets in the raw file bytes.
- `<SEVERITY>` is `error` or `warning`.
- `<KIND>` is a diagnostic kind name (see below).
- `(discussion <ID>)` appears when the diagnostic is tied to a discussion.
  `ReadError` diagnostics have neither a span nor a discussion id.

### Example

Checking a valid file prints only its status line:

```text
crates/teff-cli/tests/fixtures/valid.md: ok
```

A desynchronized target in default mode prints:

```text
crates/teff-cli/tests/fixtures/stale-target.md: ok
crates/teff-cli/tests/fixtures/stale-target.md: bytes <START>..<END>: warning [DesynchronizedTarget]: selection differs from the expected fragment digest (discussion 0190a5e0-0000-7000-8000-000000000031)
```

The same file with `--strict` prints
`crates/teff-cli/tests/fixtures/stale-target.md: invalid` and exits `1`, with
the same warning line.

An unreadable file prints:

```text
<PATH>: unreadable
<PATH>: error [ReadError]: <operating-system error message>
```

## Check semantics

Validation is the shared `teff-service` check. It parses the full raw document
and applies the same integrity boundaries as the editor and MCP server.

| Input state | Default (`teff check`) | Strict (`teff check --strict`) |
|---|---|---|
| Plain Markdown with no Teff data | `ok`, exit `0` | `ok`, exit `0` |
| Valid Teff document, including open threads, resolved threads, and pending suggestions | `ok`, exit `0` | `ok`, exit `0` |
| Valid Teff metadata with a desynchronized target selection | `ok`, exit `0`, with a `warning [DesynchronizedTarget]` | `invalid`, exit `1`, with the same warning |
| Invalid metadata, structure, marker/footnote association, XML, or Merkle root | `invalid`, exit `1` | `invalid`, exit `1` |
| Ambiguous marker/footnote boundaries | `invalid`, exit `1` | `invalid`, exit `1` |
| Unreadable input | `unreadable`, exit `2` | `unreadable`, exit `2` |

Desynchronization is not corruption: a valid document whose selected body bytes
no longer match the stored digest is a warning by default and a failure only
under `--strict`. Broken metadata, failed roots, and ambiguous boundaries are
errors in both modes. The check never rewrites stored expectations.

### Diagnostic kinds

Error diagnostics come from the format parser and carry the variant name of
`teff_format::DiagnosticKind`:

`InvalidUtf8`, `InvalidId`, `InvalidMarker`, `InvalidSummary`,
`MalformedDefinition`, `AmbiguousBoundary`, `DefinitionsNotAtEnd`,
`UnsortedDefinitions`, `OrphanMarker`, `OrphanDefinition`, `DuplicateMarker`,
`DuplicateDefinition`, `MalformedXml`, `InvalidXmlStructure`,
`XmlTextNotAllowed`, `ImplicitClosingTag`, `InvalidAnchor`, `UnsortedEvents`,
`DuplicateEvent`, `NonCanonicalXml`, `RootMismatch`, `UnexpectedTeffSyntax`.

Additional diagnostics added by the service:

- `DesynchronizedTarget` (`warning`): a valid discussion whose current selected
  bytes differ from the stored fragment digest; includes span and discussion id.
- `ReadError` (`error`): the input path could not be read; includes the I/O error
  message and has no span or discussion id.

## Multiple files and aggregation

`teff check` checks every supplied path and reports every result, even when an
earlier file is invalid or unreadable. Repeating a path produces repeated
status and diagnostic lines; paths are not deduplicated.

The aggregate status is the maximum severity by rank:

| Rank | Status |
|---|---|
| `0` | `ok` |
| `1` | `invalid` |
| `2` | `unreadable` |

Aggregation is order-independent: changing the order of paths does not change
the exit code, and unreadable input always dominates invalid and valid input.
Report order follows the command-line argument order. `--strict` never lowers
the status of an input; it only changes a valid, desynchronized input from `ok`
to `invalid`.

## Read-only guarantees

`teff check`:

- opens no network connection and starts no server;
- does not acquire document write locks or create files;
- does not modify input bytes, metadata, roots, or newlines;
- does not repair, re-sign, or commit documents; and
- is deterministic for the same file bytes, input order, and `--strict` value.
