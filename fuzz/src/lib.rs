//! Shared invariant oracles and input decoders for the Teff fuzz targets.

pub mod format;
pub mod history;
pub mod merge;
pub mod service;

use teff_format::{DiagnosticKind, Document, Marker, QuarantineRegion};

pub const FIXTURE_FILES: &[(&str, &[u8])] = &[
    (
        "ambiguous-boundaries.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/ambiguous-boundaries.md"),
    ),
    (
        "attribute-only-leakage.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/attribute-only-leakage.md"),
    ),
    (
        "duplicate-marker.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/duplicate-marker.md"),
    ),
    (
        "external-insertion-before-selection.md",
        include_bytes!(
            "../../crates/teff-format/tests/fixtures/external-insertion-before-selection.md"
        ),
    ),
    (
        "external-whitespace.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/external-whitespace.md"),
    ),
    (
        "malformed-xml.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/malformed-xml.md"),
    ),
    (
        "marker-move.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/marker-move.md"),
    ),
    (
        "orphan-marker.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/orphan-marker.md"),
    ),
    (
        "proposal-version.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/proposal-version.md"),
    ),
    (
        "root-mismatch.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/root-mismatch.md"),
    ),
    (
        "shared-occurrence.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/shared-occurrence.md"),
    ),
    (
        "stale-target.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/stale-target.md"),
    ),
    (
        "valid.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/valid.md"),
    ),
];

/// Fixtures that are valid, parseable Teff review documents.
pub const VALID_FIXTURE_FILES: &[(&str, &[u8])] = &[
    (
        "attribute-only-leakage.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/attribute-only-leakage.md"),
    ),
    (
        "external-insertion-before-selection.md",
        include_bytes!(
            "../../crates/teff-format/tests/fixtures/external-insertion-before-selection.md"
        ),
    ),
    (
        "external-whitespace.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/external-whitespace.md"),
    ),
    (
        "marker-move.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/marker-move.md"),
    ),
    (
        "proposal-version.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/proposal-version.md"),
    ),
    (
        "shared-occurrence.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/shared-occurrence.md"),
    ),
    (
        "stale-target.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/stale-target.md"),
    ),
    (
        "valid.md",
        include_bytes!("../../crates/teff-format/tests/fixtures/valid.md"),
    ),
];

pub fn check_span_bounds(raw_len: usize, document: &Document) {
    for diagnostic in document.diagnostics() {
        assert!(
            diagnostic.span.start <= diagnostic.span.end && diagnostic.span.end <= raw_len,
            "diagnostic span {:?} out of bounds for {raw_len} bytes",
            diagnostic.span
        );
        assert!(!diagnostic.message.is_empty(), "empty diagnostic message");
    }
    for region in document.quarantine() {
        check_quarantine_region(raw_len, region);
    }
    for marker in document.markers() {
        check_marker(raw_len, marker);
    }
    for record in document.discussions() {
        for span in [
            &record.marker_span,
            &record.definition_span,
            &record.metadata_span,
        ] {
            assert!(
                span.start <= span.end && span.end <= raw_len,
                "discussion span {:?} out of bounds for {raw_len} bytes",
                span
            );
        }
    }
}

fn check_quarantine_region(raw_len: usize, region: &QuarantineRegion) {
    assert!(
        region.span.start < region.span.end && region.span.end <= raw_len,
        "quarantine span {:?} out of bounds for {raw_len} bytes",
        region.span
    );
}

fn check_marker(raw_len: usize, marker: &Marker) {
    assert!(
        marker.span.start <= marker.span.end && marker.span.end <= raw_len,
        "marker span {:?} out of bounds for {raw_len} bytes",
        marker.span
    );
    assert_eq!(marker.label, teff_format::marker_label(&marker.id));
}

pub fn has_invalid_utf8(raw: &[u8]) -> bool {
    std::str::from_utf8(raw).is_err()
}

pub fn has_root_mismatch_diagnostic(document: &Document, id: &str) -> bool {
    document.diagnostics().iter().any(|diagnostic| {
        diagnostic.kind == DiagnosticKind::RootMismatch
            && diagnostic.discussion_id.as_deref() == Some(id)
    })
}

pub fn has_root_mismatch_quarantine(document: &Document) -> bool {
    document
        .quarantine()
        .iter()
        .any(|region| region.kind == DiagnosticKind::RootMismatch)
}
