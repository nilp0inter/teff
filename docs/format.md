# Teff document format

Teff stores review data in Markdown footnotes. Raw bytes are authoritative:
parsing never normalizes, repairs, or reserializes input, and `Document::to_bytes`
always returns the original bytes.

## Canonical layout

Each discussion has one inline marker and one footnote definition at the end of
the document.

The [complete Markdown example](../crates/teff-format/tests/fixtures/valid.md?plain=1)
contains two discussions. The first marker follows `First claim`. The second
follows `Café`. The definitions appear in ID order, not marker order.
The anchor for `Café` counts five UTF-8 bytes for four characters.

Marker syntax (one token):

```text
[^teff-<uuidv7>]
```

Footnote definition layout:

```markdown
[^teff-<uuidv7>]: <single-line summary>

    <details>
    <summary>Teff metadata</summary>
    <teff-review version="1" root="<40 lowercase hex>"><teff-anchor occurrence="<uuidv7>" bytes="<canonical decimal>" sha1="<40 lowercase hex>"></teff-anchor><teff-event ...></teff-event>...</teff-review>
    </details>
```

Rules:

- The header begins at a line start with `[^teff-`, followed by a canonical
  lowercase UUIDv7 id, `]: `, and a non-empty single-line summary. Summaries
  must not be empty/whitespace-only and must not contain `\n` or `\r`.
- At least one blank line separates the header and the indented metadata block.
  The parser accepts one or more blank lines there; canonical `encode` emits one.
- Metadata lines must be indented by four spaces and must be exactly
  `    <details>`, `    <summary>Teff metadata</summary>`,
  `    <teff-review ...>...</teff-review>`, and `    </details>` (line endings
  outside the XML line are preserved separately by the encoder/recovery code).
- The XML must be a single line beginning `<teff-review` and ending
  `</teff-review>`, with no leading/trailing whitespace. No text nodes, comments,
  processing instructions, namespaces, self-closing tags, or formatting
  variations are accepted inside canonical metadata.
- Teff footnote definitions form the document-end footer and must be sorted by
  raw id bytes ascending. `parse` reports `DefinitionsNotAtEnd` when nonblank
  content appears between/after definitions and `UnsortedDefinitions` when the
  order is wrong.
- Ordinary Markdown and ordinary non-`teff-` footnotes are retained. Body `B`
  removes Teff markers and recognized Teff footnote definitions (header,
  summary, and metadata); inter-definition blank lines and other ordinary bytes
  remain.
- `encode` preserves the supplied body bytes as an exact prefix, appends two
  newlines if needed, and emits definitions sorted by id separated by blank
  lines. It rejects bodies containing Teff footnote definitions, noncanonical
  reserved tokens, invalid ids/summaries/events, duplicate discussions/markers,
  missing marker/definition pairs, root mismatches, and duplicate event ids.

## Custom XML metadata

The XML root is `<teff-review>` with exactly two ordered attributes:

- `version="1"` — schema version. `SCHEMA_VERSION` is `"1"`; any other version
  is rejected.
- `root="<40 lowercase hex>"` — stored per-discussion Merkle root. It is data
  only; parsing never treats XML parsing as proof of integrity. The `root`
  attribute is excluded from the protected leaves and canonical protected XML.

Children:

1. Exactly one leading `<teff-anchor>` with exactly three ordered attributes:
   - `occurrence` — canonical UUIDv7;
   - `bytes` — canonical unsigned decimal byte length of the selected fragment;
   - `sha1` — 40 lowercase hex SHA-1 of the expected fragment.
   The absolute marker endpoint is not stored in XML; it is derived from body
   parsing.
2. Zero or more event elements in ascending id order.

Event elements are flat, attribute-only custom elements:

- Element name must start with `teff-`, contain a hyphen, and be a valid ASCII
  XML name (starts with letter or `_`; subsequent letters, digits, `-`, `_`,
  `.`). Reserved names `teff-review` and `teff-anchor` are rejected as events.
- The first attribute must be `id`, whose value is a canonical lowercase UUIDv7.
  Attribute names must be unique valid XML names. Attributes are stored and
  written in source order; changing order changes canonical event bytes and
  therefore the protected root (reordering an attribute without recomputing the
  root yields `RootMismatch`).
- Attribute values must be XML-safe: control characters, tab/newline/CR, C0 and
  DEL–C1 controls, `U+FFFE`, and `U+FFFF` are rejected because they are unsafe
  or normalization-changing. `quick-xml` performs XML escaping on write;
  `roxmltree` parses values on read.
- All event elements use explicit opening and closing tags
  (`<teff-event ...></teff-event>`); self-closing tags are rejected.
- Event ids must be unique within the discussion and globally across discussions
  parsed from one document (`DuplicateEvent`).
- Proposal events use `kind="propose"` and require, in addition to `id` and
  `kind`, `version` (canonical UUIDv7), `revision` (canonical u64 decimal),
  `bytes` (canonical usize decimal), `sha1` (40 lowercase hex), and
  `replacement` (string). Proposal fields are forbidden on events whose `kind`
  is not `propose`. Other `kind` values and arbitrary `teff-*` attributes are
  accepted and preserved, enabling comment/reply/state/flag/resolve/decide/
  reattach/recover/custom note events. The service recognizes the semantic
  kinds described in `docs/data-model.md`; unrecognized kinds remain in XML and
  protected roots.

`parse_metadata_xml` validates all of these rules and then re-renders canonical
stored XML with `write_discussion_xml(..., include_root: true)` and compares it
byte-for-byte to the input XML. Any whitespace, attribute-order, decimal,
quoting, or tag-style difference returns `XmlParseFailure::NonCanonicalXml` (or
`ImplicitClosingTag`, `TextNotAllowed`, `InvalidStructure`, `InvalidAnchor`,
`UnsortedEvents`, `DuplicateEvent`, `Malformed`).

Canonical event bytes for leaf hashing are produced by `event_xml_bytes` /
`write_event_xml_bytes`: `<name attr="escaped"...></name>` with attributes in
their validated order. The root attribute is omitted by
`write_discussion_xml(..., include_root: false)` for protected XML; the
`protected_xml` and `stored_xml` methods expose these forms.

## Parsing pipeline

`teff_format::Document::parse(raw)`:

1. Rejects invalid UTF-8 immediately: adds an `InvalidUtf8` diagnostic spanning
   `error.valid_up_to()..raw.len()`, quarantines that span, sets `body = raw`,
   marks structure invalid, and returns without further parsing.
2. Uses `pulldown-cmark` with footnotes, tables, strikethrough, and task lists,
   iterating offset spans (`Parser::new_ext(...).into_offset_iter()`). It
   collects footnote references and definition starts whose labels begin with
   `teff-`.
3. Assigns raw definition boundaries with `parse_raw_definition` and a strict
   line scanner (`split_lines`). The first Teff definition start marks the
   footer boundary. Each Teff definition region is validated for header syntax,
   summary, blank separator, exact metadata lines, XML line prefix/suffix, and
   trailing nonblank content. Definition spans cover header through the
   `    </details>` line.
4. Recognizes inline markers only from real pulldown-cmark footnote references
   before the footer whose raw bytes are exactly the canonical marker syntax with
   a valid UUIDv7 id and label. References inside the Teff definition footer,
   noncanonical tokens, or malformed ids produce diagnostics and quarantine.
5. Scans the body for any remaining raw `[^teff-...` tokens that pulldown-cmark
   did not parse as references (`scan_teff_tokens`). A canonical token with no
   matching definition is `OrphanMarker`; a token with a matching definition yet
   not parsed as a reference is `AmbiguousBoundary`; a malformed token is an
   ambiguous boundary. Reserved Teff syntax in code spans/blocks, escapes, HTML,
   or malformed contexts is therefore not silently treated as body text.
6. Groups markers/definitions by id and diagnoses duplicate markers, duplicate
   definitions, orphan markers/definitions, unsorted definitions, and
   definitions not at document end. Structural diagnostics mark the affected
   discussion id when available and set `structure_valid = false` through
   `push_invalid`.
7. Builds body `B` by removing recognized marker spans and parsed definition
   spans (merged/non-overlapping). It then computes each marker's `body_offset`
   in `B` by subtracting removed spans ending before the marker.
8. For each uniquely associated marker/definition pair, parses XML strictly,
   validates the XML-parsed occurrence, builds the canonical protected leaves
   with the discussion id, summary, anchor, and canonical event XMLs, computes
   the root, verifies it against `stored_root`, checks global duplicate event ids
   across discussions, and checks the current body selection with `check_anchor`.
   Anchor target status is `Synced` when the backward selection guard succeeds
   and the fragment SHA-1 matches; otherwise `StaleTarget`, with
   `observed_selected_bytes`/`observed_sha1` when observable.
9. A root mismatch adds a `RootMismatch` diagnostic on the metadata span and a
   quarantine region covering the full definition span; the parsed record
   remains available with `root_valid = false` and health `Bad`.
   XML/structural failures quarantine the affected region and diagnostics
   remain in the document.

Malformed or ambiguous regions are preserved as raw bytes in diagnostic and
quarantine spans; parsing never rewrites them.

## Diagnostics and quarantine

`DiagnosticKind` values:

- UTF-8: `InvalidUtf8`.
- Definition/ID/marker structure: `InvalidId`, `InvalidMarker`,
  `InvalidSummary`, `MalformedDefinition`, `AmbiguousBoundary`,
  `DefinitionsNotAtEnd`, `UnsortedDefinitions`, `OrphanMarker`,
  `OrphanDefinition`, `DuplicateMarker`, `DuplicateDefinition`,
  `UnexpectedTeffSyntax`.
- XML: `MalformedXml`, `InvalidXmlStructure`, `XmlTextNotAllowed`,
  `ImplicitClosingTag`, `InvalidAnchor`, `UnsortedEvents`, `DuplicateEvent`,
  `NonCanonicalXml`.
- Integrity: `RootMismatch`.

`Diagnostic` carries `kind`, byte `span`, optional `discussion_id`, and message.
`QuarantineRegion` carries a non-empty span and kind. Quarantine regions are used
by `teff-service` to reject overlapping edits and by recovery to refuse unsafe
documents.

## Canonical IDs and roots

- Discussion, occurrence, event, and proposal version ids are canonical
  lowercase hyphenated UUIDv7 with RFC 4122 variant. Uppercase, hyphenless, and
  non-v7/non-RFC4122 forms are rejected.
- `TeffService` generates fresh ids with `Uuid::now_v7()` through
  `teff-core::ids` wrappers.
- The canonical leaf order for a discussion is:
  1. schema leaf for `teff-review` version 1;
  2. discussion-id leaf (16 raw UUID bytes);
  3. summary leaf (UTF-8 summary bytes);
  4. anchor leaf (occurrence 16 raw bytes, `u64_be(byte_length)`, expected
     SHA-1 20 bytes);
  5. one event leaf per event in ascending canonical UUIDv7 id order, each
     carrying its canonical event XML bytes.
- Marker endpoint is excluded from XML and all leaves. The root attribute is
  excluded from its own hash. Exact domain prefixes, leaf framing, and Merkle
  node calculation are specified in `docs/integrity.md`.

`format::encode` requires each supplied `Discussion` to be valid and its stored
root to equal the recomputed canonical root; it never silently rehashes stale
roots. Callers intentionally change content via `Discussion::new` /
`recompute_root` and then encode.

## Format-level recovery primitives

`teff-format::recovery` implements narrow operations on `Document`:

- `recover_remove(discussion_id)` removes the marker and the definition.
  It removes the blank-line separator unless the next definition needs it.
  The projected Markdown body must stay byte-for-byte identical. The result
  must parse without diagnostics or quarantine and must not contain the target.
  Ambiguous boundaries, malformed input, association failures and missing
  discussions cause a `RecoveryError`.
- `recover_accept_current(discussion_id, audit_event)` validates the audit event
  (including no id collision with known discussion/occurrence/event/version ids),
  requires an unambiguous/clean structural/diagnostic context, requires that the
  target root is currently invalid (`NoCorruption` otherwise), appends the audit
  event to the event list, rebuilds the canonical discussion with a recomputed
  root, replaces only that definition span (preserving trailing line ending),
  and reparses to verify the root is valid and occurrences/summary/events/target
  start are unchanged.
- `RecoveryError::{MissingDiscussion, AmbiguousBoundaries, MalformedMetadata,
  NoCorruption, InvalidAuditEvent, AssociationFailure}`.

The service adds authorization/token/audit-event policy around these primitives;
see `docs/integrity.md`.
