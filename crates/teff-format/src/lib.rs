//! Teff lossless Markdown footnote/XML codec and integrity primitives.
//!
//! Raw Markdown bytes are authoritative. The codec parses Teff footnotes into
//! structured records while keeping every original byte available, and treats
//! malformed or ambiguous regions as quarantined read-only bytes.
//!
//! Per-discussion roots are computed by the shared `teff-core` leaf API
//! (backed by `teff-merkle`) over ordered domain-tagged leaves: visible
//! summary, anchor target length/digest, then each canonical event element as
//! its own leaf. The absolute marker endpoint is never hashed.

use std::fmt;
use std::ops::Range;

use uuid::{Uuid, Variant};

mod document;
mod recovery;
mod xml;

pub use document::{
    Diagnostic, DiagnosticKind, Document, Marker, ParsedDiscussion, QuarantineRegion, RecordHealth,
    TargetStatus, encode,
};
pub use recovery::RecoveryError;
pub use teff_core::document::{
    ANCHOR_LEAF_DOMAIN, DISCUSSION_ID_LEAF_DOMAIN, EVENT_LEAF_DOMAIN, SCHEMA_LEAF_DOMAIN,
    SUMMARY_LEAF_DOMAIN, TEFF_REVIEW_SCHEMA, TEFF_REVIEW_SCHEMA_VERSION,
};
pub use teff_core::{
    Anchor, DiscussionId, EventId, OccurrenceId, Sha1Digest, VersionId, anchor_leaf,
    canonical_discussion_leaves, discussion_id_leaf, discussion_root, event_leaf, fragment_sha1,
    schema_leaf, summary_leaf, verify_discussion_root,
};
pub use xml::{ParsedXml, XmlParseFailure, parse_metadata_xml};

pub const MARKER_PREFIX: &str = "teff-";
pub const METADATA_SUMMARY: &str = "Teff metadata";
pub const ROOT_ELEMENT: &str = "teff-review";
pub const SCHEMA_VERSION: &str = "1";
pub const ANCHOR_ELEMENT: &str = "teff-anchor";
pub const METADATA_OPEN: &str = "    <details>";
pub const METADATA_SUMMARY_LINE: &str = "    <summary>Teff metadata</summary>";
pub const METADATA_CLOSE: &str = "    </details>";
pub const PROPOSAL_EVENT_KIND: &str = "propose";
pub const PROPOSAL_ATTRS: [&str; 5] = ["version", "revision", "bytes", "sha1", "replacement"];

/// Errors from constructing or encoding canonical Teff content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodecError {
    InvalidId(String),
    InvalidOccurrence(String),
    InvalidSummary(String),
    InvalidEvent(String),
    InvalidAnchor(String),
    BodyContainsTeffDefinition,
    MarkerWithoutDiscussion(String),
    DiscussionWithoutMarker(String),
    DuplicateMarker(String),
    DuplicateDiscussion(String),
    RootMismatch(String),
    Xml(String),
    Utf8(String),
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidId(message)
            | Self::InvalidOccurrence(message)
            | Self::InvalidSummary(message)
            | Self::InvalidEvent(message)
            | Self::InvalidAnchor(message)
            | Self::DuplicateMarker(message)
            | Self::DuplicateDiscussion(message)
            | Self::RootMismatch(message)
            | Self::Xml(message)
            | Self::Utf8(message) => f.write_str(message),
            Self::BodyContainsTeffDefinition => {
                f.write_str("body Markdown must not contain Teff footnote definitions")
            }
            Self::MarkerWithoutDiscussion(id) => {
                write!(f, "marker `{id}` has no discussion record")
            }
            Self::DiscussionWithoutMarker(id) => {
                write!(f, "discussion `{id}` has no inline marker")
            }
        }
    }
}

impl std::error::Error for CodecError {}

/// Immutable anchor-target fields carried by a proposal event. These values
/// belong to the proposal version and never inherit the current discussion
/// anchor when a target is revised or re-attached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProposalFields {
    pub version: String,
    pub revision: u64,
    pub bytes: usize,
    pub sha1: Sha1Digest,
    pub replacement: String,
}

/// One flat, attribute-only custom XML event element. Every event element has
/// `id` as its first attribute with canonical UUIDv7 form; remaining attributes
/// are preserved in order. Proposal events (`kind="propose"`) must also carry
/// `version`, `revision`, `bytes`, `sha1`, and `replacement`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventElement {
    pub name: String,
    pub attributes: Vec<(String, String)>,
}

impl EventElement {
    pub fn new(
        name: impl Into<String>,
        attributes: Vec<(String, String)>,
    ) -> Result<Self, CodecError> {
        let element = Self {
            name: name.into(),
            attributes,
        };
        validate_event_element(&element)?;
        Ok(element)
    }

    /// Builds a canonical proposal event carrying an immutable target snapshot.
    pub fn proposal(
        id: impl Into<String>,
        version: impl Into<String>,
        revision: u64,
        bytes: usize,
        sha1: Sha1Digest,
        replacement: impl Into<String>,
    ) -> Result<Self, CodecError> {
        Self::new(
            "teff-event",
            vec![
                ("id".into(), id.into()),
                ("kind".into(), PROPOSAL_EVENT_KIND.into()),
                ("version".into(), version.into()),
                ("revision".into(), revision.to_string()),
                ("bytes".into(), bytes.to_string()),
                ("sha1".into(), sha1.to_hex()),
                ("replacement".into(), replacement.into()),
            ],
        )
    }

    pub fn id(&self) -> Result<&str, CodecError> {
        event_id(self)
    }

    /// Returns proposal fields for `kind="propose"` events; `None` otherwise.
    pub fn proposal_fields(&self) -> Result<Option<ProposalFields>, CodecError> {
        proposal_fields(self)
    }
}

/// One Teff discussion: inline marker id, shared occurrence identity,
/// human-visible summary, current selection anchor, ordered events and stored
/// Merkle root. The root XML attribute is never part of its own hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discussion {
    pub id: String,
    pub occurrence: String,
    pub summary: String,
    pub anchor: Anchor,
    pub events: Vec<EventElement>,
    pub root: Sha1Digest,
}

impl Discussion {
    /// Validates fields, orders events by canonical UUIDv7 string, and computes
    /// the Merkle root over domain-tagged leaves using `teff-merkle`.
    pub fn new(
        id: impl Into<String>,
        occurrence: impl Into<String>,
        summary: impl Into<String>,
        anchor: Anchor,
        mut events: Vec<EventElement>,
    ) -> Result<Self, CodecError> {
        let mut discussion = Self {
            id: id.into(),
            occurrence: occurrence.into(),
            summary: summary.into(),
            anchor,
            events: Vec::new(),
            root: Sha1Digest::default(),
        };
        validate_discussion_fields(&discussion)?;
        events.sort_by(|left, right| {
            event_id(left)
                .unwrap_or("")
                .cmp(event_id(right).unwrap_or(""))
        });
        discussion.events = events;
        discussion.root = discussion.compute_root()?;
        Ok(discussion)
    }

    /// Exact canonical protected leaves in canonical order:
    /// schema, discussion ID, summary, anchor+occurrence, events.
    pub fn leaf_bytes(&self) -> Result<Vec<Vec<u8>>, CodecError> {
        validate_discussion_fields(self)?;
        let discussion_id = parse_discussion_id(&self.id)?;
        let occurrence = parse_occurrence_id(&self.occurrence)?;
        let ordered = ordered_events(&self.events)?;
        let event_xmls = event_xml_bytes(&ordered)?;
        Ok(canonical_discussion_leaves(
            discussion_id,
            occurrence,
            self.summary.as_bytes(),
            &self.anchor,
            &event_xmls,
        ))
    }

    /// Canonical stored XML including the `root` attribute.
    pub fn stored_xml(&self) -> Result<String, CodecError> {
        validate_discussion_fields(self)?;
        xml::write_discussion_xml(self, true)
    }

    /// Canonical XML with only the root `root` attribute omitted.
    pub fn protected_xml(&self) -> Result<String, CodecError> {
        validate_discussion_fields(self)?;
        xml::write_discussion_xml(self, false)
    }

    /// Exact canonical protected bytes for the summary leaf.
    pub fn protected_summary_bytes(&self) -> &[u8] {
        self.summary.as_bytes()
    }

    /// Recomputed Merkle root over summary, anchor, and ordered event leaves.
    pub fn compute_root(&self) -> Result<Sha1Digest, CodecError> {
        let leaves = self.leaf_bytes()?;
        let refs: Vec<&[u8]> = leaves.iter().map(Vec::as_slice).collect();
        Ok(discussion_root(&refs))
    }

    /// True only when the stored root equals the recomputed root.
    pub fn root_valid(&self) -> bool {
        self.compute_root()
            .map(|root| root == self.root)
            .unwrap_or(false)
    }

    /// Explicitly recomputes and stores the root after an intentional edit.
    pub fn recompute_root(&mut self) -> Result<Sha1Digest, CodecError> {
        let root = self.compute_root()?;
        self.root = root;
        Ok(root)
    }
}

pub fn marker_label(id: &str) -> String {
    format!("{MARKER_PREFIX}{id}")
}

pub fn marker_token(id: &str) -> String {
    format!("[^{MARKER_PREFIX}{id}]")
}

pub fn definition_header(id: &str, summary: &str) -> String {
    format!("[^{MARKER_PREFIX}{id}]: {summary}")
}

fn canonical_uuid_v7(value: &str) -> Result<(), String> {
    let Ok(parsed) = Uuid::parse_str(value) else {
        return Err(format!("`{value}` is not a canonical UUIDv7 string"));
    };
    if parsed.get_version_num() != 7
        || parsed.get_variant() != Variant::RFC4122
        || parsed.to_string() != value
    {
        return Err(format!(
            "`{value}` is not a canonical lowercase UUIDv7 string"
        ));
    }
    Ok(())
}

/// True only for canonical lowercase RFC 4122 UUIDv7 strings.
pub fn is_canonical_uuid_v7(value: &str) -> bool {
    canonical_uuid_v7(value).is_ok()
}

pub fn validate_id(id: &str) -> Result<(), CodecError> {
    parse_discussion_id(id).map(|_| ())
}

pub fn validate_occurrence(occurrence: &str) -> Result<(), CodecError> {
    parse_occurrence_id(occurrence).map(|_| ())
}

pub(crate) fn parse_discussion_id(id: &str) -> Result<DiscussionId, CodecError> {
    DiscussionId::parse(id).map_err(|_| {
        CodecError::InvalidId(format!(
            "invalid Teff discussion id `{id}`: expected canonical UUIDv7"
        ))
    })
}

pub(crate) fn parse_occurrence_id(occurrence: &str) -> Result<OccurrenceId, CodecError> {
    OccurrenceId::parse(occurrence).map_err(|_| {
        CodecError::InvalidOccurrence(format!(
            "invalid Teff occurrence id `{occurrence}`: expected canonical UUIDv7"
        ))
    })
}

pub fn validate_summary(summary: &str) -> Result<(), CodecError> {
    if summary.trim().is_empty() {
        return Err(CodecError::InvalidSummary(
            "human-readable summary must not be empty or whitespace-only".into(),
        ));
    }
    if summary.contains('\n') || summary.contains('\r') {
        return Err(CodecError::InvalidSummary(
            "human-readable summary must be a single Markdown line".into(),
        ));
    }
    Ok(())
}

pub fn validate_anchor(anchor: &Anchor) -> Result<(), CodecError> {
    let _ = anchor;
    Ok(())
}

fn attr_value<'a>(element: &'a EventElement, name: &str) -> Option<&'a str> {
    element
        .attributes
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn canonical_u64_attr(label: &str, raw: &str) -> Result<u64, CodecError> {
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(CodecError::InvalidEvent(format!(
            "{label} `{raw}` must be an unsigned decimal integer"
        )));
    }
    let value = raw
        .parse::<u64>()
        .map_err(|_| CodecError::InvalidEvent(format!("{label} `{raw}` is out of range")))?;
    if value.to_string() != raw {
        return Err(CodecError::InvalidEvent(format!(
            "{label} `{raw}` must use canonical decimal notation"
        )));
    }
    Ok(value)
}

fn canonical_usize_attr(label: &str, raw: &str) -> Result<usize, CodecError> {
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(CodecError::InvalidEvent(format!(
            "{label} `{raw}` must be an unsigned decimal integer"
        )));
    }
    let value = raw
        .parse::<usize>()
        .map_err(|_| CodecError::InvalidEvent(format!("{label} `{raw}` is out of range")))?;
    if value.to_string() != raw {
        return Err(CodecError::InvalidEvent(format!(
            "{label} `{raw}` must use canonical decimal notation"
        )));
    }
    Ok(value)
}

pub fn event_id(element: &EventElement) -> Result<&str, CodecError> {
    let Some((_, raw)) = element.attributes.first() else {
        return Err(CodecError::InvalidEvent(format!(
            "event element `{}` requires a leading `id` attribute",
            element.name
        )));
    };
    if element.attributes[0].0 != "id" {
        return Err(CodecError::InvalidEvent(format!(
            "event element `{}` must place `id` first",
            element.name
        )));
    }
    EventId::parse(raw).map_err(|_| {
        CodecError::InvalidEvent(format!(
            "event id `{raw}` must be a canonical UUIDv7 string"
        ))
    })?;
    Ok(raw.as_str())
}

fn proposal_fields_impl(element: &EventElement) -> Result<Option<ProposalFields>, CodecError> {
    let kind = attr_value(element, "kind");
    if kind != Some(PROPOSAL_EVENT_KIND) {
        if let Some(name) = PROPOSAL_ATTRS
            .iter()
            .find(|name| attr_value(element, name).is_some())
        {
            return Err(CodecError::InvalidEvent(format!(
                "proposal attribute `{name}` requires kind=\"{PROPOSAL_EVENT_KIND}\""
            )));
        }
        return Ok(None);
    }
    let mut values = Vec::with_capacity(PROPOSAL_ATTRS.len());
    for name in PROPOSAL_ATTRS {
        let Some(value) = attr_value(element, name) else {
            return Err(CodecError::InvalidEvent(format!(
                "proposal event is missing required `{name}` attribute"
            )));
        };
        values.push(value);
    }
    let version = values[0];
    VersionId::parse(version).map_err(|_| {
        CodecError::InvalidEvent(format!(
            "proposal version `{version}` must be a canonical UUIDv7 string"
        ))
    })?;
    let revision = canonical_u64_attr("proposal revision", values[1])?;
    let bytes = canonical_usize_attr("proposal bytes", values[2])?;
    let sha1 = Sha1Digest::from_hex_lower(values[3]).ok_or_else(|| {
        CodecError::InvalidEvent(
            "proposal sha1 must be 40 lowercase hexadecimal SHA-1 characters".into(),
        )
    })?;
    let replacement = values[4].to_string();
    Ok(Some(ProposalFields {
        version: version.to_string(),
        revision,
        bytes,
        sha1,
        replacement,
    }))
}

pub fn proposal_fields(element: &EventElement) -> Result<Option<ProposalFields>, CodecError> {
    validate_event_element(element)?;
    proposal_fields_impl(element)
}

pub fn validate_event_element(element: &EventElement) -> Result<(), CodecError> {
    if element.name == ANCHOR_ELEMENT || element.name == ROOT_ELEMENT {
        return Err(CodecError::InvalidEvent(format!(
            "reserved event element `{}`",
            element.name
        )));
    }
    if !element.name.starts_with("teff-") || !valid_xml_name(&element.name, true) {
        return Err(CodecError::InvalidEvent(format!(
            "invalid hyphenated Teff element name `{}`",
            element.name
        )));
    }
    if element.attributes.is_empty() {
        return Err(CodecError::InvalidEvent(format!(
            "event element `{}` requires a leading `id` attribute",
            element.name
        )));
    }
    let mut seen = std::collections::BTreeSet::new();
    for (name, value) in &element.attributes {
        if !valid_xml_name(name, false) {
            return Err(CodecError::InvalidEvent(format!(
                "invalid XML attribute name `{name}`"
            )));
        }
        if !seen.insert(name) {
            return Err(CodecError::InvalidEvent(format!(
                "duplicate XML attribute `{name}` on `{}`",
                element.name
            )));
        }
        validate_attr_value(name, value)?;
    }
    event_id(element)?;
    proposal_fields_impl(element)?;
    Ok(())
}

pub(crate) fn validate_attr_value(name: &str, value: &str) -> Result<(), CodecError> {
    let multiline = matches!(name, "text" | "body" | "value" | "replacement" | "reason");
    for ch in value.chars() {
        let code = ch as u32;
        let invalid = if multiline && matches!(ch, '\r' | '\n' | '\t') {
            false
        } else {
            matches!(ch, '\r' | '\n' | '\t')
                || code < 0x20
                || (0x7f..=0x9f).contains(&code)
                || matches!(code, 0xfffe | 0xffff)
        };
        if invalid {
            return Err(CodecError::InvalidEvent(format!(
                "attribute `{name}` contains XML-unsafe or normalization-changing control whitespace"
            )));
        }
    }
    Ok(())
}

pub(crate) fn valid_xml_name(name: &str, require_hyphen: bool) -> bool {
    let mut chars = name.bytes();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    if require_hyphen && !name.contains('-') {
        return false;
    }
    chars.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

pub(crate) fn ordered_events(events: &[EventElement]) -> Result<Vec<EventElement>, CodecError> {
    let mut seen = std::collections::BTreeSet::new();
    let mut keyed: Vec<(String, EventElement)> = Vec::with_capacity(events.len());
    for event in events {
        validate_event_element(event)?;
        let id = event_id(event)?.to_string();
        if !seen.insert(id.clone()) {
            return Err(CodecError::InvalidEvent(format!(
                "duplicate event id `{id}`"
            )));
        }
        keyed.push((id, event.clone()));
    }
    keyed.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(keyed.into_iter().map(|(_, event)| event).collect())
}

pub(crate) fn event_xml_bytes(ordered_events: &[EventElement]) -> Result<Vec<Vec<u8>>, CodecError> {
    ordered_events
        .iter()
        .map(xml::write_event_xml_bytes)
        .collect()
}

pub(crate) fn validate_discussion_fields(discussion: &Discussion) -> Result<(), CodecError> {
    validate_id(&discussion.id)?;
    validate_occurrence(&discussion.occurrence)?;
    validate_summary(&discussion.summary)?;
    validate_anchor(&discussion.anchor)?;
    let _ = ordered_events(&discussion.events)?;
    Ok(())
}

/// Ranges helper retained for callers that need exact raw slicing.
pub fn raw_slice<'a>(raw: &'a [u8], span: &Range<usize>) -> Option<&'a [u8]> {
    raw.get(span.clone())
}
