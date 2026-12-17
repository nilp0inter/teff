use teff_format::{
    ANCHOR_LEAF_DOMAIN, Anchor, CodecError, DISCUSSION_ID_LEAF_DOMAIN, DiagnosticKind, Discussion,
    DiscussionId, Document, EVENT_LEAF_DOMAIN, EventElement, OccurrenceId, ProposalFields,
    RecordHealth, RecoveryError, SCHEMA_LEAF_DOMAIN, SUMMARY_LEAF_DOMAIN, Sha1Digest,
    TEFF_REVIEW_SCHEMA, TEFF_REVIEW_SCHEMA_VERSION, TargetStatus, anchor_leaf,
    canonical_discussion_leaves, discussion_id_leaf, discussion_root, encode, event_leaf,
    fragment_sha1, is_canonical_uuid_v7, parse_metadata_xml, schema_leaf, summary_leaf,
    validate_id, validate_occurrence, verify_discussion_root,
};

const A1: &str = "0190a5e0-0000-7000-8000-0000000000a1";
const A1_OCC: &str = "0190a5e0-0000-7000-8000-0000000000c1";
const B2: &str = "0190a5e0-0000-7000-8000-0000000000b2";
const B2_OCC: &str = "0190a5e0-0000-7000-8000-0000000000c2";
const E1: &str = "0190a5e0-0000-7000-8000-0000000000e1";
const E2: &str = "0190a5e0-0000-7000-8000-0000000000e2";
const E3: &str = "0190a5e0-0000-7000-8000-0000000000e3";
const E4: &str = "0190a5e0-0000-7000-8000-0000000000e4";
const F1: &str = "0190a5e0-0000-7000-8000-0000000000f1";
const STALE: &str = "0190a5e0-0000-7000-8000-000000000031";
const ROOTBAD: &str = "0190a5e0-0000-7000-8000-000000000041";
const GHOST: &str = "0190a5e0-0000-7000-8000-000000000021";
const DUP: &str = "0190a5e0-0000-7000-8000-000000000051";
const BAD: &str = "0190a5e0-0000-7000-8000-000000000061";
const LEAK: &str = "0190a5e0-0000-7000-8000-000000000081";
const LEAK_E1: &str = "0190a5e0-0000-7000-8000-0000000000ea";
const LEAK_E2: &str = "0190a5e0-0000-7000-8000-0000000000eb";
const LEAK_OCC: &str = "0190a5e0-0000-7000-8000-0000000000c8";
const MOVE: &str = "0190a5e0-0000-7000-8000-000000000091";
const MOVE_OCC: &str = "0190a5e0-0000-7000-8000-0000000000c9";
const WS: &str = "0190a5e0-0000-7000-8000-0000000000d1";
const WS_OCC: &str = "0190a5e0-0000-7000-8000-0000000000ca";
const PRE: &str = "0190a5e0-0000-7000-8000-0000000000f6";
const PRE_OCC: &str = "0190a5e0-0000-7000-8000-0000000000cb";
const PROPOSAL_ID: &str = "0190a5e0-0000-7000-8000-0000000000b1";
const PROPOSAL_EVENT: &str = "0190a5e0-0000-7000-8000-0000000000ef";
const PROPOSAL_VERSION_ID: &str = "0190a5e0-0000-7000-8000-0000000000f2";
const PROPOSAL_OCC: &str = "0190a5e0-0000-7000-8000-0000000000cc";
const SHARED_D2: &str = "0190a5e0-0000-7000-8000-0000000000d2";
const SHARED_D3: &str = "0190a5e0-0000-7000-8000-0000000000d3";
const SHARED_OCC: &str = "0190a5e0-0000-7000-8000-0000000000cd";
const TEST_ID: &str = "0190a5e0-0000-7000-8000-0000000000aa";
const TEST_OCC: &str = "0190a5e0-0000-7000-8000-0000000000c0";
const TEST_E1: &str = "0190a5e0-0000-7000-8000-0000000000e0";
const TEST_E2: &str = "0190a5e0-0000-7000-8000-0000000000f0";
const UTF8_ID: &str = "0190a5e0-0000-7000-8000-0000000000f4";
const UTF8_OCC: &str = "0190a5e0-0000-7000-8000-0000000000ce";
const UTF8_EVENT: &str = "0190a5e0-0000-7000-8000-0000000000f5";

const VALID: &[u8] = include_bytes!("fixtures/valid.md");
const STALE_TARGET: &[u8] = include_bytes!("fixtures/stale-target.md");
const ROOT_MISMATCH: &[u8] = include_bytes!("fixtures/root-mismatch.md");
const ORPHAN_MARKER: &[u8] = include_bytes!("fixtures/orphan-marker.md");
const DUPLICATE_MARKER: &[u8] = include_bytes!("fixtures/duplicate-marker.md");
const MALFORMED_XML: &[u8] = include_bytes!("fixtures/malformed-xml.md");
const AMBIGUOUS_BOUNDARIES: &[u8] = include_bytes!("fixtures/ambiguous-boundaries.md");
const ATTRIBUTE_ONLY_LEAKAGE: &[u8] = include_bytes!("fixtures/attribute-only-leakage.md");
const MARKER_MOVE: &[u8] = include_bytes!("fixtures/marker-move.md");
const EXTERNAL_WHITESPACE: &[u8] = include_bytes!("fixtures/external-whitespace.md");
const EXTERNAL_INSERTION: &[u8] = include_bytes!("fixtures/external-insertion-before-selection.md");
const PROPOSAL_VERSION: &[u8] = include_bytes!("fixtures/proposal-version.md");
const SHARED_OCCURRENCE: &[u8] = include_bytes!("fixtures/shared-occurrence.md");

fn valid_body() -> Vec<u8> {
    format!("First claim[^teff-{B2}]. Café[^teff-{A1}].\n").into_bytes()
}

fn marker(id: &str) -> String {
    format!("[^teff-{id}]")
}

fn definition(id: &str, summary: &str) -> String {
    format!("[^teff-{id}]: {summary}")
}

fn leaf_refs(leaves: &[Vec<u8>]) -> Vec<&[u8]> {
    leaves.iter().map(Vec::as_slice).collect()
}

fn root_of(leaves: &[Vec<u8>]) -> Sha1Digest {
    discussion_root(&leaf_refs(leaves))
}

fn verify_of(leaves: &[Vec<u8>], expected: Sha1Digest) -> bool {
    verify_discussion_root(&leaf_refs(leaves), expected)
}

fn anchor(bytes: usize, fragment: &[u8]) -> Anchor {
    Anchor::new(0, bytes, fragment_sha1(fragment))
}

fn occurrence(id: &str) -> OccurrenceId {
    OccurrenceId::parse(id).unwrap()
}

fn discussion_id(id: &str) -> DiscussionId {
    DiscussionId::parse(id).unwrap()
}

fn event(id: &str, attrs: &[(&str, &str)]) -> EventElement {
    let mut all = vec![("id".to_string(), id.to_string())];
    all.extend(
        attrs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string())),
    );
    EventElement::new("teff-event", all).unwrap()
}

fn discuss(
    id: &str,
    occurrence: &str,
    summary: &str,
    selection: Anchor,
    events: Vec<EventElement>,
) -> Discussion {
    Discussion::new(id, occurrence, summary, selection, events).unwrap()
}

fn xml_line(raw: &[u8]) -> String {
    let text = std::str::from_utf8(raw).unwrap();
    text.lines()
        .find(|line| line.trim_start().starts_with("<teff-review"))
        .unwrap()
        .trim_start()
        .to_string()
}

fn xml_escape_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn canonical_event_bytes(element: &EventElement) -> Vec<u8> {
    let mut attrs = String::new();
    for (key, value) in &element.attributes {
        attrs.push_str(&format!(" {key}=\"{}\"", xml_escape_attr(value)));
    }
    format!("<{}{}></{}>", element.name, attrs, element.name).into_bytes()
}

fn a1_events() -> Vec<EventElement> {
    vec![
        event(
            E1,
            &[
                ("kind", "comment"),
                ("actor", "alice"),
                ("text", "Keep the Café wording."),
            ],
        ),
        event(E2, &[("kind", "state"), ("value", "open")]),
        EventElement::proposal(
            E3,
            F1,
            3,
            5,
            fragment_sha1("Café".as_bytes()),
            "Keep **Café** wording.",
        )
        .unwrap(),
    ]
}

#[test]
fn uuidv7_ids_and_occurrences_are_strictly_validated() {
    for valid in [A1, A1_OCC, B2, E1, F1, SHARED_OCC, TEST_ID] {
        assert!(is_canonical_uuid_v7(valid), "{valid}");
        assert!(validate_id(valid).is_ok());
        assert!(validate_occurrence(valid).is_ok());
    }
    let invalid = [
        "",
        "a1",
        "1",
        "0190a5e0-0000-4000-8000-000000000001", // v4
        "0190a5e0-0000-7000-0000-000000000001", // v7 version, non-RFC4122 variant
        "0190A5E0-0000-7000-8000-0000000000A1", // uppercase
        "0190a5e00000700080000000000000a1",     // hyphenless
        " 0190a5e0-0000-7000-8000-0000000000a1",
        "0190a5e0-0000-7000-8000-0000000000a1 ",
    ];
    for invalid in invalid {
        assert!(!is_canonical_uuid_v7(invalid), "{invalid:?}");
        assert!(validate_id(invalid).is_err());
        assert!(validate_occurrence(invalid).is_err());
    }
    assert!(matches!(
        EventElement::new("teff-event", vec![("id".into(), "1".into())]),
        Err(CodecError::InvalidEvent(_))
    ));
    assert!(matches!(
        Discussion::new("a1", A1_OCC, "Bad id.", anchor(0, b""), vec![]),
        Err(CodecError::InvalidId(_))
    ));
    assert!(matches!(
        Discussion::new(A1, "not-a-uuid", "Bad occurrence.", anchor(0, b""), vec![]),
        Err(CodecError::InvalidOccurrence(_))
    ));
}

#[test]
fn valid_fixture_round_trips_and_is_canonical() {
    let doc = Document::parse(VALID);
    assert!(doc.is_valid(), "{:?}", doc.diagnostics());
    assert_eq!(doc.to_bytes(), VALID);
    assert_eq!(doc.raw(), VALID);
    assert!(doc.diagnostics().is_empty());
    assert!(doc.quarantine().is_empty());
    assert_eq!(doc.body(), b"First claim. Caf\xc3\xa9.\n");

    let ids: Vec<&str> = doc
        .discussions()
        .iter()
        .map(|record| record.id.as_str())
        .collect();
    assert_eq!(ids, [A1, B2]);
    for record in doc.discussions() {
        assert!(record.root_valid);
        assert_eq!(record.target_status, TargetStatus::Synced);
        assert_eq!(record.health(), RecordHealth::Clean);
        assert_eq!(record.computed_root, record.stored_root);
        assert!(verify_of(&record.protected_leaves, record.stored_root));
        assert_eq!(record.computed_root, root_of(&record.protected_leaves));
        let refs = leaf_refs(&record.protected_leaves);
        assert_eq!(record.computed_root, discussion_root(&refs));
        assert_eq!(record.protected_leaves.len(), 4 + record.events.len());
        assert!(
            record
                .canonical_stored_xml
                .starts_with("<teff-review version=\"1\" root=\"")
        );
        assert!(record.canonical_stored_xml.ends_with("</teff-review>"));
        assert!(!record.canonical_stored_xml.contains("/>"));
        assert!(!record.canonical_stored_xml.contains("<teff-review id="));
    }

    let a1 = doc.discussion(A1).unwrap();
    assert_eq!(a1.occurrence, A1_OCC);
    assert_eq!(a1.summary, "Summary for **A1**: keep Café wording.");
    assert_eq!(a1.anchor.byte_length, 5);
    assert_eq!(a1.anchor.expected_sha1, fragment_sha1("Café".as_bytes()));
    assert_eq!(a1.observed_sha1, Some(a1.anchor.expected_sha1));
    assert_eq!(a1.observed_selected_bytes, Some(5));
    assert_eq!(a1.anchor.marker_endpoint, doc.markers()[1].body_offset);
    assert_eq!(a1.events, a1_events());
    assert_eq!(
        a1.events[2].proposal_fields().unwrap(),
        Some(ProposalFields {
            version: F1.into(),
            revision: 3,
            bytes: 5,
            sha1: fragment_sha1("Café".as_bytes()),
            replacement: "Keep **Café** wording.".into(),
        })
    );

    // Canonical leaf order: schema, discussion ID, summary, anchor+occurrence, events.
    assert_eq!(a1.protected_leaves.len(), 7);
    assert_eq!(
        a1.protected_leaves[0],
        schema_leaf(TEFF_REVIEW_SCHEMA_VERSION)
    );
    assert_eq!(
        a1.protected_leaves[0],
        [
            SCHEMA_LEAF_DOMAIN.to_vec(),
            TEFF_REVIEW_SCHEMA.as_bytes().to_vec(),
            TEFF_REVIEW_SCHEMA_VERSION.to_be_bytes().to_vec(),
        ]
        .concat()
    );
    assert_eq!(
        a1.protected_leaves[1],
        discussion_id_leaf(discussion_id(A1))
    );
    let mut expected_id = DISCUSSION_ID_LEAF_DOMAIN.to_vec();
    expected_id.extend_from_slice(discussion_id(A1).as_bytes());
    assert_eq!(a1.protected_leaves[1], expected_id);
    assert_eq!(a1.protected_leaves[2], summary_leaf(a1.summary.as_bytes()));
    assert_eq!(
        a1.protected_leaves[2],
        [SUMMARY_LEAF_DOMAIN, a1.summary.as_bytes()].concat()
    );
    assert_eq!(
        a1.protected_leaves[3],
        anchor_leaf(occurrence(&a1.occurrence), &a1.anchor)
    );
    let mut expected_anchor = Vec::new();
    expected_anchor.extend_from_slice(ANCHOR_LEAF_DOMAIN);
    expected_anchor.extend_from_slice(occurrence(&a1.occurrence).as_bytes());
    expected_anchor.extend_from_slice(&5u64.to_be_bytes());
    expected_anchor.extend_from_slice(a1.anchor.expected_sha1.as_bytes());
    assert_eq!(a1.protected_leaves[3], expected_anchor);
    for (index, expected) in a1.events.iter().enumerate() {
        let canonical = canonical_event_bytes(expected);
        assert_eq!(a1.protected_leaves[index + 4], event_leaf(&canonical));
    }
    let b2 = doc.discussion(B2).unwrap();
    assert_eq!(b2.occurrence, B2_OCC);
    assert_eq!(b2.summary, "Summary for B2: verify **claim**.");
    assert_eq!(b2.anchor.byte_length, 11);
    assert_eq!(b2.anchor.expected_sha1, fragment_sha1(b"First claim"));

    // Markers are adjacent and in body order; definitions are sorted at end.
    let markers: Vec<&str> = doc
        .markers()
        .iter()
        .map(|marker| marker.id.as_str())
        .collect();
    assert_eq!(markers, [B2, A1]);
    let raw = std::str::from_utf8(VALID).unwrap();
    assert!(raw.contains(&format!("First claim{}", marker(B2))));
    assert!(raw.contains(&format!("Café{}", marker(A1))));
    assert!(raw.find(&definition(A1, "")).unwrap() < raw.find(&definition(B2, "")).unwrap());
    assert!(raw.ends_with("</details>\n"));
    assert!(raw.contains("<teff-review version=\"1\" root=\""));
    assert!(!raw.contains("<teff-review id="));
    assert!(raw.contains(&format!(
        "{}: Summary for **A1**: keep Café wording.\n\n    <details>\n    <summary>Teff metadata</summary>\n    <teff-review version=\"1\" root=\"",
        format_args!("[^teff-{A1}]")
    )));
    assert!(raw.contains(&format!(
        "<teff-anchor occurrence=\"{A1_OCC}\" bytes=\"5\" sha1=\"7d640861339732865c0b8115ba34f943e54fd3d4\"></teff-anchor><teff-event id=\"{E1}\" kind=\"comment\" actor=\"alice\" text=\"Keep the Café wording.\"></teff-event><teff-event id=\"{E2}\" kind=\"state\" value=\"open\"></teff-event><teff-event id=\"{E3}\" kind=\"propose\" version=\"{F1}\" revision=\"3\" bytes=\"5\" sha1=\"7d640861339732865c0b8115ba34f943e54fd3d4\" replacement=\"Keep **Café** wording.\"></teff-event></teff-review>"
    )));

    // Public Markdown keeps markers and human summaries but no hidden metadata.
    let public = String::from_utf8(doc.public_markdown()).unwrap();
    assert!(public.contains(&format!("First claim{}", marker(B2))));
    assert!(public.contains("Summary for **A1**"));
    assert!(!public.contains("<details>"));
    assert!(!public.contains("teff-review"));
    assert!(!public.contains("occurrence="));
    assert!(!public.contains("version=\"1\""));
    assert!(!public.contains("alice"));
    assert!(!public.contains("teff-event"));

    // Encode is canonical and sorts definitions even when records are supplied reversed.
    let reversed: Vec<Discussion> = doc
        .discussions()
        .iter()
        .rev()
        .map(|record| record.to_discussion())
        .collect();
    let encoded = encode(&valid_body(), &reversed).unwrap();
    assert_eq!(encoded, VALID);
    let reparsed = Document::parse(&encoded);
    assert!(reparsed.is_valid());
    assert_eq!(reparsed, doc);
}

#[test]
fn stale_target_fixture_is_valid_but_desynchronized() {
    let doc = Document::parse(STALE_TARGET);
    assert!(doc.is_valid());
    assert!(doc.diagnostics().is_empty());
    assert!(doc.quarantine().is_empty());
    let record = doc.discussion(STALE).unwrap();
    assert!(record.root_valid);
    assert_eq!(record.target_status, TargetStatus::StaleTarget);
    assert_eq!(record.health(), RecordHealth::Desync);
    assert_eq!(record.observed_selected_bytes, Some(7));
    assert_ne!(record.observed_sha1, Some(record.anchor.expected_sha1));
    assert_eq!(doc.to_bytes(), STALE_TARGET);
}

#[test]
fn root_mismatch_is_quarantined_and_never_legitimized() {
    let doc = Document::parse(ROOT_MISMATCH);
    assert!(!doc.is_valid());
    assert_eq!(doc.to_bytes(), ROOT_MISMATCH);
    let record = doc.discussion(ROOTBAD).unwrap();
    assert!(!record.root_valid);
    assert_ne!(record.computed_root, record.stored_root);
    assert_eq!(
        record.stored_root.to_hex(),
        "0000000000000000000000000000000000000000"
    );
    assert_eq!(record.health(), RecordHealth::Bad);
    assert_eq!(record.target_status, TargetStatus::Synced);
    assert!(!verify_of(&record.protected_leaves, record.stored_root));
    assert!(
        doc.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::RootMismatch)
    );
    let region = doc
        .quarantine()
        .iter()
        .find(|region| region.kind == DiagnosticKind::RootMismatch)
        .unwrap();
    assert!(
        ROOT_MISMATCH[region.span.clone()].starts_with(format!("[^teff-{ROOTBAD}]: ").as_bytes())
    );

    let xml = xml_line(ROOT_MISMATCH);
    let parsed = parse_metadata_xml(&xml).unwrap();
    assert_eq!(parsed.occurrence, "0190a5e0-0000-7000-8000-0000000000c4");
    assert_eq!(
        parsed.stored_root.to_hex(),
        "0000000000000000000000000000000000000000"
    );
    assert_ne!(parsed.stored_root, record.computed_root);

    let invalid = record.to_discussion();
    assert!(!invalid.root_valid());
    let error = encode(
        format!("Claim{}.\n", marker(ROOTBAD)).as_bytes(),
        &[invalid],
    )
    .unwrap_err();
    assert!(matches!(error, CodecError::RootMismatch(_)));
}

#[test]
fn orphan_and_duplicate_markers_are_invalid_and_quarantined() {
    let orphan = Document::parse(ORPHAN_MARKER);
    assert!(!orphan.is_valid());
    assert!(
        orphan
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::OrphanMarker
                && diagnostic.discussion_id.as_deref() == Some(GHOST))
    );
    let orphan_token = marker(GHOST);
    let region = orphan
        .quarantine()
        .iter()
        .find(|region| &ORPHAN_MARKER[region.span.clone()] == orphan_token.as_bytes())
        .unwrap();
    assert_eq!(&ORPHAN_MARKER[region.span.clone()], orphan_token.as_bytes());
    assert_eq!(orphan.to_bytes(), ORPHAN_MARKER);
    assert!(orphan.discussions().is_empty());

    let duplicate = Document::parse(DUPLICATE_MARKER);
    assert!(!duplicate.is_valid());
    let duplicate_diags = duplicate
        .diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.kind == DiagnosticKind::DuplicateMarker)
        .count();
    assert_eq!(duplicate_diags, 2);
    let dup_token = marker(DUP);
    assert!(
        duplicate
            .quarantine()
            .iter()
            .any(|region| &DUPLICATE_MARKER[region.span.clone()] == dup_token.as_bytes())
    );
    assert_eq!(duplicate.to_bytes(), DUPLICATE_MARKER);
    assert!(duplicate.discussions().is_empty());
}

#[test]
fn malformed_xml_is_quarantined_not_repaired() {
    let doc = Document::parse(MALFORMED_XML);
    assert!(!doc.is_valid());
    assert!(
        doc.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::MalformedXml)
    );
    let region = doc
        .quarantine()
        .iter()
        .find(|region| region.kind == DiagnosticKind::MalformedXml)
        .unwrap();
    let raw_region = &MALFORMED_XML[region.span.clone()];
    assert!(raw_region.starts_with(format!("[^teff-{BAD}]: ").as_bytes()));
    assert!(
        raw_region
            .windows(b"</teff-wrong>".len())
            .any(|window| window == b"</teff-wrong>")
    );
    assert_eq!(doc.to_bytes(), MALFORMED_XML);
    assert!(doc.discussions().is_empty());
    let xml = xml_line(MALFORMED_XML);
    assert!(parse_metadata_xml(&xml).is_err());
}

#[test]
fn ambiguous_boundaries_are_read_only_and_quarantined() {
    let doc = Document::parse(AMBIGUOUS_BOUNDARIES);
    assert!(!doc.is_valid());
    assert!(
        doc.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::AmbiguousBoundary)
    );
    assert!(!doc.quarantine().is_empty());
    assert_eq!(doc.to_bytes(), AMBIGUOUS_BOUNDARIES);
    assert!(doc.discussions().is_empty());

    let text = String::from_utf8(VALID.to_vec()).unwrap();
    let hidden = text.replacen(
        &format!("First claim{}", marker(B2)),
        &format!("First claim `{}`", marker(B2)),
        1,
    );
    let doc = Document::parse(hidden.as_bytes());
    assert!(!doc.is_valid());
    assert!(
        doc.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::AmbiguousBoundary)
    );
    assert_eq!(doc.to_bytes(), hidden.as_bytes());
}

#[test]
fn attribute_only_leakage_and_metadata_edits() {
    let doc = Document::parse(ATTRIBUTE_ONLY_LEAKAGE);
    assert!(doc.is_valid(), "{:?}", doc.diagnostics());
    let raw = std::str::from_utf8(ATTRIBUTE_ONLY_LEAKAGE).unwrap();
    assert!(raw.contains("CANARY-TEFF-7e1c9b"));
    assert!(raw.contains("**hidden-claim**"));
    let public = String::from_utf8(doc.public_markdown()).unwrap();
    assert!(public.contains(&format!("Leak check{}", marker(LEAK))));
    assert!(public.contains("Public summary only; no machine metadata."));
    for forbidden in [
        "CANARY-TEFF-7e1c9b",
        "hidden-claim",
        "should-not-leak",
        "<details>",
        "<summary>",
        "teff-event",
        "teff-review",
        "occurrence=",
        "root=",
    ] {
        assert!(
            !public.contains(forbidden),
            "leaked {forbidden:?} into {public}"
        );
    }
    let record = doc.discussion(LEAK).unwrap();
    assert_eq!(record.occurrence, LEAK_OCC);
    assert_eq!(
        record.events,
        vec![
            event(
                LEAK_E1,
                &[
                    ("kind", "note"),
                    ("label", "**hidden-claim**"),
                    ("token", "CANARY-TEFF-7e1c9b"),
                ]
            ),
            event(LEAK_E2, &[("kind", "note"), ("text", "should-not-leak")]),
        ]
    );

    let mut edited = record.to_discussion();
    edited.events[0].attributes[3].1 = "CHANGED".into();
    edited.recompute_root().unwrap();
    let edited_raw = encode(
        format!("Leak check{}.\n", marker(LEAK)).as_bytes(),
        &[edited.clone()],
    )
    .unwrap();
    let edited_doc = Document::parse(&edited_raw);
    assert!(edited_doc.is_valid());
    assert_ne!(
        edited_doc.discussion(LEAK).unwrap().stored_root,
        record.stored_root
    );
    assert_eq!(edited_doc.public_markdown(), doc.public_markdown());
    assert_ne!(
        edited_doc.discussion(LEAK).unwrap().protected_leaves[4],
        record.protected_leaves[4]
    );

    let text_node = raw.replacen("</teff-event>", "LEAKED-TEXT-NODE</teff-event>", 1);
    let bad = Document::parse(text_node.as_bytes());
    assert!(!bad.is_valid());
    assert!(
        bad.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::XmlTextNotAllowed)
    );
    assert_eq!(bad.to_bytes(), text_node.as_bytes());

    let event2 = format!(
        "<teff-event id=\"{LEAK_E2}\" kind=\"note\" text=\"should-not-leak\"></teff-event>"
    );
    let self_closing = raw.replacen(
        &format!(">{event2}"),
        &format!("><teff-event id=\"{LEAK_E2}\" kind=\"note\" text=\"should-not-leak\"/>"),
        1,
    );
    assert_ne!(self_closing, raw);
    let bad = Document::parse(self_closing.as_bytes());
    assert!(!bad.is_valid());
    assert!(
        bad.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::ImplicitClosingTag)
    );
    assert_eq!(bad.to_bytes(), self_closing.as_bytes());

    let formatting = raw.replacen(
        &format!("<teff-event id=\"{LEAK_E1}\""),
        &format!("<teff-event  id=\"{LEAK_E1}\""),
        1,
    );
    let bad = Document::parse(formatting.as_bytes());
    assert!(!bad.is_valid());
    assert!(
        bad.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::NonCanonicalXml)
    );
    assert_eq!(bad.to_bytes(), formatting.as_bytes());

    let inter_element_space = raw.replacen(
        "></teff-anchor><teff-event",
        "></teff-anchor> <teff-event",
        1,
    );
    let bad = Document::parse(inter_element_space.as_bytes());
    assert!(!bad.is_valid());
    assert!(bad.diagnostics().iter().any(|diagnostic| {
        matches!(
            diagnostic.kind,
            DiagnosticKind::XmlTextNotAllowed | DiagnosticKind::NonCanonicalXml
        )
    }));
    assert_eq!(bad.to_bytes(), inter_element_space.as_bytes());

    let reordered = raw.replacen(
        "kind=\"note\" label=\"**hidden-claim**\"",
        "label=\"**hidden-claim**\" kind=\"note\"",
        1,
    );
    let bad = Document::parse(reordered.as_bytes());
    assert!(!bad.is_valid());
    assert!(
        bad.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::RootMismatch)
    );
    assert_eq!(bad.to_bytes(), reordered.as_bytes());

    let event1 = format!(
        "<teff-event id=\"{LEAK_E1}\" kind=\"note\" label=\"**hidden-claim**\" token=\"CANARY-TEFF-7e1c9b\"></teff-event>"
    );
    let unsorted = raw.replacen(
        &format!("{event1}{event2}"),
        &format!("{event2}{event1}"),
        1,
    );
    assert_ne!(unsorted, raw);
    let bad = Document::parse(unsorted.as_bytes());
    assert!(!bad.is_valid());
    assert!(
        bad.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::UnsortedEvents)
    );
    assert_eq!(bad.to_bytes(), unsorted.as_bytes());

    let duplicate_event = raw.replacen(
        &format!("<teff-event id=\"{LEAK_E2}\""),
        &format!("<teff-event id=\"{LEAK_E1}\""),
        1,
    );
    let bad = Document::parse(duplicate_event.as_bytes());
    assert!(!bad.is_valid());
    assert!(
        bad.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::DuplicateEvent)
    );
    assert_eq!(bad.to_bytes(), duplicate_event.as_bytes());

    let missing_id = raw.replacen(&format!("<teff-event id=\"{LEAK_E1}\" "), "<teff-event ", 1);
    let bad = Document::parse(missing_id.as_bytes());
    assert!(!bad.is_valid());
    assert_eq!(bad.to_bytes(), missing_id.as_bytes());
}

#[test]
fn marker_move_between_identical_fragments_is_not_distinguishable() {
    let doc = Document::parse(MARKER_MOVE);
    assert!(doc.is_valid(), "{:?}", doc.diagnostics());
    let record = doc.discussion(MOVE).unwrap();
    assert!(record.root_valid);
    assert_eq!(record.occurrence, MOVE_OCC);
    assert_eq!(record.anchor.byte_length, 5);
    assert_eq!(record.anchor.expected_sha1, fragment_sha1(b"allow"));
    assert_eq!(record.target_status, TargetStatus::Synced);
    assert_eq!(record.health(), RecordHealth::Clean);
    assert_eq!(record.observed_selected_bytes, Some(5));
    assert_eq!(doc.to_bytes(), MARKER_MOVE);

    let original_body = format!("allow or allow{}.\n", marker(MOVE));
    let original_raw = encode(original_body.as_bytes(), &[record.to_discussion()]).unwrap();
    let original = Document::parse(&original_raw);
    assert!(original.is_valid(), "{:?}", original.diagnostics());
    let original_record = original.discussion(MOVE).unwrap();
    assert_eq!(original_record.stored_root, record.stored_root);
    assert_eq!(original_record.computed_root, record.computed_root);
    assert_eq!(
        original_record.anchor.byte_length,
        record.anchor.byte_length
    );
    assert_eq!(
        original_record.anchor.expected_sha1,
        record.anchor.expected_sha1
    );
    assert_ne!(
        original_record.anchor.marker_endpoint,
        record.anchor.marker_endpoint
    );
    assert_eq!(
        anchor_leaf(
            occurrence(&original_record.occurrence),
            &original_record.anchor
        ),
        anchor_leaf(occurrence(&record.occurrence), &record.anchor)
    );
    assert_eq!(original_record.protected_leaves, record.protected_leaves);
    assert_eq!(original_record.events, record.events);
    assert_eq!(original_record.occurrence, record.occurrence);
    assert_eq!(original_record.summary, record.summary);
    assert_eq!(original_record.target_status, TargetStatus::Synced);
    assert_eq!(original_record.health(), RecordHealth::Clean);
    assert_eq!(original_record.observed_sha1, record.observed_sha1);
    assert_eq!(
        original_record.observed_selected_bytes,
        record.observed_selected_bytes
    );
    assert!(original.diagnostics().is_empty());
    assert!(original.quarantine().is_empty());
    assert_ne!(original.markers()[0].span, doc.markers()[0].span);
    assert_ne!(
        original.markers()[0].body_offset,
        doc.markers()[0].body_offset
    );
    assert_eq!(original.to_bytes(), original_raw);
}

#[test]
fn external_insertion_before_selection_stays_intact_and_synced() {
    let doc = Document::parse(EXTERNAL_INSERTION);
    assert!(doc.is_valid(), "{:?}", doc.diagnostics());
    assert!(doc.quarantine().is_empty());
    let record = doc.discussion(PRE).unwrap();
    assert!(record.root_valid);
    assert_eq!(record.occurrence, PRE_OCC);
    assert_eq!(record.target_status, TargetStatus::Synced);
    assert_eq!(record.health(), RecordHealth::Clean);
    assert_eq!(record.anchor.byte_length, 5);
    assert_eq!(record.anchor.expected_sha1, fragment_sha1(b"Claim"));
    assert_eq!(doc.to_bytes(), EXTERNAL_INSERTION);

    let without_prefix = encode(
        format!("Claim{}.\n", marker(PRE)).as_bytes(),
        &[record.to_discussion()],
    )
    .unwrap();
    let plain = Document::parse(&without_prefix);
    assert!(plain.is_valid(), "{:?}", plain.diagnostics());
    let plain_record = plain.discussion(PRE).unwrap();
    assert_eq!(plain_record.protected_leaves, record.protected_leaves);
    assert_eq!(plain_record.stored_root, record.stored_root);
    assert_eq!(plain_record.computed_root, record.computed_root);
    assert_eq!(plain_record.anchor.byte_length, record.anchor.byte_length);
    assert_eq!(
        plain_record.anchor.expected_sha1,
        record.anchor.expected_sha1
    );
    assert_ne!(
        plain_record.anchor.marker_endpoint,
        record.anchor.marker_endpoint
    );
    assert_eq!(
        anchor_leaf(occurrence(&plain_record.occurrence), &plain_record.anchor),
        anchor_leaf(occurrence(&record.occurrence), &record.anchor)
    );
    assert_eq!(plain_record.target_status, TargetStatus::Synced);
    assert_eq!(plain_record.health(), RecordHealth::Clean);
    assert_eq!(plain_record.observed_sha1, record.observed_sha1);
    assert_ne!(plain.markers()[0].span, doc.markers()[0].span);
    assert_ne!(plain.markers()[0].body_offset, doc.markers()[0].body_offset);
}

#[test]
fn external_markdown_whitespace_is_preserved_but_xml_formatting_is_detected() {
    let doc = Document::parse(EXTERNAL_WHITESPACE);
    assert!(doc.is_valid(), "{:?}", doc.diagnostics());
    let record = doc.discussion(WS).unwrap();
    assert!(record.root_valid);
    assert_eq!(record.occurrence, WS_OCC);
    assert_eq!(record.target_status, TargetStatus::Synced);
    assert_eq!(doc.to_bytes(), EXTERNAL_WHITESPACE);
    let canonical = encode(
        format!("Space{}.\n", marker(WS)).as_bytes(),
        &[record.to_discussion()],
    )
    .unwrap();
    let canonical_doc = Document::parse(&canonical);
    assert_eq!(
        canonical_doc.discussion(WS).unwrap().protected_leaves,
        record.protected_leaves
    );
    assert_eq!(
        canonical_doc.discussion(WS).unwrap().stored_root,
        record.stored_root
    );

    let text = String::from_utf8(VALID.to_vec()).unwrap();
    let b2_def = format!("\n\n[^teff-{B2}]: ");
    let spacey = text.replacen(&b2_def, &format!("\n\n   \n\n[^teff-{B2}]: "), 1) + "\n";
    let spaced_doc = Document::parse(spacey.as_bytes());
    assert!(spaced_doc.is_valid(), "{:?}", spaced_doc.diagnostics());
    assert_eq!(spaced_doc.to_bytes(), spacey.as_bytes());
    assert_eq!(
        spaced_doc.discussion(A1).unwrap().protected_leaves,
        valid_a1_leaves()
    );

    let summary_changed = text.replacen("Summary for **A1**", "Summary for  **A1**", 1);
    let bad = Document::parse(summary_changed.as_bytes());
    assert!(!bad.is_valid());
    assert!(
        bad.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::RootMismatch)
    );
    assert_eq!(bad.to_bytes(), summary_changed.as_bytes());

    let attribute_changed = text.replacen("actor=\"alice\"", "actor=\"bob\"", 1);
    let bad = Document::parse(attribute_changed.as_bytes());
    assert!(!bad.is_valid());
    assert!(
        bad.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::RootMismatch)
    );
    assert_eq!(bad.to_bytes(), attribute_changed.as_bytes());

    let xml_whitespace = text.replacen(
        "></teff-anchor><teff-event",
        "></teff-anchor> <teff-event",
        1,
    );
    let bad = Document::parse(xml_whitespace.as_bytes());
    assert!(!bad.is_valid());
    assert!(bad.diagnostics().iter().any(|diagnostic| {
        matches!(
            diagnostic.kind,
            DiagnosticKind::XmlTextNotAllowed | DiagnosticKind::NonCanonicalXml
        )
    }));
    assert_eq!(bad.to_bytes(), xml_whitespace.as_bytes());
    assert!(!bad.quarantine().is_empty());
}

fn valid_a1_leaves() -> Vec<Vec<u8>> {
    Document::parse(VALID)
        .discussion(A1)
        .unwrap()
        .protected_leaves
        .clone()
}

#[test]
fn anchors_count_utf8_bytes_and_reject_split_boundaries() {
    let doc = Document::parse(VALID);
    let a1 = doc.discussion(A1).unwrap();
    assert_eq!(a1.anchor.byte_length, 5);
    assert_eq!(a1.observed_selected_bytes, Some(5));
    assert_eq!("Café".len(), 5);
    assert_eq!("Café".chars().count(), 4);

    let split_boundary = discuss(
        UTF8_ID,
        UTF8_OCC,
        "Non-boundary count example.",
        anchor(1, b"f\xc3\xa9"),
        vec![event(UTF8_EVENT, &[("kind", "state"), ("value", "open")])],
    );
    let raw = encode(
        format!("Café{}.\n", marker(UTF8_ID)).as_bytes(),
        &[split_boundary],
    )
    .unwrap();
    let doc = Document::parse(&raw);
    assert!(doc.is_valid());
    let record = doc.discussion(UTF8_ID).unwrap();
    assert_eq!(record.target_status, TargetStatus::StaleTarget);
    assert_eq!(record.observed_selected_bytes, None);
    assert_eq!(record.health(), RecordHealth::Desync);
    assert_eq!(doc.to_bytes(), raw);
}

#[test]
fn merkle_leaves_are_domain_tagged_ordered_and_exclude_only_root_attribute() {
    let doc = Document::parse(VALID);
    let record = doc.discussion(A1).unwrap();
    let disc = record.to_discussion();
    assert_eq!(disc.root.to_hex().len(), 40);
    assert_eq!(disc.compute_root().unwrap(), disc.root);
    let leaves = disc.leaf_bytes().unwrap();
    assert_eq!(leaves, record.protected_leaves);
    assert_eq!(leaves.len(), 7);
    let event_xmls: Vec<Vec<u8>> = disc.events.iter().map(canonical_event_bytes).collect();
    assert_eq!(
        leaves,
        canonical_discussion_leaves(
            discussion_id(&disc.id),
            occurrence(&disc.occurrence),
            disc.summary.as_bytes(),
            &disc.anchor,
            &event_xmls
        )
    );
    assert_eq!(root_of(&leaves), disc.root);
    assert!(verify_of(&leaves, disc.root));
    let refs = leaf_refs(&leaves);
    assert_eq!(discussion_root(&refs), disc.root);
    assert!(verify_discussion_root(&refs, disc.root));

    assert_eq!(SCHEMA_LEAF_DOMAIN, b"teff/discussion/schema/v1\x00");
    assert_eq!(DISCUSSION_ID_LEAF_DOMAIN, b"teff/discussion/id/v1\x00");
    assert_eq!(SUMMARY_LEAF_DOMAIN, b"teff/discussion/summary/v1\x00");
    assert_eq!(ANCHOR_LEAF_DOMAIN, b"teff/discussion/anchor/v1\x00");
    assert_eq!(EVENT_LEAF_DOMAIN, b"teff/discussion/event/v1\x00");
    assert_eq!(TEFF_REVIEW_SCHEMA, "teff-review");
    assert_eq!(TEFF_REVIEW_SCHEMA_VERSION, 1);
    assert!(leaves[0].starts_with(SCHEMA_LEAF_DOMAIN));
    assert!(leaves[1].starts_with(DISCUSSION_ID_LEAF_DOMAIN));
    assert!(leaves[2].starts_with(SUMMARY_LEAF_DOMAIN));
    assert!(leaves[3].starts_with(ANCHOR_LEAF_DOMAIN));
    assert!(leaves[4].starts_with(EVENT_LEAF_DOMAIN));

    let mut changed_root = disc.clone();
    changed_root.root =
        Sha1Digest::from_hex_lower("0000000000000000000000000000000000000000").unwrap();
    assert_eq!(changed_root.leaf_bytes().unwrap(), leaves);
    assert_eq!(changed_root.compute_root().unwrap(), disc.root);
    assert_eq!(
        changed_root.protected_xml().unwrap(),
        disc.protected_xml().unwrap()
    );
    assert!(!changed_root.root_valid());
    assert!(
        changed_root
            .stored_xml()
            .unwrap()
            .contains("root=\"0000000000000000000000000000000000000000\"")
    );
    assert!(disc.protected_xml().unwrap().contains("version=\"1\""));
    assert!(!disc.protected_xml().unwrap().contains("root="));
    assert!(
        disc.stored_xml()
            .unwrap()
            .contains(&format!("root=\"{}\"", disc.root))
    );
    assert_eq!(
        disc.stored_xml()
            .unwrap()
            .replace(&format!(" root=\"{}\"", disc.root), ""),
        disc.protected_xml().unwrap()
    );

    let unsorted_events = vec![
        event(TEST_E2, &[("kind", "state"), ("value", "open")]),
        event(
            TEST_E1,
            &[("kind", "comment"), ("actor", "alice"), ("text", "Hi")],
        ),
    ];
    let sorted = discuss(
        TEST_ID,
        TEST_OCC,
        "Sorted events.",
        anchor(0, b""),
        unsorted_events.clone(),
    );
    assert_eq!(sorted.events[0].id().unwrap(), TEST_E1);
    assert_eq!(sorted.events[1].id().unwrap(), TEST_E2);
    let reversed = Discussion {
        events: unsorted_events.into_iter().rev().collect(),
        ..sorted.clone()
    };
    assert_eq!(reversed.compute_root().unwrap(), sorted.root);
    assert_eq!(reversed.stored_xml().unwrap(), sorted.stored_xml().unwrap());
    let mut swapped_leaves = sorted.leaf_bytes().unwrap();
    swapped_leaves.swap(4, 5);
    assert_ne!(root_of(&swapped_leaves), sorted.root);
    let mut changed_attr = sorted.clone();
    changed_attr.events[0].attributes[1].1 = "reply".into();
    assert_ne!(changed_attr.compute_root().unwrap(), sorted.root);
}

#[test]
fn shared_occurrence_identity_and_required_attribute() {
    let doc = Document::parse(SHARED_OCCURRENCE);
    assert!(doc.is_valid(), "{:?}", doc.diagnostics());
    let first = doc.discussion(SHARED_D2).unwrap();
    let second = doc.discussion(SHARED_D3).unwrap();
    assert_eq!(first.occurrence, SHARED_OCC);
    assert_eq!(second.occurrence, SHARED_OCC);
    assert_eq!(first.anchor.byte_length, 5);
    assert_eq!(second.anchor.byte_length, 5);
    assert_eq!(first.anchor.expected_sha1, fragment_sha1(b"Claim"));
    assert_eq!(second.anchor.expected_sha1, fragment_sha1(b"Claim"));
    assert_eq!(first.anchor.marker_endpoint, 5);
    assert_eq!(second.anchor.marker_endpoint, 5);
    assert_eq!(first.target_status, TargetStatus::Synced);
    assert_eq!(second.target_status, TargetStatus::Synced);
    assert_ne!(first.stored_root, second.stored_root);
    let raw = std::str::from_utf8(SHARED_OCCURRENCE).unwrap();
    assert_eq!(
        raw.matches(&format!("occurrence=\"{SHARED_OCC}\"")).count(),
        2
    );

    let xml = xml_line(SHARED_OCCURRENCE);
    let missing_occurrence = xml.replacen(&format!(" occurrence=\"{SHARED_OCC}\""), "", 1);
    let invalid_doc = Document::parse(
        String::from_utf8(SHARED_OCCURRENCE.to_vec())
            .unwrap()
            .replacen(&xml, &missing_occurrence, 1)
            .as_bytes(),
    );
    assert!(!invalid_doc.is_valid());
    assert!(
        invalid_doc
            .diagnostics()
            .iter()
            .any(|diagnostic| { diagnostic.kind == DiagnosticKind::InvalidAnchor })
    );

    let bad_occurrence = xml.replacen(
        &format!("occurrence=\"{SHARED_OCC}\""),
        "occurrence=\"not-a-uuid\"",
        1,
    );
    let invalid_doc = Document::parse(
        String::from_utf8(SHARED_OCCURRENCE.to_vec())
            .unwrap()
            .replacen(&xml, &bad_occurrence, 1)
            .as_bytes(),
    );
    assert!(!invalid_doc.is_valid());
    assert!(
        invalid_doc
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::InvalidAnchor)
    );
}

#[test]
fn version_occurrence_and_anchor_fields_are_covered_by_root() {
    let text = std::str::from_utf8(VALID).unwrap();
    let doc = Document::parse(VALID);
    assert!(doc.is_valid(), "{:?}", doc.diagnostics());
    assert!(text.contains("<teff-review version=\"1\" root=\""));

    let missing_version = text.replacen(" version=\"1\"", "", 1);
    assert_ne!(missing_version, text);
    let bad = Document::parse(missing_version.as_bytes());
    assert!(!bad.is_valid());
    assert_eq!(bad.to_bytes(), missing_version.as_bytes());
    assert!(!bad.quarantine().is_empty());
    assert!(!bad.diagnostics().is_empty());

    let version_two = text.replacen("version=\"1\"", "version=\"2\"", 1);
    assert_ne!(version_two, text);
    let bad = Document::parse(version_two.as_bytes());
    assert!(!bad.is_valid());
    assert_eq!(bad.to_bytes(), version_two.as_bytes());
    assert!(
        bad.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::InvalidXmlStructure)
    );
    assert!(!bad.quarantine().is_empty());

    let noncanonical_version = text.replacen("version=\"1\"", "version=\"01\"", 1);
    let bad = Document::parse(noncanonical_version.as_bytes());
    assert!(!bad.is_valid());
    assert_eq!(bad.to_bytes(), noncanonical_version.as_bytes());
    assert!(
        bad.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::InvalidXmlStructure)
    );

    // A valid UUIDv7 occurrence change must still invalidate the root.
    let new_occurrence = "0190a5e0-0000-7000-8000-0000000000dd";
    let occurrence_changed = text.replacen(
        &format!("occurrence=\"{A1_OCC}\""),
        &format!("occurrence=\"{new_occurrence}\""),
        1,
    );
    assert_ne!(occurrence_changed, text);
    let bad = Document::parse(occurrence_changed.as_bytes());
    assert!(!bad.is_valid());
    assert_eq!(bad.to_bytes(), occurrence_changed.as_bytes());
    let record = bad.discussion(A1).unwrap();
    assert_eq!(record.occurrence, new_occurrence);
    assert!(!record.root_valid);
    assert_ne!(record.computed_root, record.stored_root);
    assert!(
        bad.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::RootMismatch)
    );
    assert!(!bad.quarantine().is_empty());

    // Changing the anchor expected fragment digest (valid hex) invalidates root.
    let old_anchor_sha1 = fragment_sha1("Café".as_bytes()).to_hex();
    let new_anchor_sha1 = fragment_sha1(b"Other").to_hex();
    let anchor_changed = text.replacen(
        &format!("sha1=\"{old_anchor_sha1}\""),
        &format!("sha1=\"{new_anchor_sha1}\""),
        1,
    );
    assert_ne!(anchor_changed, text);
    let bad = Document::parse(anchor_changed.as_bytes());
    assert!(!bad.is_valid());
    assert_eq!(bad.to_bytes(), anchor_changed.as_bytes());
    assert!(
        bad.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::RootMismatch)
    );
}

#[test]
fn consistent_marker_and_definition_rename_is_detected_by_id_leaf() {
    let text = std::str::from_utf8(VALID).unwrap();
    let new_id = "0190a5e0-0000-7000-8000-0000000000a9";
    let renamed = text.replacen(&marker(A1), &marker(new_id), 1).replacen(
        &definition(A1, ""),
        &definition(new_id, ""),
        1,
    );
    assert_ne!(renamed, text);
    assert!(!renamed.contains(&format!("[^teff-{A1}]")));
    assert!(renamed.contains(&format!("[^teff-{new_id}]")));
    assert!(renamed.contains(&format!("[^teff-{new_id}]: ")));

    let doc = Document::parse(renamed.as_bytes());
    assert!(!doc.is_valid());
    assert_eq!(doc.to_bytes(), renamed.as_bytes());
    assert!(
        doc.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::RootMismatch)
    );
    for kind in [
        DiagnosticKind::OrphanMarker,
        DiagnosticKind::OrphanDefinition,
        DiagnosticKind::DuplicateMarker,
        DiagnosticKind::DuplicateDefinition,
        DiagnosticKind::UnsortedDefinitions,
    ] {
        assert!(
            !doc.diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.kind == kind)
        );
    }
    assert!(doc.discussion(A1).is_none());
    let record = doc.discussion(new_id).unwrap();
    assert_eq!(record.id, new_id);
    assert!(!record.root_valid);
    assert_ne!(record.computed_root, record.stored_root);
    assert_eq!(record.target_status, TargetStatus::Synced);
    assert!(!doc.quarantine().is_empty());
}

#[test]
fn proposal_events_carry_immutable_target_fields() {
    let doc = Document::parse(PROPOSAL_VERSION);
    assert!(doc.is_valid(), "{:?}", doc.diagnostics());
    let record = doc.discussion(PROPOSAL_ID).unwrap();
    assert_eq!(record.occurrence, PROPOSAL_OCC);
    assert_eq!(record.anchor.byte_length, 9);
    assert_eq!(record.anchor.expected_sha1, fragment_sha1(b"NewTarget"));
    assert_eq!(record.target_status, TargetStatus::Synced);
    let fields = record.events[0].proposal_fields().unwrap().unwrap();
    assert_eq!(
        fields,
        ProposalFields {
            version: PROPOSAL_VERSION_ID.into(),
            revision: 7,
            bytes: 9,
            sha1: fragment_sha1(b"OldTarget"),
            replacement: "NewTarget!".into(),
        }
    );
    assert_ne!(fields.sha1, record.anchor.expected_sha1);
    assert_eq!(record.events[0].id().unwrap(), PROPOSAL_EVENT);

    // Re-attaching the discussion anchor must not mutate proposal fields.
    let mut reattached = record.to_discussion();
    reattached.anchor = anchor(5, b"Other");
    reattached.recompute_root().unwrap();
    let raw = encode(
        format!("Other{}.\n", marker(PROPOSAL_ID)).as_bytes(),
        &[reattached],
    )
    .unwrap();
    let reparsed = Document::parse(&raw);
    assert!(reparsed.is_valid(), "{:?}", reparsed.diagnostics());
    let new_record = reparsed.discussion(PROPOSAL_ID).unwrap();
    assert_eq!(new_record.anchor.byte_length, 5);
    assert_eq!(new_record.anchor.expected_sha1, fragment_sha1(b"Other"));
    assert_eq!(
        new_record.events[0].proposal_fields().unwrap().unwrap(),
        fields
    );
    assert_eq!(
        new_record.protected_leaves[2], record.protected_leaves[2],
        "proposal event leaf must stay independent of the discussion anchor"
    );
    assert_ne!(new_record.stored_root, record.stored_root);
    assert_eq!(new_record.occurrence, PROPOSAL_OCC);

    // Required proposal attributes and canonical value formats are validated.
    let text = std::str::from_utf8(PROPOSAL_VERSION).unwrap();
    for mutation in [
        text.replacen(" revision=\"7\"", "", 1),
        text.replacen("revision=\"7\"", "revision=\"07\"", 1),
        text.replacen("bytes=\"9\"", "bytes=\"09\"", 1),
        text.replacen(
            &format!("version=\"{PROPOSAL_VERSION_ID}\""),
            "version=\"0190a5e0-0000-4000-8000-000000000001\"",
            1,
        ),
        text.replacen("replacement=\"NewTarget!\"", "replacement=\"Changed\"", 1),
    ] {
        let mutated = Document::parse(mutation.as_bytes());
        assert_eq!(mutated.to_bytes(), mutation.as_bytes());
        assert!(!mutated.is_valid(), "{mutation}");
        assert!(!mutated.quarantine().is_empty());
    }

    let special = EventElement::proposal(
        "0190a5e0-0000-7000-8000-0000000000e6",
        PROPOSAL_VERSION_ID,
        8,
        4,
        fragment_sha1(b"From"),
        "Use & <b>\"bold\"</b> change",
    )
    .unwrap();
    let disc = discuss(
        "0190a5e0-0000-7000-8000-0000000000a2",
        "0190a5e0-0000-7000-8000-0000000000cf",
        "Escaped proposal.",
        anchor(4, b"From"),
        vec![special],
    );
    let raw = encode(
        format!("From{}.\n", marker("0190a5e0-0000-7000-8000-0000000000a2")).as_bytes(),
        &[disc],
    )
    .unwrap();
    let parsed = Document::parse(&raw);
    assert!(parsed.is_valid(), "{:?}", parsed.diagnostics());
    let fields = parsed
        .discussion("0190a5e0-0000-7000-8000-0000000000a2")
        .unwrap()
        .events[0]
        .proposal_fields()
        .unwrap()
        .unwrap();
    assert_eq!(fields.revision, 8);
    assert_eq!(fields.bytes, 4);
    assert_eq!(fields.replacement, "Use & <b>\"bold\"</b> change");
}

#[test]
fn encode_validates_association_event_order_and_preserves_body_prefix() {
    let events = vec![
        event(TEST_E2, &[("kind", "state"), ("value", "open")]),
        event(
            TEST_E1,
            &[("kind", "comment"), ("actor", "alice"), ("text", "Hi")],
        ),
    ];
    let disc = discuss(
        TEST_ID,
        TEST_OCC,
        "Encode example.",
        anchor(5, b"Claim"),
        events.clone(),
    );
    assert_eq!(disc.events[0].id().unwrap(), TEST_E1);
    assert_eq!(disc.events[1].id().unwrap(), TEST_E2);

    let body = format!("Claim{}.\n", marker(TEST_ID));
    let encoded = encode(body.as_bytes(), std::slice::from_ref(&disc)).unwrap();
    let doc = Document::parse(&encoded);
    assert!(doc.is_valid(), "{:?}", doc.diagnostics());
    assert!(encoded.starts_with(body.as_bytes()));
    assert_eq!(doc.to_bytes(), encoded);
    let raw = std::str::from_utf8(&encoded).unwrap();
    assert!(raw.find(TEST_E1).unwrap() < raw.find(TEST_E2).unwrap());

    let no_newline = encode(
        format!("Claim{}", marker(TEST_ID)).as_bytes(),
        std::slice::from_ref(&disc),
    )
    .unwrap();
    assert!(no_newline.starts_with(format!("Claim{}", marker(TEST_ID)).as_bytes()));
    assert!(Document::parse(&no_newline).is_valid());

    assert_eq!(encode(b"", &[]).unwrap(), b"");
    assert!(Document::parse(b"").is_valid());

    assert!(matches!(
        encode(body.as_bytes(), &[]),
        Err(CodecError::MarkerWithoutDiscussion(id)) if id == TEST_ID
    ));
    assert!(matches!(
        encode(b"Claim.\n", std::slice::from_ref(&disc)),
        Err(CodecError::DiscussionWithoutMarker(id)) if id == TEST_ID
    ));
    assert!(matches!(
        encode(
            format!("Claim{0} Claim{0}.\n", marker(TEST_ID)).as_bytes(),
            std::slice::from_ref(&disc)
        ),
        Err(CodecError::DuplicateMarker(id)) if id == TEST_ID
    ));
    assert!(matches!(
        encode(
            format!(
                "Claim{0}.\n\n[^teff-{1}]: Existing.\n",
                marker(TEST_ID),
                TEST_ID
            )
            .as_bytes(),
            std::slice::from_ref(&disc)
        ),
        Err(CodecError::BodyContainsTeffDefinition)
    ));
    assert!(matches!(
        encode(
            format!("Claim `{}`.\n", marker(TEST_ID)).as_bytes(),
            std::slice::from_ref(&disc)
        ),
        Err(CodecError::InvalidId(_))
    ));
    assert!(encode(body.as_bytes(), &[disc.clone(), disc.clone()]).is_err());

    assert!(EventElement::new("teff-event", vec![("id".into(), "01".into())]).is_err());
    assert!(
        EventElement::new(
            "teff-event",
            vec![("id".into(), TEST_E1.into()), ("id".into(), TEST_E2.into())]
        )
        .is_err()
    );
    let duplicate_event = Discussion::new(
        TEST_ID,
        TEST_OCC,
        "Duplicate event.",
        anchor(0, b""),
        vec![
            event(TEST_E1, &[("kind", "a")]),
            event(TEST_E1, &[("kind", "b")]),
        ],
    );
    assert!(matches!(duplicate_event, Err(CodecError::InvalidEvent(_))));

    // Offline event IDs are globally unique across discussions in one document.
    let other = discuss(
        "0190a5e0-0000-7000-8000-0000000000ab",
        TEST_OCC,
        "Other discussion.",
        anchor(5, b"Claim"),
        vec![event(TEST_E1, &[("kind", "state"), ("value", "open")])],
    );
    let shared_body = format!(
        "Claim{}{}.\n",
        marker(TEST_ID),
        marker("0190a5e0-0000-7000-8000-0000000000ab")
    );
    let error = encode(shared_body.as_bytes(), &[disc.clone(), other]).unwrap_err();
    assert!(matches!(error, CodecError::InvalidEvent(_)));

    // Proposal-only attributes require kind="propose" and all required fields.
    let partial = EventElement::new(
        "teff-event",
        vec![
            ("id".into(), TEST_E2.into()),
            ("kind".into(), "comment".into()),
            ("version".into(), F1.into()),
        ],
    );
    assert!(matches!(partial, Err(CodecError::InvalidEvent(_))));
    let missing_replacement = EventElement::new(
        "teff-event",
        vec![
            ("id".into(), TEST_E2.into()),
            ("kind".into(), "propose".into()),
            ("version".into(), F1.into()),
            ("revision".into(), "1".into()),
            ("bytes".into(), "1".into()),
            ("sha1".into(), fragment_sha1(b"a").to_hex()),
        ],
    );
    assert!(matches!(
        missing_replacement,
        Err(CodecError::InvalidEvent(_))
    ));
}

#[test]
fn global_duplicate_event_ids_are_detected_in_parsed_documents() {
    let text = std::str::from_utf8(VALID).unwrap();
    let mutated = text.replacen(&format!("id=\"{E4}\""), &format!("id=\"{E1}\""), 1);
    assert_ne!(mutated, text);
    let doc = Document::parse(mutated.as_bytes());
    assert!(!doc.is_valid());
    assert_eq!(doc.to_bytes(), mutated.as_bytes());
    assert!(
        doc.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::DuplicateEvent)
    );
}

#[test]
fn plain_markdown_and_ordinary_footnotes_are_untouched() {
    let raw = b"# Title\n\nText[^ordinary].\n\n[^ordinary]: Ordinary note.\n";
    let doc = Document::parse(raw);
    assert!(doc.is_valid(), "{:?}", doc.diagnostics());
    assert!(doc.markers().is_empty());
    assert!(doc.discussions().is_empty());
    assert_eq!(doc.body(), raw);
    assert_eq!(doc.public_markdown(), raw);
    assert_eq!(doc.to_bytes(), raw);
}

#[test]
fn orphan_definition_and_unsorted_definitions_are_invalid() {
    let text = std::str::from_utf8(VALID).unwrap();
    let no_markers = text
        .replacen(&marker(B2), "", 1)
        .replacen(&marker(A1), "", 1);
    let doc = Document::parse(no_markers.as_bytes());
    assert!(!doc.is_valid());
    assert_eq!(
        doc.diagnostics()
            .iter()
            .filter(|diagnostic| diagnostic.kind == DiagnosticKind::OrphanDefinition)
            .count(),
        2
    );
    assert_eq!(doc.to_bytes(), no_markers.as_bytes());

    let a1_start = text.find(&definition(A1, "")).unwrap();
    let b2_start = text.find(&definition(B2, "")).unwrap();
    let swapped = format!(
        "{}{}{}",
        &text[..a1_start],
        &text[b2_start..],
        &text[a1_start..b2_start]
    );
    let doc = Document::parse(swapped.as_bytes());
    assert!(!doc.is_valid());
    assert!(
        doc.diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::UnsortedDefinitions)
    );
    assert_eq!(doc.to_bytes(), swapped.as_bytes());
}

#[test]
fn adversarial_byte_mutations_preserve_raw_and_never_legitimize_corruption() {
    let text = String::from_utf8(VALID.to_vec()).unwrap();
    let original = Document::parse(VALID);
    let a1 = original.discussion(A1).unwrap();

    let summary_start = text.find("Summary for **A1**").unwrap();
    let summary_end = summary_start + "Summary for **A1**: keep Café wording.".len();
    let metadata_span = a1.metadata_span.clone();
    let marker_spans: Vec<_> = original
        .markers()
        .iter()
        .map(|marker| marker.span.clone())
        .collect();
    let protected_ranges: Vec<(usize, usize)> = std::iter::once((summary_start, summary_end))
        .chain(std::iter::once((metadata_span.start, metadata_span.end)))
        .chain(marker_spans.iter().map(|span| (span.start, span.end)))
        .collect();

    for byte_index in 0..text.len() {
        let mut bytes = text.as_bytes().to_vec();
        let original_byte = bytes[byte_index];
        bytes[byte_index] = if original_byte == b'X' { b'Y' } else { b'X' };
        let mutated = Document::parse(&bytes);
        assert_eq!(
            mutated.to_bytes(),
            bytes,
            "raw bytes changed at {byte_index}"
        );
        assert_spans_in_bounds(&mutated, &bytes);
        if protected_ranges
            .iter()
            .any(|(start, end)| *start <= byte_index && byte_index < *end)
        {
            assert!(
                !mutated.is_valid(),
                "protected byte mutation at {byte_index} remained valid: {:?}",
                mutated.discussions()
            );
            assert!(!mutated.diagnostics().is_empty() || !mutated.quarantine().is_empty());
        }
        if mutated.is_valid() {
            assert!(mutated.discussions().iter().all(|record| record.root_valid));
            assert!(mutated.discussions().iter().all(|record| matches!(
                record.health(),
                RecordHealth::Clean | RecordHealth::Desync
            )));
        }
    }

    let cafe_start = text.find("Café").unwrap();
    let mut saw_stale = false;
    for index in cafe_start..cafe_start + "Café".len() {
        let mut bytes = text.as_bytes().to_vec();
        bytes[index] = b'X';
        let mutated = Document::parse(&bytes);
        assert_eq!(mutated.to_bytes(), bytes);
        assert_spans_in_bounds(&mutated, &bytes);
        if mutated.is_valid() {
            assert_eq!(
                mutated.discussion(A1).unwrap().target_status,
                TargetStatus::StaleTarget
            );
            assert_eq!(
                mutated.discussion(B2).unwrap().target_status,
                TargetStatus::Synced
            );
            saw_stale = true;
        }
    }
    assert!(saw_stale);

    let mut invalid_utf8 = text.as_bytes().to_vec();
    let accent_lead = cafe_start + "Caf".len();
    assert_eq!(invalid_utf8[accent_lead], 0xc3);
    invalid_utf8[accent_lead] = 0xff;
    let mutated = Document::parse(&invalid_utf8);
    assert!(!mutated.is_valid());
    assert!(
        mutated
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::InvalidUtf8)
    );
    assert_eq!(mutated.to_bytes(), invalid_utf8);
    assert!(!mutated.quarantine().is_empty());

    let root_start = text.find("root=\"").unwrap() + "root=\"".len();
    for index in root_start..root_start + 40 {
        let mut bytes = text.as_bytes().to_vec();
        bytes[index] = if bytes[index] == b'0' { b'1' } else { b'0' };
        let mutated = Document::parse(&bytes);
        assert_eq!(mutated.to_bytes(), bytes);
        assert!(!mutated.is_valid(), "root mutation at {index} was accepted");
        assert!(
            mutated
                .diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.kind == DiagnosticKind::RootMismatch)
        );
    }

    let anchor_start = text.find("sha1=\"").unwrap() + "sha1=\"".len();
    for index in anchor_start..anchor_start + 40 {
        let mut bytes = text.as_bytes().to_vec();
        bytes[index] = if bytes[index] == b'0' { b'1' } else { b'0' };
        let mutated = Document::parse(&bytes);
        assert_eq!(mutated.to_bytes(), bytes);
        assert!(!mutated.is_valid());
    }

    let actor_start = text.find("actor=\"alice\"").unwrap();
    let value_start = actor_start + "actor=\"".len();
    for index in value_start..value_start + 5 {
        let mut bytes = text.as_bytes().to_vec();
        bytes[index] = b'Z';
        let mutated = Document::parse(&bytes);
        assert_eq!(mutated.to_bytes(), bytes);
        assert!(!mutated.is_valid());
        assert!(
            mutated
                .diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.kind == DiagnosticKind::RootMismatch)
        );
    }

    let occurrence_start =
        text.find(&format!("occurrence=\"{A1_OCC}\"")).unwrap() + "occurrence=\"".len();
    for index in occurrence_start..occurrence_start + 36 {
        let mut bytes = text.as_bytes().to_vec();
        bytes[index] = b'X';
        let mutated = Document::parse(&bytes);
        assert_eq!(mutated.to_bytes(), bytes);
        assert!(!mutated.is_valid());
    }

    for marker_span in &marker_spans {
        for index in marker_span.start..marker_span.end {
            let mut bytes = text.as_bytes().to_vec();
            bytes[index] = b'X';
            let mutated = Document::parse(&bytes);
            assert_eq!(mutated.to_bytes(), bytes);
            assert!(
                !mutated.is_valid(),
                "marker byte mutation at {index} remained valid"
            );
        }
    }
}

#[test]
fn recover_accept_current_repairs_root_mismatch_and_appends_audit_event() {
    let doc = Document::parse(ROOT_MISMATCH);
    assert!(!doc.is_valid());
    let record = doc.discussion(ROOTBAD).unwrap();
    let audit = event(TEST_E1, &[("kind", "audit"), ("actor", "recovery")]);
    let recovered = doc.recover_accept_current(ROOTBAD, audit.clone()).unwrap();
    let reparsed = Document::parse(&recovered);
    assert!(reparsed.is_valid(), "{:?}", reparsed.diagnostics());
    assert!(reparsed.diagnostics().is_empty());
    assert!(reparsed.quarantine().is_empty());

    let new_record = reparsed.discussion(ROOTBAD).unwrap();
    assert!(new_record.root_valid);
    assert_eq!(new_record.computed_root, new_record.stored_root);
    assert_ne!(new_record.stored_root, record.stored_root);
    assert!(verify_of(
        &new_record.protected_leaves,
        new_record.stored_root
    ));
    assert_eq!(new_record.events.len(), record.events.len() + 1);
    assert!(new_record.events.contains(&audit));
    assert_eq!(new_record.summary, record.summary);
    assert_eq!(new_record.occurrence, record.occurrence);
    assert_eq!(new_record.anchor.expected_sha1, record.anchor.expected_sha1);
    assert_eq!(new_record.anchor.byte_length, record.anchor.byte_length);
    assert_eq!(new_record.marker_span, record.marker_span);
    assert!(String::from_utf8_lossy(&recovered).contains(&format!(
        "<teff-event id=\"{TEST_E1}\" kind=\"audit\" actor=\"recovery\"></teff-event>"
    )));

    let span = record.definition_span.clone();
    assert!(recovered.starts_with(&ROOT_MISMATCH[..span.start]));
    assert!(recovered.ends_with(&ROOT_MISMATCH[span.end..]));
    assert_ne!(recovered, ROOT_MISMATCH);

    let valid = Document::parse(VALID);
    assert_eq!(
        valid.recover_accept_current(A1, audit).unwrap_err(),
        RecoveryError::NoCorruption
    );
}

#[test]
fn recovery_refuses_malformed_xml_ambiguous_boundaries_and_missing_targets() {
    let audit = event(TEST_E1, &[("kind", "audit"), ("actor", "recovery")]);
    let malformed = Document::parse(MALFORMED_XML);
    assert_eq!(
        malformed
            .recover_accept_current(BAD, audit.clone())
            .unwrap_err(),
        RecoveryError::MalformedMetadata
    );
    assert_eq!(
        malformed.recover_remove(BAD).unwrap_err(),
        RecoveryError::MalformedMetadata
    );

    let ambiguous_id = "0190a5e0-0000-7000-8000-000000000071";
    let ambiguous = Document::parse(AMBIGUOUS_BOUNDARIES);
    assert_eq!(
        ambiguous
            .recover_accept_current(ambiguous_id, audit.clone())
            .unwrap_err(),
        RecoveryError::AmbiguousBoundaries
    );
    assert_eq!(
        ambiguous.recover_remove(ambiguous_id).unwrap_err(),
        RecoveryError::AmbiguousBoundaries
    );

    let missing = "0190a5e0-0000-7000-8000-000000000099";
    let valid = Document::parse(VALID);
    assert_eq!(
        valid.recover_accept_current(missing, audit).unwrap_err(),
        RecoveryError::MissingDiscussion
    );
    assert_eq!(
        valid.recover_remove(missing).unwrap_err(),
        RecoveryError::MissingDiscussion
    );

    let orphan = Document::parse(ORPHAN_MARKER);
    assert_eq!(
        orphan.recover_remove(GHOST).unwrap_err(),
        RecoveryError::AssociationFailure
    );
}

#[test]
fn recover_accept_current_rejects_invalid_audit_events() {
    let doc = Document::parse(ROOT_MISMATCH);
    let existing_id = doc.discussion(ROOTBAD).unwrap().events[0]
        .id()
        .unwrap()
        .to_string();
    let duplicate_id = event(&existing_id, &[("kind", "audit")]);
    assert_eq!(
        doc.recover_accept_current(ROOTBAD, duplicate_id)
            .unwrap_err(),
        RecoveryError::InvalidAuditEvent
    );

    let mut invalid = event(TEST_E1, &[("kind", "audit")]);
    invalid.attributes[0].1 = "not-a-uuid".into();
    assert_eq!(
        doc.recover_accept_current(ROOTBAD, invalid).unwrap_err(),
        RecoveryError::InvalidAuditEvent
    );

    let missing_fields = EventElement {
        name: "teff-event".into(),
        attributes: vec![
            ("id".into(), TEST_E2.into()),
            ("kind".into(), "propose".into()),
        ],
    };
    assert_eq!(
        doc.recover_accept_current(ROOTBAD, missing_fields)
            .unwrap_err(),
        RecoveryError::InvalidAuditEvent
    );
}

#[test]
fn recover_remove_preserves_unrelated_bytes_and_parses_cleanly() {
    let doc = Document::parse(VALID);
    let record = doc.discussion(A1).unwrap();
    let marker_span = record.marker_span.clone();
    let definition_span = record.definition_span.clone();
    assert!(marker_span.start < definition_span.start);
    let separator_span = (definition_span.start - 1)..definition_span.start;
    assert_eq!(&VALID[separator_span.clone()], b"\n");

    let recovered = doc.recover_remove(A1).unwrap();
    let mut expected = Vec::new();
    expected.extend_from_slice(&VALID[..marker_span.start]);
    expected.extend_from_slice(&VALID[marker_span.end..separator_span.start]);
    expected.extend_from_slice(&VALID[definition_span.end..]);
    assert_eq!(recovered, expected);

    let reparsed = Document::parse(&recovered);
    assert!(reparsed.is_valid(), "{:?}", reparsed.diagnostics());
    assert!(reparsed.diagnostics().is_empty());
    assert!(reparsed.quarantine().is_empty());
    assert!(reparsed.discussion(A1).is_none());
    assert_eq!(reparsed.body(), doc.body());
    let b2 = reparsed.discussion(B2).unwrap();
    let b2_original = doc.discussion(B2).unwrap();
    assert_eq!(b2.stored_root, b2_original.stored_root);
    assert_eq!(b2.protected_leaves, b2_original.protected_leaves);
    assert_eq!(b2.events, b2_original.events);
    assert_eq!(b2.occurrence, b2_original.occurrence);
    assert_eq!(b2.target_status, TargetStatus::Synced);
    assert!(
        recovered
            .windows(marker(B2).len())
            .any(|window| window == marker(B2).as_bytes())
    );
    assert!(
        recovered
            .windows(definition(B2, "").len())
            .any(|window| window == definition(B2, "").as_bytes())
    );

    // Removing the remaining discussion also parses cleanly as plain Markdown.
    let recovered_remaining = reparsed.recover_remove(B2).unwrap();
    let clean = Document::parse(&recovered_remaining);
    assert!(clean.is_valid(), "{:?}", clean.diagnostics());
    assert!(clean.diagnostics().is_empty());
    assert!(clean.quarantine().is_empty());
    assert!(clean.discussions().is_empty());
    assert!(clean.markers().is_empty());
    assert_eq!(clean.body(), recovered_remaining.as_slice());
    assert_eq!(recovered_remaining, doc.body());

    // Removing the corrupt target from the root-mismatch fixture is clean too.
    let mismatch_doc = Document::parse(ROOT_MISMATCH);
    let removed = mismatch_doc.recover_remove(ROOTBAD).unwrap();
    assert_eq!(removed, b"Claim.\n");
    let clean = Document::parse(&removed);
    assert!(clean.is_valid(), "{:?}", clean.diagnostics());
    assert!(clean.diagnostics().is_empty());
    assert!(clean.quarantine().is_empty());
    assert!(clean.discussions().is_empty());
    assert_eq!(clean.body(), b"Claim.\n");
}

#[test]
fn recover_remove_single_discussion_preserves_visible_body_exactly() {
    let body = format!("Pilot ship{}\n", marker(TEST_ID));
    let discussion = discuss(
        TEST_ID,
        TEST_OCC,
        "Single damaged discussion.",
        anchor(0, b""),
        vec![event(TEST_E1, &[("kind", "state"), ("value", "open")])],
    );
    let encoded = encode(body.as_bytes(), &[discussion]).unwrap();
    let valid = Document::parse(&encoded);
    assert!(valid.is_valid(), "{:?}", valid.diagnostics());
    assert_eq!(valid.body(), b"Pilot ship\n");
    let root = valid.discussion(TEST_ID).unwrap().stored_root.to_hex();
    let damaged_text = String::from_utf8(encoded).unwrap().replace(
        &format!("root=\"{root}\""),
        "root=\"0000000000000000000000000000000000000000\"",
    );
    let damaged = Document::parse(damaged_text.as_bytes());
    assert!(!damaged.is_valid());
    assert_eq!(damaged.body(), b"Pilot ship\n");

    let removed = damaged.recover_remove(TEST_ID).unwrap();
    assert_eq!(removed, b"Pilot ship\n");
    let clean = Document::parse(&removed);
    assert!(clean.is_valid(), "{:?}", clean.diagnostics());
    assert_eq!(clean.body(), b"Pilot ship\n");
    assert!(clean.markers().is_empty());
    assert!(clean.discussions().is_empty());
}

#[test]
fn recover_remove_preserves_external_whitespace_before_and_after_footer() {
    let doc = Document::parse(EXTERNAL_WHITESPACE);
    assert!(doc.is_valid(), "{:?}", doc.diagnostics());
    let body = doc.body().to_vec();
    assert_eq!(body, b"Space.\n\n\n\n\n");

    let removed = doc.recover_remove(WS).unwrap();
    assert_eq!(removed, body);
    let clean = Document::parse(&removed);
    assert!(clean.is_valid(), "{:?}", clean.diagnostics());
    assert_eq!(clean.body(), body);
    assert!(clean.discussions().is_empty());
    assert!(clean.markers().is_empty());
}

#[test]
fn recover_remove_keeps_separator_required_by_adjacent_definition() {
    let body = format!(
        "Pilot ship{}\n  \nSecond claim{}.\n  \n",
        marker(A1),
        marker(B2)
    );
    let a1 = discuss(
        A1,
        A1_OCC,
        "Pilot note.",
        anchor(0, b""),
        vec![event(E1, &[("kind", "state"), ("value", "open")])],
    );
    let b2 = discuss(
        B2,
        B2_OCC,
        "Second note.",
        anchor(0, b""),
        vec![event(E2, &[("kind", "state"), ("value", "open")])],
    );
    let encoded = encode(body.as_bytes(), &[a1, b2]).unwrap();
    let canonical = String::from_utf8(encoded).unwrap();
    let adjacent = canonical.replacen(
        &format!("    </details>\n\n[^teff-{B2}]: Second note."),
        &format!("    </details>\n[^teff-{B2}]: Second note."),
        1,
    );
    assert_ne!(adjacent, canonical);
    let valid = Document::parse(adjacent.as_bytes());
    assert!(valid.is_valid(), "{:?}", valid.diagnostics());
    let expected_body = b"Pilot ship\n  \nSecond claim.\n  \n";
    assert_eq!(valid.body(), expected_body);
    assert_eq!(
        valid.discussion(B2).unwrap().definition_span.start,
        valid.discussion(A1).unwrap().definition_span.end
    );

    let a1_root = valid.discussion(A1).unwrap().stored_root.to_hex();
    let damaged_text = adjacent.replacen(
        &format!("root=\"{a1_root}\""),
        "root=\"0000000000000000000000000000000000000000\"",
        1,
    );
    let damaged = Document::parse(damaged_text.as_bytes());
    assert!(!damaged.is_valid());
    assert_eq!(damaged.body(), expected_body);
    let record = damaged.discussion(A1).unwrap();
    let marker_span = record.marker_span.clone();
    let definition_span = record.definition_span.clone();
    let separator_span = (definition_span.start - 1)..definition_span.start;
    assert_eq!(&damaged.raw()[separator_span.clone()], b"\n");

    let removed = damaged.recover_remove(A1).unwrap();
    let raw = damaged.raw();
    let mut expected = Vec::new();
    expected.extend_from_slice(&raw[..marker_span.start]);
    expected.extend_from_slice(&raw[marker_span.end..definition_span.start]);
    expected.extend_from_slice(&raw[definition_span.end..]);
    assert_eq!(removed, expected);

    let reparsed = Document::parse(&removed);
    assert!(reparsed.is_valid(), "{:?}", reparsed.diagnostics());
    assert_eq!(reparsed.body(), expected_body);
    assert!(reparsed.discussion(A1).is_none());
    let b2_after = reparsed.discussion(B2).unwrap();
    assert_eq!(
        b2_after.stored_root,
        valid.discussion(B2).unwrap().stored_root
    );

    let removed_remaining = reparsed.recover_remove(B2).unwrap();
    assert_eq!(removed_remaining, expected_body);
    let clean = Document::parse(&removed_remaining);
    assert!(clean.is_valid(), "{:?}", clean.diagnostics());
    assert_eq!(clean.body(), expected_body);
}

#[test]
fn recover_remove_preserves_multiple_definitions_whitespace_and_crlf_body() {
    let body = format!(
        "Pilot ship{}\r\n  \r\nSecond claim{}.\n  \n",
        marker(A1),
        marker(B2)
    );
    let a1 = discuss(
        A1,
        A1_OCC,
        "Pilot note.",
        anchor(0, b""),
        vec![event(E1, &[("kind", "state"), ("value", "open")])],
    );
    let b2 = discuss(
        B2,
        B2_OCC,
        "Second note.",
        anchor(0, b""),
        vec![event(E2, &[("kind", "state"), ("value", "open")])],
    );
    let encoded = encode(body.as_bytes(), &[a1, b2]).unwrap();
    let valid = Document::parse(&encoded);
    assert!(valid.is_valid(), "{:?}", valid.diagnostics());
    let expected_body = b"Pilot ship\r\n  \r\nSecond claim.\n  \n";
    assert_eq!(valid.body(), expected_body);

    let a1_root = valid.discussion(A1).unwrap().stored_root.to_hex();
    let damaged_text = String::from_utf8(encoded).unwrap().replacen(
        &format!("root=\"{a1_root}\""),
        "root=\"0000000000000000000000000000000000000000\"",
        1,
    );
    let damaged = Document::parse(damaged_text.as_bytes());
    assert!(!damaged.is_valid());
    assert_eq!(damaged.body(), expected_body);
    let record = damaged.discussion(A1).unwrap();
    let marker_span = record.marker_span.clone();
    let definition_span = record.definition_span.clone();
    let separator_span = (definition_span.start - 1)..definition_span.start;
    assert_eq!(&damaged.raw()[separator_span.clone()], b"\n");

    let removed = damaged.recover_remove(A1).unwrap();
    let raw = damaged.raw();
    let mut expected = Vec::new();
    expected.extend_from_slice(&raw[..marker_span.start]);
    expected.extend_from_slice(&raw[marker_span.end..separator_span.start]);
    expected.extend_from_slice(&raw[definition_span.end..]);
    assert_eq!(removed, expected);

    let reparsed = Document::parse(&removed);
    assert!(reparsed.is_valid(), "{:?}", reparsed.diagnostics());
    assert_eq!(reparsed.body(), expected_body);
    assert!(reparsed.discussion(A1).is_none());
    let b2_after = reparsed.discussion(B2).unwrap();
    let b2_before = valid.discussion(B2).unwrap();
    assert_eq!(b2_after.stored_root, b2_before.stored_root);
    assert_eq!(b2_after.events, b2_before.events);
    assert_eq!(b2_after.occurrence, b2_before.occurrence);
    assert!(String::from_utf8_lossy(&removed).contains(&definition(B2, "Second note.")));

    let removed_remaining = reparsed.recover_remove(B2).unwrap();
    assert_eq!(removed_remaining, expected_body);
    let clean = Document::parse(&removed_remaining);
    assert!(clean.is_valid(), "{:?}", clean.diagnostics());
    assert_eq!(clean.body(), expected_body);
    assert!(clean.markers().is_empty());
    assert!(clean.discussions().is_empty());
}

fn assert_spans_in_bounds(doc: &Document, raw: &[u8]) {
    for diagnostic in doc.diagnostics() {
        assert!(diagnostic.span.start <= diagnostic.span.end);
        assert!(diagnostic.span.end <= raw.len());
    }
    for region in doc.quarantine() {
        assert!(region.span.start < region.span.end);
        assert!(region.span.end <= raw.len());
    }
    for record in doc.discussions() {
        assert!(record.marker_span.end <= raw.len());
        assert!(record.definition_span.end <= raw.len());
        assert!(record.metadata_span.end <= raw.len());
    }
}
