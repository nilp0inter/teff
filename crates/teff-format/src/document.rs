//! Lossless Teff Markdown codec built on `pulldown-cmark` source spans.

use std::collections::BTreeMap;
use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag};

use crate::xml::{XmlParseFailure, parse_metadata_xml};
use crate::{
    Anchor, CodecError, Discussion, EventElement, MARKER_PREFIX, METADATA_CLOSE, METADATA_OPEN,
    METADATA_SUMMARY_LINE, ROOT_ELEMENT, Sha1Digest, definition_header, marker_label, marker_token,
    validate_discussion_fields, validate_id, validate_summary,
};
use teff_core::{
    canonical_discussion_leaves, discussion_root, fragment_sha1, verify_discussion_root,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagnosticKind {
    InvalidUtf8,
    InvalidId,
    InvalidMarker,
    InvalidSummary,
    MalformedDefinition,
    AmbiguousBoundary,
    DefinitionsNotAtEnd,
    UnsortedDefinitions,
    OrphanMarker,
    OrphanDefinition,
    DuplicateMarker,
    DuplicateDefinition,
    MalformedXml,
    InvalidXmlStructure,
    XmlTextNotAllowed,
    ImplicitClosingTag,
    InvalidAnchor,
    UnsortedEvents,
    DuplicateEvent,
    NonCanonicalXml,
    RootMismatch,
    UnexpectedTeffSyntax,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub kind: DiagnosticKind,
    pub span: Range<usize>,
    pub discussion_id: Option<String>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuarantineRegion {
    pub span: Range<usize>,
    pub kind: DiagnosticKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetStatus {
    Synced,
    StaleTarget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordHealth {
    Clean,
    Desync,
    Bad,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    pub id: String,
    pub label: String,
    pub span: Range<usize>,
    pub body_offset: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedDiscussion {
    pub id: String,
    pub occurrence: String,
    pub summary: String,
    pub anchor: Anchor,
    pub events: Vec<EventElement>,
    pub stored_root: Sha1Digest,
    pub computed_root: Sha1Digest,
    pub root_valid: bool,
    pub protected_leaves: Vec<Vec<u8>>,
    pub canonical_stored_xml: String,
    pub marker_span: Range<usize>,
    pub definition_span: Range<usize>,
    pub metadata_span: Range<usize>,
    pub target_status: TargetStatus,
    pub observed_selected_bytes: Option<usize>,
    pub observed_sha1: Option<Sha1Digest>,
}

impl ParsedDiscussion {
    pub fn health(&self) -> RecordHealth {
        if !self.root_valid {
            RecordHealth::Bad
        } else {
            match self.target_status {
                TargetStatus::Synced => RecordHealth::Clean,
                TargetStatus::StaleTarget => RecordHealth::Desync,
            }
        }
    }

    /// Converts to an editable record without changing or validating away a
    /// mismatched stored root.
    pub fn to_discussion(&self) -> Discussion {
        Discussion {
            id: self.id.clone(),
            occurrence: self.occurrence.clone(),
            summary: self.summary.clone(),
            anchor: self.anchor.clone(),
            events: self.events.clone(),
            root: self.stored_root,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    raw: Vec<u8>,
    body: Vec<u8>,
    markers: Vec<Marker>,
    discussions: Vec<ParsedDiscussion>,
    diagnostics: Vec<Diagnostic>,
    quarantine: Vec<QuarantineRegion>,
    structure_valid: bool,
}

impl Document {
    /// Parses raw bytes. This never repairs or normalizes input; every byte is
    /// preserved verbatim by [`Document::to_bytes`].
    pub fn parse(raw: &[u8]) -> Self {
        let mut document = Self {
            raw: raw.to_vec(),
            body: Vec::new(),
            markers: Vec::new(),
            discussions: Vec::new(),
            diagnostics: Vec::new(),
            quarantine: Vec::new(),
            structure_valid: true,
        };
        let text = match std::str::from_utf8(raw) {
            Ok(text) => text,
            Err(error) => {
                let span = error.valid_up_to()..raw.len();
                document.push_invalid(
                    DiagnosticKind::InvalidUtf8,
                    span.clone(),
                    None,
                    "document is not valid UTF-8; raw bytes quarantined",
                );
                document.body = raw.to_vec();
                document.structure_valid = false;
                return document;
            }
        };
        document.parse_valid_utf8(text);
        document
    }

    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    /// Exact raw bytes, unchanged by parsing.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.raw.clone()
    }

    /// Canonical blank-line separator immediately before a footer definition
    /// header, or `None` when the header is not preceded by a blank line.
    pub(crate) fn definition_separator_span(&self, header_start: usize) -> Option<Range<usize>> {
        let text = std::str::from_utf8(&self.raw).ok()?;
        let lines = split_lines(text);
        canonical_separator_span(&lines, header_start)
    }

    /// Body projection `B`: ordinary Markdown bytes with Teff markers and
    /// recognized Teff footnote definitions removed.
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    pub fn markers(&self) -> &[Marker] {
        &self.markers
    }

    pub fn discussions(&self) -> &[ParsedDiscussion] {
        &self.discussions
    }

    pub fn discussion(&self, id: &str) -> Option<&ParsedDiscussion> {
        self.discussions.iter().find(|record| record.id == id)
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn quarantine(&self) -> &[QuarantineRegion] {
        &self.quarantine
    }

    pub fn structure_valid(&self) -> bool {
        self.structure_valid
    }

    /// Structurally valid and every Teff record root is intact. A stale target
    /// (desync) remains a valid document, matching the Teff model.
    pub fn is_valid(&self) -> bool {
        self.structure_valid
            && self.diagnostics.is_empty()
            && self.quarantine.is_empty()
            && self.discussions.iter().all(|record| record.root_valid)
    }

    /// Human-readable public Markdown: metadata `<details>` blocks are omitted,
    /// while ordinary body bytes, inline markers and summaries are retained.
    /// Quarantined or unparsed raw regions are left untouched.
    pub fn public_markdown(&self) -> Vec<u8> {
        let mut spans: Vec<Range<usize>> = self
            .discussions
            .iter()
            .map(|record| record.metadata_span.clone())
            .filter(|span| !span.is_empty())
            .collect();
        spans.sort_by_key(|span| span.start);
        let mut output = Vec::with_capacity(self.raw.len());
        let mut cursor = 0usize;
        for span in spans {
            if span.start < cursor || span.end > self.raw.len() || span.start >= span.end {
                continue;
            }
            output.extend_from_slice(&self.raw[cursor..span.start]);
            cursor = span.end;
        }
        output.extend_from_slice(&self.raw[cursor..]);
        output
    }

    fn push_diag(
        &mut self,
        kind: DiagnosticKind,
        span: Range<usize>,
        id: Option<String>,
        message: impl Into<String>,
    ) {
        self.diagnostics.push(Diagnostic {
            kind,
            span,
            discussion_id: id,
            message: message.into(),
        });
    }

    fn push_quarantine(&mut self, kind: DiagnosticKind, span: Range<usize>) {
        if span.start < span.end
            && span.end <= self.raw.len()
            && !self
                .quarantine
                .iter()
                .any(|region| region.span == span && region.kind == kind)
        {
            self.quarantine.push(QuarantineRegion { span, kind });
        }
    }

    fn push_invalid(
        &mut self,
        kind: DiagnosticKind,
        span: Range<usize>,
        id: Option<String>,
        message: impl Into<String>,
    ) {
        self.structure_valid = false;
        self.push_quarantine(kind, span.clone());
        self.push_diag(kind, span, id, message);
    }

    fn parse_valid_utf8(&mut self, text: &str) {
        let lines = split_lines(text);
        let mut options = Options::empty();
        options.insert(Options::ENABLE_FOOTNOTES);
        options.insert(Options::ENABLE_TABLES);
        options.insert(Options::ENABLE_STRIKETHROUGH);
        options.insert(Options::ENABLE_TASKLISTS);

        let mut marker_events: Vec<(String, Range<usize>)> = Vec::new();
        let mut def_events: Vec<(String, Range<usize>)> = Vec::new();
        for (event, span) in Parser::new_ext(text, options).into_offset_iter() {
            match &event {
                Event::FootnoteReference(label) if label.starts_with(MARKER_PREFIX) => {
                    marker_events.push((label.to_string(), span.clone()));
                }
                Event::Start(Tag::FootnoteDefinition(label))
                    if label.starts_with(MARKER_PREFIX) =>
                {
                    def_events.push((label.to_string(), span.clone()));
                }
                _ => {}
            }
        }

        // Deduplicate parser definition starts; the raw footer parser assigns ids.
        let mut starts: BTreeMap<usize, (String, Range<usize>)> = BTreeMap::new();
        for (label, span) in def_events {
            starts.entry(span.start).or_insert((label, span.clone()));
        }
        let footer_start = starts.keys().next().copied().unwrap_or(text.len());

        let mut raw_defs: Vec<ParsedRawDefinition> = Vec::new();
        let mut failed_def_spans: Vec<Range<usize>> = Vec::new();
        let starts_vec: Vec<(usize, String, Range<usize>)> = starts
            .into_iter()
            .map(|(start, (label, span))| (start, label, span))
            .collect();
        for (index, (start, label, event_span)) in starts_vec.iter().enumerate() {
            let next_start = starts_vec
                .get(index + 1)
                .map(|(next, _, _)| *next)
                .unwrap_or(text.len());
            match parse_raw_definition(text, &lines, *start, next_start) {
                Ok((definition, extra)) => {
                    let expected_label = marker_label(&definition.id);
                    if *label != expected_label || event_span.start != definition.span.start {
                        self.push_invalid(
                            DiagnosticKind::InvalidMarker,
                            definition.header_span.clone(),
                            Some(definition.id.clone()),
                            "pulldown-cmark definition span/label does not match raw Teff definition",
                        );
                        raw_defs.push(definition);
                    } else {
                        raw_defs.push(definition);
                    }
                    if let Some(extra_span) = extra {
                        self.push_invalid(
                            DiagnosticKind::DefinitionsNotAtEnd,
                            extra_span,
                            None,
                            "nonblank content appears between/after Teff footnote definitions",
                        );
                    }
                }
                Err((kind, span, message)) => {
                    failed_def_spans.push(span.clone());
                    self.push_invalid(kind, span, None, message);
                }
            }
        }
        raw_defs.sort_by_key(|definition| definition.span.start);

        // Markers are only those parsed as real footnote references in the body
        // before the document-end Teff footnote footer.
        let mut marker_event_spans: Vec<Range<usize>> = Vec::new();
        let mut raw_markers: Vec<RawMarker> = Vec::new();
        for (label, span) in marker_events {
            if span.start >= footer_start {
                // A teff-labelled reference inside a Teff definition is not an
                // inline end marker; quarantine rather than treating as body.
                self.push_invalid(
                    DiagnosticKind::AmbiguousBoundary,
                    span,
                    None,
                    "Teff-like footnote reference appears inside a Teff definition boundary",
                );
                continue;
            }
            marker_event_spans.push(span.clone());
            let Some(raw_slice) = text.get(span.clone()) else {
                self.push_invalid(
                    DiagnosticKind::InvalidMarker,
                    span,
                    None,
                    "marker span is outside the source",
                );
                continue;
            };
            let id = raw_slice
                .strip_prefix("[^")
                .and_then(|rest| rest.strip_suffix(']'))
                .and_then(|label| label.strip_prefix(MARKER_PREFIX));
            let Some(id) = id else {
                self.push_invalid(
                    DiagnosticKind::InvalidMarker,
                    span,
                    None,
                    "footnote reference does not use the Teff marker syntax",
                );
                continue;
            };
            if validate_id(id).is_err()
                || marker_token(id) != raw_slice
                || label != marker_label(id)
            {
                self.push_invalid(
                    DiagnosticKind::InvalidMarker,
                    span,
                    Some(id.to_string()),
                    "invalid Teff marker id or non-canonical marker bytes",
                );
                continue;
            }
            raw_markers.push(RawMarker {
                id: id.to_string(),
                span,
            });
        }

        // Any raw Teff-like token in the body that pulldown-cmark did not
        // recognize as a footnote reference is pathologically contextual
        // (code span/block, escape, HTML, malformed). A canonical token with
        // no definition event at all is an orphan marker; a token whose label
        // has a definition event but was not parsed as a reference is ambiguous.
        // Neither is ever repaired.
        let mut covered: Vec<Range<usize>> = marker_event_spans.clone();
        covered.extend(raw_defs.iter().map(|definition| definition.span.clone()));
        if footer_start < text.len() {
            covered.push(footer_start..text.len());
        }
        let body_str = text.get(..footer_start).unwrap_or(text);
        for token in scan_teff_tokens(body_str) {
            let span = token.span;
            if covered
                .iter()
                .any(|range| range.start <= span.start && span.start < range.end)
            {
                continue;
            }
            match token.id.filter(|id| validate_id(id).is_ok()) {
                Some(id)
                    if !starts_vec
                        .iter()
                        .any(|(_, label, _)| label == &marker_label(&id)) =>
                {
                    self.push_invalid(
                        DiagnosticKind::OrphanMarker,
                        span,
                        Some(id),
                        "Teff marker has no matching document-end footnote definition",
                    );
                }
                Some(id) => {
                    self.push_invalid(
                        DiagnosticKind::AmbiguousBoundary,
                        span,
                        Some(id),
                        "reserved Teff marker was not parsed as a Markdown footnote reference in this context",
                    );
                }
                None => {
                    self.push_invalid(
                        DiagnosticKind::AmbiguousBoundary,
                        span,
                        None,
                        "malformed reserved Teff-like token in Markdown body",
                    );
                }
            }
        }

        // Group markers/definitions and detect structural association errors.
        let mut markers_by_id: BTreeMap<String, Vec<RawMarker>> = BTreeMap::new();
        for marker in &raw_markers {
            markers_by_id
                .entry(marker.id.clone())
                .or_default()
                .push(marker.clone());
        }
        let mut defs_by_id: BTreeMap<String, Vec<&ParsedRawDefinition>> = BTreeMap::new();
        for definition in &raw_defs {
            defs_by_id
                .entry(definition.id.clone())
                .or_default()
                .push(definition);
        }

        for (id, group) in &markers_by_id {
            if group.len() > 1 {
                for marker in group {
                    self.push_invalid(
                        DiagnosticKind::DuplicateMarker,
                        marker.span.clone(),
                        Some(id.clone()),
                        "duplicate Teff marker label",
                    );
                }
            }
        }
        for (id, group) in &defs_by_id {
            if group.len() > 1 {
                for definition in group {
                    self.push_invalid(
                        DiagnosticKind::DuplicateDefinition,
                        definition.span.clone(),
                        Some(id.clone()),
                        "duplicate Teff footnote definition label",
                    );
                }
            }
        }

        // Definitions must be strictly sorted by stable id at document end.
        for window in raw_defs.windows(2) {
            if window[0].id.as_bytes() > window[1].id.as_bytes() {
                self.push_invalid(
                    DiagnosticKind::UnsortedDefinitions,
                    window[1].header_span.clone(),
                    Some(window[1].id.clone()),
                    "Teff footnote definitions must be sorted by stable id",
                );
            }
        }

        for (id, group) in &markers_by_id {
            if group.len() == 1 && !defs_by_id.contains_key(id) {
                self.push_invalid(
                    DiagnosticKind::OrphanMarker,
                    group[0].span.clone(),
                    Some(id.clone()),
                    "Teff marker has no matching document-end footnote definition",
                );
            }
        }
        for (id, group) in &defs_by_id {
            if group.len() == 1 && !markers_by_id.contains_key(id) {
                self.push_invalid(
                    DiagnosticKind::OrphanDefinition,
                    group[0].span.clone(),
                    Some(id.clone()),
                    "Teff footnote definition has no matching inline marker",
                );
            }
        }

        // Build body projection B from recognized markers and parsed definitions.
        // The canonical blank-line separator immediately before each footer
        // definition belongs to the footer, not to the projected body.
        let mut removed_spans: Vec<Range<usize>> = raw_markers
            .iter()
            .map(|marker| marker.span.clone())
            .collect();
        removed_spans.extend(raw_defs.iter().map(|definition| definition.span.clone()));
        for definition in &raw_defs {
            if let Some(separator) = canonical_separator_span(&lines, definition.header_span.start)
            {
                removed_spans.push(separator);
            }
        }
        removed_spans.sort_by_key(|span| span.start);
        removed_spans = merge_non_overlapping(removed_spans);
        let mut body = Vec::with_capacity(text.len());
        let mut cursor = 0usize;
        for span in &removed_spans {
            if span.start > cursor && span.end <= self.raw.len() {
                body.extend_from_slice(&self.raw[cursor..span.start]);
            }
            cursor = cursor.max(span.end.min(self.raw.len()));
        }
        if cursor < self.raw.len() {
            body.extend_from_slice(&self.raw[cursor..]);
        }
        self.body = body;

        // Resolve marker body offsets after all removals are known.
        let mut markers: Vec<Marker> = Vec::new();
        for marker in &raw_markers {
            let removed_before: usize = removed_spans
                .iter()
                .filter(|span| span.end <= marker.span.start)
                .map(|span| span.end - span.start)
                .sum();
            markers.push(Marker {
                id: marker.id.clone(),
                label: marker_label(&marker.id),
                span: marker.span.clone(),
                body_offset: marker.span.start.saturating_sub(removed_before),
            });
        }
        markers.sort_by_key(|marker| marker.span.start);
        self.markers = markers;

        // Parse XML for uniquely associated marker/definition pairs.
        let body_snapshot = self.body.clone();
        let body_text = std::str::from_utf8(&body_snapshot).unwrap_or("");
        let mut seen_event_ids: BTreeMap<String, String> = BTreeMap::new();
        for (id, def_group) in &defs_by_id {
            let marker_group = markers_by_id.get(id);
            let unique_marker = match marker_group {
                Some(group) if group.len() == 1 => group.first(),
                _ => None,
            };
            let unique_def = match def_group.as_slice() {
                [definition] => Some(*definition),
                _ => None,
            };
            let (Some(marker), Some(definition)) = (unique_marker, unique_def) else {
                continue;
            };
            let parsed = match parse_metadata_xml(&definition.xml_raw) {
                Ok(parsed) => parsed,
                Err(failure) => {
                    let (kind, message) = map_xml_failure(&failure);
                    self.structure_valid = false;
                    self.push_quarantine(kind, definition.span.clone());
                    self.push_diag(
                        kind,
                        definition.metadata_span.clone(),
                        Some(id.clone()),
                        message,
                    );
                    continue;
                }
            };
            let marker_record = self
                .markers
                .iter()
                .find(|candidate| candidate.id == *id)
                .cloned();
            let marker_span = marker_record
                .as_ref()
                .map(|candidate| candidate.span.clone())
                .unwrap_or_else(|| marker.span.clone());
            let body_offset = marker_record
                .as_ref()
                .map(|candidate| candidate.body_offset)
                .unwrap_or(0);
            let anchor = Anchor::new(
                body_offset,
                parsed.anchor.byte_length,
                parsed.anchor.expected_sha1,
            );
            let discussion_id = match crate::parse_discussion_id(id) {
                Ok(discussion_id) => discussion_id,
                Err(error) => {
                    self.push_invalid(
                        DiagnosticKind::InvalidId,
                        definition.header_span.clone(),
                        Some(id.clone()),
                        error.to_string(),
                    );
                    continue;
                }
            };
            let occurrence_id = match crate::parse_occurrence_id(&parsed.occurrence) {
                Ok(occurrence_id) => occurrence_id,
                Err(error) => {
                    self.push_invalid(
                        DiagnosticKind::InvalidAnchor,
                        definition.metadata_span.clone(),
                        Some(id.clone()),
                        error.to_string(),
                    );
                    continue;
                }
            };
            let protected_leaves = canonical_discussion_leaves(
                discussion_id,
                occurrence_id,
                definition.summary.as_bytes(),
                &anchor,
                &parsed.canonical_event_xmls,
            );
            let leaf_refs: Vec<&[u8]> = protected_leaves.iter().map(Vec::as_slice).collect();
            let computed_root = discussion_root(&leaf_refs);
            let root_valid = verify_discussion_root(&leaf_refs, parsed.stored_root);
            for event in &parsed.events {
                let event_id = crate::event_id(event).unwrap_or("").to_string();
                if let Some(previous) = seen_event_ids.insert(event_id.clone(), id.clone()) {
                    self.push_invalid(
                        DiagnosticKind::DuplicateEvent,
                        definition.span.clone(),
                        Some(id.clone()),
                        format!("event id `{event_id}` is already used by discussion `{previous}`"),
                    );
                }
            }
            if !root_valid {
                self.push_quarantine(DiagnosticKind::RootMismatch, definition.span.clone());
                self.push_diag(
                    DiagnosticKind::RootMismatch,
                    definition.metadata_span.clone(),
                    Some(id.clone()),
                    "stored root does not match recomputed domain-tagged leaf Merkle root",
                );
            }
            let count = anchor.byte_length;
            let (target_status, observed_selected_bytes, observed_sha1) =
                check_anchor(body_text, body_offset, count, anchor.expected_sha1);

            self.discussions.push(ParsedDiscussion {
                id: id.clone(),
                occurrence: parsed.occurrence,
                summary: definition.summary.clone(),
                anchor,
                events: parsed.events,
                stored_root: parsed.stored_root,
                computed_root,
                root_valid,
                protected_leaves,
                canonical_stored_xml: parsed.canonical_stored_xml,
                marker_span,
                definition_span: definition.span.clone(),
                metadata_span: definition.metadata_span.clone(),
                target_status,
                observed_selected_bytes,
                observed_sha1,
            });
        }
        self.discussions
            .sort_by(|left, right| left.id.cmp(&right.id));
        self.diagnostics
            .sort_by_key(|diagnostic| diagnostic.span.start);
        self.quarantine.sort_by_key(|region| region.span.start);
    }
}

fn map_xml_failure(failure: &XmlParseFailure) -> (DiagnosticKind, String) {
    match failure {
        XmlParseFailure::Malformed(message) => (DiagnosticKind::MalformedXml, message.clone()),
        XmlParseFailure::TextNotAllowed(message) => {
            (DiagnosticKind::XmlTextNotAllowed, message.clone())
        }
        XmlParseFailure::ImplicitClosingTag(message) => {
            (DiagnosticKind::ImplicitClosingTag, message.clone())
        }
        XmlParseFailure::InvalidStructure(message) => {
            (DiagnosticKind::InvalidXmlStructure, message.clone())
        }
        XmlParseFailure::InvalidAnchor(message) => (DiagnosticKind::InvalidAnchor, message.clone()),
        XmlParseFailure::UnsortedEvents(message) => {
            (DiagnosticKind::UnsortedEvents, message.clone())
        }
        XmlParseFailure::DuplicateEvent(message) => {
            (DiagnosticKind::DuplicateEvent, message.clone())
        }
        XmlParseFailure::NonCanonicalXml(message) => {
            (DiagnosticKind::NonCanonicalXml, message.clone())
        }
    }
}

fn check_anchor(
    body: &str,
    body_offset: usize,
    count: usize,
    expected: Sha1Digest,
) -> (TargetStatus, Option<usize>, Option<Sha1Digest>) {
    if body_offset > body.len() || count > body_offset {
        return (TargetStatus::StaleTarget, None, None);
    }
    let start = body_offset - count;
    if !body.is_char_boundary(start) || !body.is_char_boundary(body_offset) {
        return (TargetStatus::StaleTarget, None, None);
    }
    let selected = &body.as_bytes()[start..body_offset];
    let observed = fragment_sha1(selected);
    let status = if observed == expected {
        TargetStatus::Synced
    } else {
        TargetStatus::StaleTarget
    };
    (status, Some(selected.len()), Some(observed))
}

fn merge_non_overlapping(mut spans: Vec<Range<usize>>) -> Vec<Range<usize>> {
    spans.sort_by_key(|span| span.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for span in spans {
        if span.start >= span.end {
            continue;
        }
        if let Some(last) = merged.last_mut()
            && span.start < last.end
        {
            last.end = last.end.max(span.end);
            continue;
        }
        merged.push(span);
    }
    merged
}

#[derive(Clone, Debug)]
struct RawMarker {
    id: String,
    span: Range<usize>,
}

#[derive(Clone, Debug)]
struct RawToken {
    id: Option<String>,
    span: Range<usize>,
}

fn scan_teff_tokens(text: &str) -> Vec<RawToken> {
    let mut tokens = Vec::new();
    let mut cursor = 0usize;
    while let Some(relative) = text[cursor..].find("[^teff-") {
        let start = cursor + relative;
        let tail = &text[start..];
        let end = tail
            .find(']')
            .map(|offset| start + offset + 1)
            .filter(|end| *end <= text.len())
            .unwrap_or_else(|| start + "[^teff-".len());
        let raw = &text[start..end];
        let id = raw
            .strip_prefix("[^")
            .and_then(|rest| rest.strip_suffix(']'))
            .and_then(|label| label.strip_prefix(MARKER_PREFIX))
            .filter(|id| validate_id(id).is_ok())
            .map(str::to_string);
        tokens.push(RawToken {
            id,
            span: start..end,
        });
        cursor = end.max(start + 1);
    }
    tokens
}

#[derive(Clone, Debug)]
struct ParsedRawDefinition {
    id: String,
    summary: String,
    xml_raw: String,
    header_span: Range<usize>,
    metadata_span: Range<usize>,
    span: Range<usize>,
}

#[derive(Clone, Copy, Debug)]
struct RawLine<'a> {
    start: usize,
    end: usize,
    text: &'a str,
}

fn split_lines(text: &str) -> Vec<RawLine<'_>> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0usize;
    while start < bytes.len() {
        let end = bytes[start..]
            .iter()
            .position(|byte| *byte == b'\n')
            .map(|offset| start + offset + 1)
            .unwrap_or(bytes.len());
        let mut content_end = end;
        if content_end > start && bytes[content_end - 1] == b'\n' {
            content_end -= 1;
        }
        if content_end > start && bytes[content_end - 1] == b'\r' {
            content_end -= 1;
        }
        lines.push(RawLine {
            start,
            end,
            text: text.get(start..content_end).unwrap_or(""),
        });
        start = end;
    }
    lines
}

fn line_index_at(lines: &[RawLine<'_>], offset: usize) -> Option<usize> {
    lines.binary_search_by_key(&offset, |line| line.start).ok()
}

/// Returns the line span of the canonical blank-line separator immediately
/// before a footer definition header.
fn canonical_separator_span(lines: &[RawLine<'_>], header_start: usize) -> Option<Range<usize>> {
    let index = line_index_at(lines, header_start)?;
    if index == 0 {
        return None;
    }
    let previous = lines[index - 1];
    if previous.end == header_start && previous.text.trim().is_empty() {
        Some(previous.start..previous.end)
    } else {
        None
    }
}

/// Returns the parsed raw definition and an optional trailing nonblank region
/// before `next_start` that must be quarantined.
type RawDefinitionError = (DiagnosticKind, Range<usize>, String);
type RawDefinitionResult = Result<(ParsedRawDefinition, Option<Range<usize>>), RawDefinitionError>;

fn parse_raw_definition(
    text: &str,
    lines: &[RawLine<'_>],
    start: usize,
    next_start: usize,
) -> RawDefinitionResult {
    let fail = |kind: DiagnosticKind, message: &str| {
        (
            kind,
            start.min(text.len())..next_start.min(text.len()).max(start.min(text.len())),
            message.to_string(),
        )
    };
    let Some(header_index) = line_index_at(lines, start) else {
        return Err(fail(
            DiagnosticKind::AmbiguousBoundary,
            "Teff footnote definition does not begin on a line boundary",
        ));
    };
    let header = lines[header_index];
    if header.start >= next_start {
        return Err(fail(
            DiagnosticKind::MalformedDefinition,
            "Teff footnote definition is outside its assigned region",
        ));
    }
    let Some(rest) = header.text.strip_prefix("[^teff-") else {
        return Err(fail(
            DiagnosticKind::MalformedDefinition,
            "Teff footnote definition header must start `[^teff-`",
        ));
    };
    let Some((id, summary)) = rest.split_once("]: ") else {
        return Err(fail(
            DiagnosticKind::MalformedDefinition,
            "Teff footnote definition header must contain `]: ` after the id",
        ));
    };
    if let Err(error) = validate_id(id) {
        return Err((
            DiagnosticKind::InvalidId,
            header.start..header.end,
            error.to_string(),
        ));
    }
    if let Err(error) = validate_summary(summary) {
        return Err((
            DiagnosticKind::InvalidSummary,
            header.start..header.end,
            error.to_string(),
        ));
    }

    let mut cursor = header_index + 1;
    let mut blank_lines = 0usize;
    while cursor < lines.len()
        && lines[cursor].start < next_start
        && lines[cursor].text.trim().is_empty()
    {
        blank_lines += 1;
        cursor += 1;
    }
    if blank_lines == 0 {
        return Err(fail(
            DiagnosticKind::AmbiguousBoundary,
            "missing blank line between Teff summary and metadata block",
        ));
    }
    let Some(open_line) = lines.get(cursor).filter(|line| line.start < next_start) else {
        return Err(fail(
            DiagnosticKind::MalformedDefinition,
            "missing Teff metadata open line after summary",
        ));
    };
    if open_line.text != METADATA_OPEN {
        return Err(fail(
            DiagnosticKind::AmbiguousBoundary,
            "expected canonical indented `<details>` metadata open line",
        ));
    }
    cursor += 1;
    let Some(summary_line) = lines.get(cursor).filter(|line| line.start < next_start) else {
        return Err(fail(
            DiagnosticKind::MalformedDefinition,
            "missing Teff metadata summary line",
        ));
    };
    if summary_line.text != METADATA_SUMMARY_LINE {
        return Err(fail(
            DiagnosticKind::AmbiguousBoundary,
            "expected canonical indented `<summary>Teff metadata</summary>` line",
        ));
    }
    cursor += 1;
    let Some(xml_line) = lines.get(cursor).filter(|line| line.start < next_start) else {
        return Err(fail(
            DiagnosticKind::MalformedDefinition,
            "missing Teff metadata XML line",
        ));
    };
    let Some(xml_raw) = xml_line.text.strip_prefix("    ") else {
        return Err(fail(
            DiagnosticKind::AmbiguousBoundary,
            "Teff metadata XML line must be indented by four spaces",
        ));
    };
    let open_tag = format!("<{ROOT_ELEMENT}");
    let close_tag = format!("</{ROOT_ELEMENT}>");
    if !xml_raw.starts_with(&open_tag) || !xml_raw.ends_with(&close_tag) {
        let message = format!(
            "Teff metadata XML must be a single explicit `<{ROOT_ELEMENT}>...</{ROOT_ELEMENT}>` line"
        );
        return Err((
            DiagnosticKind::MalformedDefinition,
            header.start.min(text.len())
                ..next_start.min(text.len()).max(header.start.min(text.len())),
            message,
        ));
    }
    cursor += 1;
    let Some(close_line) = lines.get(cursor).filter(|line| line.start < next_start) else {
        return Err(fail(
            DiagnosticKind::AmbiguousBoundary,
            "missing explicit `</details>` metadata terminator",
        ));
    };
    if close_line.text != METADATA_CLOSE {
        return Err(fail(
            DiagnosticKind::AmbiguousBoundary,
            "expected canonical indented `</details>` metadata terminator",
        ));
    }
    let close_index = cursor;

    let mut extra: Option<Range<usize>> = None;
    let mut extra_cursor = close_index + 1;
    while extra_cursor < lines.len() && lines[extra_cursor].start < next_start {
        let line = lines[extra_cursor];
        if !line.text.trim().is_empty() {
            let first = line.start;
            let mut last = line.end;
            extra_cursor += 1;
            while extra_cursor < lines.len() && lines[extra_cursor].start < next_start {
                let following = lines[extra_cursor];
                if !following.text.trim().is_empty() {
                    last = following.end;
                }
                extra_cursor += 1;
            }
            extra = Some(first..last);
            break;
        }
        extra_cursor += 1;
    }

    let definition = ParsedRawDefinition {
        id: id.to_string(),
        summary: summary.to_string(),
        xml_raw: xml_raw.to_string(),
        header_span: header.start..header.end,
        metadata_span: open_line.start..close_line.end,
        span: header.start..close_line.end,
    };
    Ok((definition, extra))
}

/// Canonical encoder. Body bytes are preserved as an exact prefix; Teff
/// definitions are generated at document end, sorted by stable id.
pub fn encode(body: &[u8], discussions: &[Discussion]) -> Result<Vec<u8>, CodecError> {
    let text = std::str::from_utf8(body).map_err(|error| CodecError::Utf8(error.to_string()))?;
    let mut options = Options::empty();
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);

    for (event, _span) in Parser::new_ext(text, options).into_offset_iter() {
        if let Event::Start(Tag::FootnoteDefinition(label)) = event
            && label.starts_with(MARKER_PREFIX)
        {
            return Err(CodecError::BodyContainsTeffDefinition);
        }
    }

    let tokens = scan_teff_tokens(text);
    let mut marker_ids: Vec<String> = Vec::new();
    for token in &tokens {
        let Some(id) = token.id.clone() else {
            return Err(CodecError::InvalidId(format!(
                "reserved Teff-like token `{}` is not canonical `[^teff-<id>]` syntax",
                &text[token.span.clone()]
            )));
        };
        if marker_token(&id) != text[token.span.clone()] {
            return Err(CodecError::InvalidId(format!(
                "marker `{}` is not canonical Teff marker syntax",
                &text[token.span.clone()]
            )));
        }
        marker_ids.push(id);
    }

    // pulldown-cmark emits FootnoteReference only when a matching definition
    // exists. Probe the byte-identical body prefix with synthetic definitions
    // appended after it so footnote spans can be validated without altering
    // the body bytes or offsets.
    let mut probe = String::from(text);
    probe.push_str("\n\n");
    let mut synthetic_labels = std::collections::BTreeSet::new();
    for id in &marker_ids {
        if synthetic_labels.insert(marker_label(id)) {
            probe.push_str(&format!("[^{}]: teff probe\n\n", marker_label(id)));
        }
    }
    let mut probe_refs: Vec<(String, Range<usize>)> = Vec::new();
    for (event, span) in Parser::new_ext(&probe, options).into_offset_iter() {
        if span.start >= text.len() {
            continue;
        }
        match event {
            Event::Start(Tag::FootnoteDefinition(label)) if label.starts_with(MARKER_PREFIX) => {
                return Err(CodecError::BodyContainsTeffDefinition);
            }
            Event::FootnoteReference(label) if label.starts_with(MARKER_PREFIX) => {
                probe_refs.push((label.to_string(), span));
            }
            _ => {}
        }
    }
    if probe_refs.len() != tokens.len() {
        return Err(CodecError::InvalidId(
            "reserved Teff-like token in body is not a parsed Markdown footnote reference".into(),
        ));
    }
    for token in &tokens {
        let raw = &text[token.span.clone()];
        let expected = marker_label(token.id.as_deref().unwrap_or(""));
        if !probe_refs.iter().any(|(label, span)| {
            *label == expected && span.start == token.span.start && span.end == token.span.end
        }) {
            return Err(CodecError::InvalidId(format!(
                "reserved Teff-like token `{raw}` is not a parsed Markdown footnote reference"
            )));
        }
    }

    let mut ids = std::collections::BTreeSet::new();
    let mut event_ids = std::collections::BTreeSet::new();
    for discussion in discussions {
        validate_discussion_fields(discussion)?;
        if !ids.insert(discussion.id.clone()) {
            return Err(CodecError::DuplicateDiscussion(discussion.id.clone()));
        }
        if discussion.compute_root()? != discussion.root {
            return Err(CodecError::RootMismatch(format!(
                "discussion `{}` stored root does not match canonical protected bytes",
                discussion.id
            )));
        }
        for event in &discussion.events {
            let event_id = crate::event_id(event)?.to_string();
            if !event_ids.insert(event_id.clone()) {
                return Err(CodecError::InvalidEvent(format!(
                    "duplicate event id `{event_id}`"
                )));
            }
        }
    }
    let mut seen_markers = std::collections::BTreeSet::new();
    for id in &marker_ids {
        if !seen_markers.insert(id.clone()) {
            return Err(CodecError::DuplicateMarker(id.clone()));
        }
        if !ids.contains(id) {
            return Err(CodecError::MarkerWithoutDiscussion(id.clone()));
        }
    }
    for id in &ids {
        if !seen_markers.contains(id) {
            return Err(CodecError::DiscussionWithoutMarker(id.clone()));
        }
    }

    let mut output = body.to_vec();
    if discussions.is_empty() {
        return Ok(output);
    }
    if !output.ends_with(b"\n\n") {
        if output.ends_with(b"\n") {
            output.push(b'\n');
        } else {
            output.extend_from_slice(b"\n\n");
        }
    }
    let mut sorted: Vec<&Discussion> = discussions.iter().collect();
    sorted.sort_by(|left, right| left.id.as_bytes().cmp(right.id.as_bytes()));
    for (index, discussion) in sorted.iter().enumerate() {
        if index > 0 {
            output.push(b'\n');
        }
        output.extend_from_slice(render_definition_block(discussion)?.as_bytes());
    }
    Ok(output)
}

/// Renders one canonical Teff footnote definition block, including its final newline.
pub(crate) fn render_definition_block(discussion: &Discussion) -> Result<String, CodecError> {
    let xml = discussion.stored_xml()?;
    Ok(format!(
        "{}\n\n{}\n{}\n    {}\n{}\n",
        definition_header(&discussion.id, &discussion.summary),
        METADATA_OPEN,
        METADATA_SUMMARY_LINE,
        xml,
        METADATA_CLOSE
    ))
}
