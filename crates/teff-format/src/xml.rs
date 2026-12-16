//! Strict metadata XML reading with `roxmltree` and canonical writing with
//! `quick-xml`.

use std::fmt;

use quick_xml::events::{BytesEnd, BytesStart, Event};
use quick_xml::writer::Writer;
use roxmltree::NodeType;

use crate::{
    ANCHOR_ELEMENT, Anchor, CodecError, Discussion, EventElement, ROOT_ELEMENT, SCHEMA_VERSION,
    Sha1Digest, ordered_events, validate_attr_value, validate_event_element, validate_occurrence,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedXml {
    pub occurrence: String,
    pub anchor: Anchor,
    pub events: Vec<EventElement>,
    pub stored_root: Sha1Digest,
    pub canonical_stored_xml: String,
    pub canonical_event_xmls: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XmlParseFailure {
    Malformed(String),
    TextNotAllowed(String),
    ImplicitClosingTag(String),
    InvalidStructure(String),
    InvalidAnchor(String),
    UnsortedEvents(String),
    DuplicateEvent(String),
    NonCanonicalXml(String),
}

impl fmt::Display for XmlParseFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(m)
            | Self::TextNotAllowed(m)
            | Self::ImplicitClosingTag(m)
            | Self::InvalidStructure(m)
            | Self::InvalidAnchor(m)
            | Self::UnsortedEvents(m)
            | Self::DuplicateEvent(m)
            | Self::NonCanonicalXml(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for XmlParseFailure {}

fn xml_error(error: impl fmt::Display) -> CodecError {
    CodecError::Xml(error.to_string())
}

fn start_element(
    writer: &mut Writer<Vec<u8>>,
    name: &str,
    attributes: &[(&str, &str)],
) -> Result<(), CodecError> {
    let mut start = BytesStart::new(name);
    for (key, value) in attributes {
        start.push_attribute((*key, *value));
    }
    writer.write_event(Event::Start(start)).map_err(xml_error)
}

fn end_element(writer: &mut Writer<Vec<u8>>, name: &str) -> Result<(), CodecError> {
    writer
        .write_event(Event::End(BytesEnd::new(name)))
        .map_err(xml_error)
}

fn write_empty_style_element(
    writer: &mut Writer<Vec<u8>>,
    name: &str,
    attributes: &[(&str, &str)],
) -> Result<(), CodecError> {
    start_element(writer, name, attributes)?;
    end_element(writer, name)
}

pub(crate) fn write_event_xml_bytes(event: &EventElement) -> Result<Vec<u8>, CodecError> {
    validate_event_element(event)?;
    let mut writer = Writer::new(Vec::new());
    let attributes: Vec<(&str, &str)> = event
        .attributes
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    write_empty_style_element(&mut writer, &event.name, &attributes)?;
    Ok(writer.into_inner())
}

fn write_discussion_xml_parts(
    occurrence: &str,
    anchor: &Anchor,
    ordered_events: &[EventElement],
    stored_root: Option<Sha1Digest>,
) -> Result<String, CodecError> {
    validate_occurrence(occurrence)?;
    let mut writer = Writer::new(Vec::new());
    let root_hex = stored_root.map(|root| root.to_hex());
    let mut root_attrs: Vec<(&str, &str)> = vec![("version", SCHEMA_VERSION)];
    if let Some(hex) = root_hex.as_deref() {
        root_attrs.push(("root", hex));
    }
    start_element(&mut writer, ROOT_ELEMENT, &root_attrs)?;

    let bytes_text = anchor.byte_length.to_string();
    let sha1_text = anchor.expected_sha1.to_hex();
    write_empty_style_element(
        &mut writer,
        ANCHOR_ELEMENT,
        &[
            ("occurrence", occurrence),
            ("bytes", &bytes_text),
            ("sha1", &sha1_text),
        ],
    )?;

    for event in ordered_events {
        let attributes: Vec<(&str, &str)> = event
            .attributes
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        write_empty_style_element(&mut writer, &event.name, &attributes)?;
    }

    end_element(&mut writer, ROOT_ELEMENT)?;
    String::from_utf8(writer.into_inner()).map_err(xml_error)
}

pub(crate) fn write_discussion_xml(
    discussion: &Discussion,
    include_root: bool,
) -> Result<String, CodecError> {
    let ordered = ordered_events(&discussion.events)?;
    write_discussion_xml_parts(
        &discussion.occurrence,
        &discussion.anchor,
        &ordered,
        include_root.then_some(discussion.root),
    )
}

/// Strictly parses one canonical `teff-review` XML element from metadata.
///
/// The returned stored root is data only; callers must recompute the Merkle
/// root from domain-tagged leaves and never treat XML parsing as proof of
/// integrity. Any XML whitespace/formatting deviation from canonical bytes is
/// rejected rather than normalized away.
pub fn parse_metadata_xml(xml: &str) -> Result<ParsedXml, XmlParseFailure> {
    if xml.is_empty() || xml != xml.trim() {
        return Err(XmlParseFailure::NonCanonicalXml(
            "metadata XML must not have leading or trailing whitespace".into(),
        ));
    }
    if xml.contains('\n') || xml.contains('\r') {
        return Err(XmlParseFailure::NonCanonicalXml(
            "metadata XML must be a single canonical line".into(),
        ));
    }
    if !xml.starts_with(&format!("<{ROOT_ELEMENT}"))
        || !xml.ends_with(&format!("</{ROOT_ELEMENT}>"))
    {
        return Err(XmlParseFailure::InvalidStructure(format!(
            "metadata must be one explicit `{ROOT_ELEMENT}` root element"
        )));
    }
    let document = roxmltree::Document::parse(xml)
        .map_err(|error| XmlParseFailure::Malformed(format!("malformed metadata XML: {error}")))?;
    let root = document.root_element();
    if root.tag_name().name() != ROOT_ELEMENT {
        return Err(XmlParseFailure::InvalidStructure(format!(
            "metadata root must be `{ROOT_ELEMENT}`"
        )));
    }
    if root.tag_name().namespace().is_some() {
        return Err(XmlParseFailure::InvalidStructure(
            "metadata elements must not use XML namespaces".into(),
        ));
    }

    // Validate every node: namespaces, explicit closing tags, and no text nodes.
    for node in root.descendants() {
        match node.node_type() {
            NodeType::Element => {
                if node != root {
                    let name = node.tag_name().name();
                    if node.tag_name().namespace().is_some() {
                        return Err(XmlParseFailure::InvalidStructure(format!(
                            "element `{name}` must not use an XML namespace"
                        )));
                    }
                    if !name.starts_with("teff-") || !name.contains('-') {
                        return Err(XmlParseFailure::InvalidStructure(format!(
                            "element `{name}` is not a hyphenated `teff-` element"
                        )));
                    }
                }
                let raw = xml
                    .get(node.range())
                    .ok_or_else(|| XmlParseFailure::InvalidStructure("invalid XML span".into()))?;
                let name = node.tag_name().name();
                let explicit_close = format!("</{name}>");
                if !raw.ends_with(&explicit_close) {
                    return Err(XmlParseFailure::ImplicitClosingTag(format!(
                        "custom XML element `{name}` must use an explicit closing tag"
                    )));
                }
            }
            NodeType::Text => {
                return Err(XmlParseFailure::TextNotAllowed(
                    "metadata XML must not contain text nodes, including whitespace".into(),
                ));
            }
            NodeType::Comment | NodeType::PI => {
                return Err(XmlParseFailure::InvalidStructure(
                    "comments and processing instructions are not allowed in metadata XML".into(),
                ));
            }
            NodeType::Root => {}
        }
    }

    let root_attributes: Vec<_> = root.attributes().collect();
    if root_attributes.len() != 2
        || root_attributes[0].name() != "version"
        || root_attributes[1].name() != "root"
        || root_attributes
            .iter()
            .any(|attr| attr.namespace().is_some())
    {
        return Err(XmlParseFailure::InvalidStructure(format!(
            "`{ROOT_ELEMENT}` requires ordered `version` and `root` attributes only"
        )));
    }
    if root_attributes[0].value() != SCHEMA_VERSION {
        return Err(XmlParseFailure::InvalidStructure(format!(
            "unsupported `{ROOT_ELEMENT}` schema version `{}`",
            root_attributes[0].value()
        )));
    }
    let stored_root = Sha1Digest::from_hex_lower(root_attributes[1].value()).ok_or_else(|| {
        XmlParseFailure::InvalidStructure(
            "metadata root attribute must be 40 lowercase hexadecimal SHA-1 characters".into(),
        )
    })?;

    let mut child_elements = root.children().filter(|child| child.is_element());
    let anchor_node = child_elements.next().ok_or_else(|| {
        XmlParseFailure::InvalidStructure(format!(
            "`{ROOT_ELEMENT}` requires a leading `{ANCHOR_ELEMENT}` child"
        ))
    })?;
    if anchor_node.tag_name().name() != ANCHOR_ELEMENT {
        return Err(XmlParseFailure::InvalidStructure(format!(
            "first child of `{ROOT_ELEMENT}` must be `{ANCHOR_ELEMENT}`"
        )));
    }
    if anchor_node.children().any(|child| child.is_element()) {
        return Err(XmlParseFailure::InvalidAnchor(
            "anchor must not contain child elements".into(),
        ));
    }
    let anchor_attributes: Vec<_> = anchor_node.attributes().collect();
    if anchor_attributes.len() != 3
        || anchor_attributes[0].name() != "occurrence"
        || anchor_attributes[1].name() != "bytes"
        || anchor_attributes[2].name() != "sha1"
        || anchor_attributes
            .iter()
            .any(|attr| attr.namespace().is_some())
    {
        return Err(XmlParseFailure::InvalidAnchor(
            "anchor requires ordered `occurrence`, `bytes`, and `sha1` attributes only".into(),
        ));
    }
    let occurrence = anchor_attributes[0].value().to_string();
    if validate_occurrence(&occurrence).is_err() {
        return Err(XmlParseFailure::InvalidAnchor(
            "anchor occurrence must be a canonical UUIDv7 string".into(),
        ));
    }
    let bytes_text = anchor_attributes[1].value();
    if bytes_text.is_empty() || !bytes_text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(XmlParseFailure::InvalidAnchor(
            "anchor bytes attribute must be an unsigned decimal integer".into(),
        ));
    }
    let selected_utf8_bytes = bytes_text.parse::<usize>().map_err(|_| {
        XmlParseFailure::InvalidAnchor("anchor bytes attribute is out of range".into())
    })?;
    if selected_utf8_bytes.to_string() != bytes_text {
        return Err(XmlParseFailure::InvalidAnchor(
            "anchor bytes attribute must use canonical decimal notation".into(),
        ));
    }
    let expected_sha1 =
        Sha1Digest::from_hex_lower(anchor_attributes[2].value()).ok_or_else(|| {
            XmlParseFailure::InvalidAnchor(
                "anchor sha1 attribute must be 40 lowercase hexadecimal SHA-1 characters".into(),
            )
        })?;
    let anchor = Anchor::new(0, selected_utf8_bytes, expected_sha1);

    let mut events = Vec::new();
    let mut previous_id: Option<String> = None;
    for child in child_elements {
        let name = child.tag_name().name().to_string();
        if name == ANCHOR_ELEMENT || name == ROOT_ELEMENT {
            return Err(XmlParseFailure::InvalidStructure(format!(
                "reserved metadata element `{name}`"
            )));
        }
        if child.children().any(|node| node.is_element()) {
            return Err(XmlParseFailure::InvalidStructure(format!(
                "event element `{name}` must not contain nested elements"
            )));
        }
        let mut attributes = Vec::new();
        for attr in child.attributes() {
            if attr.namespace().is_some() {
                return Err(XmlParseFailure::InvalidStructure(format!(
                    "attribute `{}` on `{name}` must not use an XML namespace",
                    attr.name()
                )));
            }
            validate_attr_value(attr.name(), attr.value())
                .map_err(|error| XmlParseFailure::InvalidStructure(error.to_string()))?;
            attributes.push((attr.name().to_string(), attr.value().to_string()));
        }
        let element = EventElement { name, attributes };
        validate_event_element(&element)
            .map_err(|error| XmlParseFailure::InvalidStructure(error.to_string()))?;
        let id = element
            .id()
            .map_err(|error| XmlParseFailure::InvalidStructure(error.to_string()))?;
        if let Some(previous) = previous_id.as_deref() {
            if id == previous {
                return Err(XmlParseFailure::DuplicateEvent(format!(
                    "duplicate event id `{id}`"
                )));
            }
            if id < previous {
                return Err(XmlParseFailure::UnsortedEvents(format!(
                    "events must be ordered by ascending canonical UUIDv7 string (got {id} after {previous})"
                )));
            }
        }
        previous_id = Some(id.to_string());
        events.push(element);
    }

    let canonical_stored_xml =
        write_discussion_xml_parts(&occurrence, &anchor, &events, Some(stored_root))
            .map_err(|error| XmlParseFailure::InvalidStructure(error.to_string()))?;
    if canonical_stored_xml != xml {
        return Err(XmlParseFailure::NonCanonicalXml(
            "metadata XML formatting differs from exact canonical bytes".into(),
        ));
    }
    let canonical_event_xmls = events
        .iter()
        .map(write_event_xml_bytes)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| XmlParseFailure::InvalidStructure(error.to_string()))?;

    Ok(ParsedXml {
        occurrence,
        anchor,
        events,
        stored_root,
        canonical_stored_xml,
        canonical_event_xmls,
    })
}
