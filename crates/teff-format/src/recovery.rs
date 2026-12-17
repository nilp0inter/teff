//! Explicit, narrow recovery primitives for isolated Teff discussions.
//!
//! Recovery never guesses associations and never repairs malformed XML or
//! ambiguous boundaries. It operates only on one unambiguous discussion span.

use std::collections::BTreeSet;
use std::fmt;
use std::ops::Range;

use crate::document::render_definition_block;
use crate::{
    CodecError, DiagnosticKind, Discussion, Document, EventElement, ParsedDiscussion,
    definition_header, event_id, marker_token, validate_event_element,
};

/// Typed refusal reasons for explicit recovery operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryError {
    MissingDiscussion,
    AmbiguousBoundaries,
    MalformedMetadata,
    NoCorruption,
    InvalidAuditEvent,
    AssociationFailure,
}

impl fmt::Display for RecoveryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MissingDiscussion => "target discussion is missing",
            Self::AmbiguousBoundaries => "document contains ambiguous Teff boundaries",
            Self::MalformedMetadata => "target metadata is malformed or unparseable",
            Self::NoCorruption => "target discussion root is already intact",
            Self::InvalidAuditEvent => "audit event is invalid or collides with an existing id",
            Self::AssociationFailure => "target marker/definition association is not unambiguous",
        })
    }
}

impl std::error::Error for RecoveryError {}

impl From<CodecError> for RecoveryError {
    fn from(_: CodecError) -> Self {
        Self::AssociationFailure
    }
}

impl Document {
    /// Explicitly removes one unambiguous discussion's marker token, full
    /// definition block, and canonical footer separator line before it. Every
    /// other raw byte is preserved and the result is verified to parse cleanly
    /// with an unchanged projected body.
    pub fn recover_remove(&self, discussion_id: &str) -> Result<Vec<u8>, RecoveryError> {
        if let Some(issue) = self.structural_issue() {
            return Err(issue);
        }
        let record = self.unique_discussion(discussion_id)?;
        let marker_span = self.validate_target_spans(record)?;

        let mut spans = vec![marker_span, record.definition_span.clone()];
        if let Some(separator) = self.definition_separator_span(record.definition_span.start) {
            let next_definition = self
                .discussions()
                .iter()
                .filter(|other| other.id != record.id)
                .map(|other| &other.definition_span)
                .filter(|span| span.start >= record.definition_span.end)
                .min_by_key(|span| span.start);
            // If the next definition has no separator of its own (adjacent
            // definitions), the target separator becomes the next
            // definition's separator. Keep it so visible body bytes and the
            // next definition's projected boundary stay unchanged.
            let next_has_separator = next_definition
                .map(|span| self.definition_separator_span(span.start).is_some())
                .unwrap_or(true);
            if next_has_separator {
                spans.push(separator);
            }
        }
        spans.sort_by_key(|span| span.start);
        if spans
            .iter()
            .any(|span| span.start >= span.end || span.end > self.raw().len())
            || spans.windows(2).any(|pair| pair[0].end > pair[1].start)
        {
            return Err(RecoveryError::AssociationFailure);
        }

        let raw = self.raw();
        let removed_bytes: usize = spans.iter().map(|span| span.end - span.start).sum();
        let mut output = Vec::with_capacity(raw.len() - removed_bytes);
        let mut cursor = 0usize;
        for span in &spans {
            if span.start < cursor {
                return Err(RecoveryError::AssociationFailure);
            }
            output.extend_from_slice(&raw[cursor..span.start]);
            cursor = span.end;
        }
        output.extend_from_slice(&raw[cursor..]);

        let reparsed = Document::parse(&output);
        if !reparsed.is_valid()
            || !reparsed.diagnostics().is_empty()
            || !reparsed.quarantine().is_empty()
            || reparsed.discussion(discussion_id).is_some()
            || reparsed.body() != self.body()
        {
            return Err(RecoveryError::AssociationFailure);
        }
        Ok(output)
    }

    /// Explicitly accepts the current canonical fields of a root-corrupt
    /// discussion by appending the caller's audit event and recomputing the
    /// root. Malformed XML, ambiguous boundaries and intact roots are refused.
    pub fn recover_accept_current(
        &self,
        discussion_id: &str,
        audit_event: EventElement,
    ) -> Result<Vec<u8>, RecoveryError> {
        validate_event_element(&audit_event).map_err(|_| RecoveryError::InvalidAuditEvent)?;
        let audit_id = event_id(&audit_event)
            .map_err(|_| RecoveryError::InvalidAuditEvent)?
            .to_string();
        let mut all_ids = self.all_known_ids()?;
        if !all_ids.insert(audit_id) {
            return Err(RecoveryError::InvalidAuditEvent);
        }

        if let Some(issue) = self.structural_issue() {
            return Err(issue);
        }
        let record = self.unique_discussion(discussion_id)?;
        self.validate_target_spans(record)?;
        if record.root_valid {
            return Err(RecoveryError::NoCorruption);
        }

        let mut events = record.events.clone();
        events.push(audit_event);
        let updated = Discussion::new(
            record.id.clone(),
            record.occurrence.clone(),
            record.summary.clone(),
            record.anchor.clone(),
            events,
        )
        .map_err(|_| RecoveryError::MalformedMetadata)?;
        let mut replacement = render_definition_block(&updated)
            .map_err(|_| RecoveryError::MalformedMetadata)?
            .into_bytes();
        let original_span = record.definition_span.clone();
        let raw = self.raw();
        let original = raw
            .get(original_span.clone())
            .ok_or(RecoveryError::AssociationFailure)?;
        if !original.ends_with(b"\n") && replacement.last() == Some(&b'\n') {
            replacement.pop();
        }

        let mut output = Vec::with_capacity(raw.len() - original_span.len() + replacement.len());
        output.extend_from_slice(&raw[..original_span.start]);
        output.extend_from_slice(&replacement);
        output.extend_from_slice(&raw[original_span.end..]);

        let reparsed = Document::parse(&output);
        if let Some(issue) = reparsed.structural_issue() {
            return Err(issue);
        }
        let Some(updated_record) = reparsed.discussion(&record.id) else {
            return Err(RecoveryError::AssociationFailure);
        };
        if !updated_record.root_valid {
            return Err(RecoveryError::AssociationFailure);
        }
        if updated_record.events != updated.events
            || updated_record.occurrence != updated.occurrence
            || updated_record.summary != updated.summary
            || updated_record.definition_span.start != original_span.start
        {
            return Err(RecoveryError::AssociationFailure);
        }
        Ok(output)
    }

    fn structural_issue(&self) -> Option<RecoveryError> {
        let mut malformed = false;
        let mut association = false;
        for diagnostic in self.diagnostics() {
            match diagnostic.kind {
                DiagnosticKind::RootMismatch => {}
                DiagnosticKind::AmbiguousBoundary
                | DiagnosticKind::UnexpectedTeffSyntax
                | DiagnosticKind::MalformedDefinition => {
                    return Some(RecoveryError::AmbiguousBoundaries);
                }
                DiagnosticKind::MalformedXml
                | DiagnosticKind::InvalidXmlStructure
                | DiagnosticKind::XmlTextNotAllowed
                | DiagnosticKind::ImplicitClosingTag
                | DiagnosticKind::InvalidAnchor
                | DiagnosticKind::UnsortedEvents
                | DiagnosticKind::DuplicateEvent
                | DiagnosticKind::NonCanonicalXml
                | DiagnosticKind::InvalidUtf8
                | DiagnosticKind::InvalidSummary => malformed = true,
                DiagnosticKind::OrphanMarker
                | DiagnosticKind::OrphanDefinition
                | DiagnosticKind::DuplicateMarker
                | DiagnosticKind::DuplicateDefinition
                | DiagnosticKind::UnsortedDefinitions
                | DiagnosticKind::DefinitionsNotAtEnd
                | DiagnosticKind::InvalidId
                | DiagnosticKind::InvalidMarker => association = true,
            }
        }
        if malformed {
            Some(RecoveryError::MalformedMetadata)
        } else if association {
            Some(RecoveryError::AssociationFailure)
        } else {
            None
        }
    }

    fn unique_discussion(&self, discussion_id: &str) -> Result<&ParsedDiscussion, RecoveryError> {
        let mut matches = self
            .discussions()
            .iter()
            .filter(|record| record.id == discussion_id);
        let Some(record) = matches.next() else {
            return Err(RecoveryError::MissingDiscussion);
        };
        if matches.next().is_some() {
            return Err(RecoveryError::AssociationFailure);
        }
        Ok(record)
    }

    fn validate_target_spans(
        &self,
        record: &ParsedDiscussion,
    ) -> Result<Range<usize>, RecoveryError> {
        let raw = self.raw();
        let mut markers = self
            .markers()
            .iter()
            .filter(|marker| marker.id == record.id);
        let Some(marker) = markers.next() else {
            return Err(RecoveryError::AssociationFailure);
        };
        if markers.next().is_some() {
            return Err(RecoveryError::AmbiguousBoundaries);
        }
        if marker.span != record.marker_span {
            return Err(RecoveryError::AssociationFailure);
        }
        let expected_marker = marker_token(&record.id);
        if raw.get(marker.span.clone()) != Some(expected_marker.as_bytes()) {
            return Err(RecoveryError::AssociationFailure);
        }
        let definition_span = record.definition_span.clone();
        let Some(definition) = raw.get(definition_span.clone()) else {
            return Err(RecoveryError::AssociationFailure);
        };
        let expected_header = definition_header(&record.id, &record.summary);
        if !definition.starts_with(expected_header.as_bytes())
            || !(definition.ends_with(b"</details>") || definition.ends_with(b"</details>\n"))
        {
            return Err(RecoveryError::AssociationFailure);
        }
        if marker.span.start < definition_span.end && definition_span.start < marker.span.end {
            return Err(RecoveryError::AssociationFailure);
        }
        for other in self.markers() {
            if other.id != record.id
                && marker.span.start < other.span.end
                && other.span.start < marker.span.end
            {
                return Err(RecoveryError::AmbiguousBoundaries);
            }
            if other.id != record.id
                && definition_span.start < other.span.end
                && other.span.start < definition_span.end
            {
                return Err(RecoveryError::AssociationFailure);
            }
        }
        for other in self.discussions() {
            if other.id != record.id
                && definition_span.start < other.definition_span.end
                && other.definition_span.start < definition_span.end
            {
                return Err(RecoveryError::AssociationFailure);
            }
        }
        Ok(marker.span.clone())
    }

    fn all_known_ids(&self) -> Result<BTreeSet<String>, RecoveryError> {
        let mut ids = BTreeSet::new();
        for record in self.discussions() {
            ids.insert(record.id.clone());
            ids.insert(record.occurrence.clone());
            for event in &record.events {
                ids.insert(
                    event_id(event)
                        .map_err(|_| RecoveryError::AssociationFailure)?
                        .to_string(),
                );
                if let Some(fields) = event
                    .proposal_fields()
                    .map_err(|_| RecoveryError::AssociationFailure)?
                {
                    ids.insert(fields.version);
                }
            }
        }
        Ok(ids)
    }
}
