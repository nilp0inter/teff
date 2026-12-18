//! Format parser invariants and valid-fixture mutation oracle.

use std::ops::Range;

use teff_format::{
    Document, RecordHealth, TargetStatus, discussion_root, fragment_sha1, marker_token,
    parse_metadata_xml, verify_discussion_root,
};

use crate::{
    VALID_FIXTURE_FILES, check_span_bounds, has_invalid_utf8, has_root_mismatch_diagnostic,
    has_root_mismatch_quarantine,
};

fn expected_anchor(
    body: &[u8],
    endpoint: usize,
    byte_length: usize,
    expected_sha1: teff_format::Sha1Digest,
) -> (TargetStatus, Option<usize>, Option<teff_format::Sha1Digest>) {
    if endpoint > body.len() || byte_length > endpoint {
        return (TargetStatus::StaleTarget, None, None);
    }
    let start = endpoint - byte_length;
    let Ok(text) = std::str::from_utf8(body) else {
        return (TargetStatus::StaleTarget, None, None);
    };
    if !text.is_char_boundary(start) || !text.is_char_boundary(endpoint) {
        return (TargetStatus::StaleTarget, None, None);
    }
    let selected = &body[start..endpoint];
    let observed = fragment_sha1(selected);
    let status = if observed == expected_sha1 {
        TargetStatus::Synced
    } else {
        TargetStatus::StaleTarget
    };
    (status, Some(selected.len()), Some(observed))
}

/// Total parse invariants for arbitrary input bytes.
pub fn assert_format_invariants(raw: &[u8], document: &Document) {
    assert_eq!(document.raw(), raw, "raw() did not preserve input bytes");
    assert_eq!(
        document.to_bytes(),
        raw,
        "to_bytes() did not preserve input bytes"
    );
    check_span_bounds(raw.len(), document);

    if has_invalid_utf8(raw) {
        assert!(
            !document.is_valid(),
            "invalid UTF-8 input was marked valid"
        );
    }
    if !document.is_valid() {
        assert!(
            !document.quarantine().is_empty(),
            "invalid document has no quarantined region"
        );
    }

    for marker in document.markers() {
        assert!(
            marker.body_offset <= document.body().len(),
            "marker body offset {} exceeds body {}",
            marker.body_offset,
            document.body().len()
        );
    }

    for record in document.discussions() {
        assert_eq!(
            record.stored_root,
            record.to_discussion().root,
            "to_discussion changed stored root for {}",
            record.id
        );

        let discussion = teff_format::Discussion::new(
            record.id.clone(),
            record.occurrence.clone(),
            record.summary.clone(),
            record.anchor.clone(),
            record.events.clone(),
        )
        .unwrap_or_else(|error| {
            panic!(
                "parsed discussion {} cannot be rebuilt canonically: {error}",
                record.id
            )
        });
        let leaves = discussion
            .leaf_bytes()
            .unwrap_or_else(|error| panic!("canonical leaves failed for {}: {error}", record.id));
        assert_eq!(
            record.protected_leaves, leaves,
            "protected leaves differ from canonical leaves for {}",
            record.id
        );
        let refs: Vec<&[u8]> = leaves.iter().map(Vec::as_slice).collect();
        let computed = discussion_root(&refs);
        assert_eq!(
            record.computed_root, computed,
            "computed root differs from leaf Merkle root for {}",
            record.id
        );
        let verified = verify_discussion_root(&refs, record.stored_root);
        assert_eq!(
            record.root_valid, verified,
            "root_valid disagrees with Merkle verification for {}",
            record.id
        );
        assert_eq!(
            record.root_valid,
            record.stored_root == record.computed_root,
            "root_valid disagrees with stored/computed equality for {}",
            record.id
        );
        assert_eq!(
            record.health() == RecordHealth::Bad,
            !record.root_valid,
            "health disagrees with root validity for {}",
            record.id
        );
        if !record.root_valid {
            assert!(
                !document.is_valid(),
                "root-invalid discussion {} was marked valid",
                record.id
            );
            assert!(
                has_root_mismatch_diagnostic(document, &record.id),
                "root-invalid discussion {} lacks RootMismatch diagnostic",
                record.id
            );
            assert!(
                has_root_mismatch_quarantine(document),
                "root-invalid discussion {} lacks RootMismatch quarantine",
                record.id
            );
        }

        let parsed_xml = parse_metadata_xml(&record.canonical_stored_xml).unwrap_or_else(|error| {
            panic!(
                "canonical XML for {} does not round-trip: {error}",
                record.id
            )
        });
        assert_eq!(parsed_xml.occurrence, record.occurrence);
        assert_eq!(parsed_xml.anchor.byte_length, record.anchor.byte_length);
        assert_eq!(
            parsed_xml.anchor.expected_sha1,
            record.anchor.expected_sha1
        );
        assert_eq!(parsed_xml.events, record.events);
        assert_eq!(parsed_xml.stored_root, record.stored_root);

        let marker_raw = raw
            .get(record.marker_span.clone())
            .expect("marker span in bounds");
        assert_eq!(
            marker_raw,
            marker_token(&record.id).as_bytes(),
            "parsed marker span is not the canonical marker token for {}",
            record.id
        );

        let metadata_raw = raw
            .get(record.metadata_span.clone())
            .expect("metadata span in bounds");
        let canonical_xml = record.canonical_stored_xml.as_bytes();
        assert!(
            metadata_raw
                .windows(canonical_xml.len())
                .any(|window| window == canonical_xml),
            "metadata span does not contain canonical XML bytes for {}",
            record.id
        );

        let (expected_status, expected_bytes, expected_sha1) = expected_anchor(
            document.body(),
            record.anchor.marker_endpoint,
            record.anchor.byte_length,
            record.anchor.expected_sha1,
        );
        assert_eq!(
            record.target_status, expected_status,
            "target status disagrees with body selection for {}",
            record.id
        );
        assert_eq!(
            record.observed_selected_bytes, expected_bytes,
            "observed selection length disagrees for {}",
            record.id
        );
        assert_eq!(
            record.observed_sha1, expected_sha1,
            "observed selection digest disagrees for {}",
            record.id
        );
    }

    if document.is_valid() {
        assert!(document.structure_valid(), "valid document not structure_valid");
        assert!(
            document.diagnostics().is_empty(),
            "valid document has diagnostics: {:?}",
            document.diagnostics()
        );
        assert!(
            document.quarantine().is_empty(),
            "valid document has quarantine: {:?}",
            document.quarantine()
        );
        assert!(
            document.discussions().iter().all(|record| record.root_valid),
            "valid document has a root-invalid discussion"
        );
        assert_eq!(
            document.markers().len(),
            document.discussions().len(),
            "valid document has unpaired markers or definitions"
        );
        for marker in document.markers() {
            assert!(
                document.discussion(&marker.id).is_some(),
                "valid document marker {} has no parsed discussion",
                marker.id
            );
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MutationOp {
    Replace,
    Xor,
    Delete,
    Insert,
    Truncate,
}

#[derive(Clone, Copy, Debug)]
pub struct FixtureMutation<'a> {
    pub op: MutationOp,
    pub offset: usize,
    pub payload: &'a [u8],
}

impl MutationOp {
    pub const fn from_index(index: u8) -> Self {
        match index % 5 {
            0 => Self::Replace,
            1 => Self::Xor,
            2 => Self::Delete,
            3 => Self::Insert,
            _ => Self::Truncate,
        }
    }
}

const MAX_INSERT_BYTES: usize = 256;

pub fn apply_fixture_mutation(fixture: &[u8], mutation: &FixtureMutation<'_>) -> Vec<u8> {
    let mut bytes = fixture.to_vec();
    match mutation.op {
        MutationOp::Replace => {
            if let Some(slot) = bytes.get_mut(mutation.offset) {
                *slot = mutation.payload.first().copied().unwrap_or(0);
            }
        }
        MutationOp::Xor => {
            if let Some(slot) = bytes.get_mut(mutation.offset) {
                *slot ^= mutation.payload.first().copied().unwrap_or(0xff);
            }
        }
        MutationOp::Delete => {
            if mutation.offset < bytes.len() {
                bytes.remove(mutation.offset);
            }
        }
        MutationOp::Insert => {
            if mutation.offset <= bytes.len() {
                let end = mutation.payload.len().min(MAX_INSERT_BYTES);
                bytes.splice(
                    mutation.offset..mutation.offset,
                    mutation.payload[..end].iter().copied(),
                );
            }
        }
        MutationOp::Truncate => {
            bytes.truncate(mutation.offset.min(bytes.len()));
        }
    }
    bytes
}

pub fn decode_fixture_mutation(
    data: &[u8],
) -> Option<(&'static str, &'static [u8], FixtureMutation<'_>)> {
    let selector = data.first().copied().unwrap_or(0) as usize;
    let (name, fixture) = VALID_FIXTURE_FILES[selector % VALID_FIXTURE_FILES.len()];
    if fixture.is_empty() {
        return None;
    }
    let op = MutationOp::from_index(data.get(5).copied().unwrap_or(0));
    let raw_offset = if data.len() >= 5 {
        u32::from_le_bytes([data[1], data[2], data[3], data[4]]) as usize
    } else {
        0
    };
    let offset = match op {
        MutationOp::Replace | MutationOp::Xor | MutationOp::Delete => {
            raw_offset % fixture.len()
        }
        MutationOp::Insert | MutationOp::Truncate => raw_offset % (fixture.len() + 1),
    };
    let payload = data.get(6..).unwrap_or(&[]);
    Some((
        name,
        fixture,
        FixtureMutation {
            op,
            offset,
            payload,
        },
    ))
}

struct ProtectedRecord {
    id: String,
    marker: Range<usize>,
    header: Range<usize>,
    metadata: Range<usize>,
}

fn protected_records(fixture: &[u8], document: &Document) -> Vec<ProtectedRecord> {
    document
        .discussions()
        .iter()
        .map(|record| {
            let header_start = record.definition_span.start;
            let header_end = fixture[header_start..]
                .iter()
                .position(|byte| *byte == b'\n')
                .map(|offset| header_start + offset + 1)
                .unwrap_or(record.definition_span.end);
            let mut metadata_end = record.metadata_span.end;
            while metadata_end > record.metadata_span.start
                && matches!(fixture[metadata_end - 1], b'\n' | b'\r')
            {
                metadata_end -= 1;
            }
            ProtectedRecord {
                id: record.id.clone(),
                marker: record.marker_span.clone(),
                header: header_start..header_end,
                metadata: record.metadata_span.start..metadata_end,
            }
        })
        .collect()
}

fn mutation_hits(op: MutationOp, offset: usize, range: &Range<usize>) -> bool {
    match op {
        MutationOp::Replace | MutationOp::Xor | MutationOp::Delete => {
            range.start <= offset && offset < range.end
        }
        MutationOp::Insert => range.start < offset && offset < range.end,
        MutationOp::Truncate => false,
    }
}

/// Applies one mutation to a known-valid fixture and checks the structural,
/// raw-preservation, quarantine, and root-stability invariants.
pub fn check_fixture_mutation(fixture: &[u8], mutation: &FixtureMutation<'_>) {
    let original = Document::parse(fixture);
    assert!(
        original.is_valid(),
        "fixture passed to mutation oracle is not valid: {:?}",
        original.diagnostics()
    );
    assert_format_invariants(fixture, &original);
    let protected = protected_records(fixture, &original);

    let mutated = apply_fixture_mutation(fixture, mutation);
    if mutated == fixture {
        let unchanged = Document::parse(&mutated);
        assert_format_invariants(&mutated, &unchanged);
        assert!(unchanged.is_valid());
        return;
    }

    let document = Document::parse(&mutated);
    assert_format_invariants(&mutated, &document);
    assert_eq!(document.raw(), mutated.as_slice());

    let mut protected_hit = false;
    let mut classified_valid_protected_hit = false;
    for record in original.discussions() {
        let ranges = protected
            .iter()
            .find(|candidate| candidate.id == record.id)
            .expect("protected ranges exist for original record");
        let marker_hit = mutation_hits(mutation.op, mutation.offset, &ranges.marker);
        let header_hit = mutation_hits(mutation.op, mutation.offset, &ranges.header);
        let metadata_hit = mutation_hits(mutation.op, mutation.offset, &ranges.metadata);
        let record_protected_hit = marker_hit || header_hit || metadata_hit;
        protected_hit |= record_protected_hit;

        if let Some(after) = document.discussion(&record.id) {
            if header_hit || metadata_hit {
                if !after.root_valid {
                    assert!(
                        !document.is_valid(),
                        "root-invalid protected mutation produced a valid document for {}",
                        record.id
                    );
                    assert_ne!(
                        after.stored_root, after.computed_root,
                        "stored root equals recomputed root for {} after protected mutation",
                        record.id
                    );
                } else {
                    classified_valid_protected_hit = true;
                }
            } else if !marker_hit {
                assert_eq!(
                    after.stored_root, record.stored_root,
                    "untouched root stored value rotated for {}",
                    record.id
                );
                assert_eq!(
                    after.computed_root, record.computed_root,
                    "untouched root computed value rotated for {}",
                    record.id
                );
                assert_eq!(
                    after.protected_leaves, record.protected_leaves,
                    "untouched protected leaves rotated for {}",
                    record.id
                );
                assert_eq!(
                    after.root_valid, record.root_valid,
                    "untouched root validity rotated for {}",
                    record.id
                );
            } else if after.root_valid {
                // A marker-only edit can move the endpoint or desync the target.
                // It cannot change the protected anchor identity or root.
                classified_valid_protected_hit = true;
                assert_eq!(
                    after.stored_root, record.stored_root,
                    "marker mutation changed stored root for {}",
                    record.id
                );
                assert_eq!(
                    after.computed_root, record.computed_root,
                    "marker mutation changed computed root for {}",
                    record.id
                );
                assert_eq!(
                    after.anchor.expected_sha1, record.anchor.expected_sha1,
                    "marker mutation changed expected digest for {}",
                    record.id
                );
                assert_eq!(
                    after.anchor.byte_length, record.anchor.byte_length,
                    "marker mutation changed byte count for {}",
                    record.id
                );
            }
        } else if document.is_valid() {
            // A valid missing record is a whole-pair deletion, not corruption.
            if record_protected_hit {
                classified_valid_protected_hit = true;
            }
            assert!(
                !document
                    .markers()
                    .iter()
                    .any(|marker| marker.id.as_str() == record.id.as_str()),
                "valid mutation removed only part of the marker/definition pair for {}",
                record.id
            );
        }
    }

    if protected_hit {
        if document.is_valid() {
            assert!(
                classified_valid_protected_hit,
                "valid protected mutation {:?} at offset {} was not classified",
                mutation.op,
                mutation.offset
            );
        } else {
            assert!(
                !document.quarantine().is_empty(),
                "mutation {:?} at offset {} hit a protected region without quarantine",
                mutation.op,
                mutation.offset
            );
        }
    }
}

pub fn run_fixture_mutation(data: &[u8]) {
    let Some((_name, fixture, mutation)) = decode_fixture_mutation(data) else {
        return;
    };
    check_fixture_mutation(fixture, &mutation);
}
