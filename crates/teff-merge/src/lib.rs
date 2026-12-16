//! Pure semantic three-way merge for Teff documents.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Range;

use diffy::{ConflictStyle, IncompleteHunkStyle, MergeOptions};
use teff_format::{
    Anchor, CodecError, Diagnostic, Discussion, Document, EventElement, Sha1Digest, encode,
    marker_token,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Base,
    Ours,
    Theirs,
}

impl fmt::Display for Side {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Base => "base",
            Self::Ours => "ours",
            Self::Theirs => "theirs",
        })
    }
}

/// Invalid or ambiguous input document, identified by side and diagnostics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputError {
    pub side: Side,
    pub diagnostics: Vec<Diagnostic>,
}

impl fmt::Display for InputError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} document is invalid", self.side)?;
        if let Some(first) = self.diagnostics.first() {
            write!(formatter, ": {:?}: {}", first.kind, first.message)?;
        }
        Ok(())
    }
}

impl std::error::Error for InputError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeError {
    Input(InputError),
    Codec(CodecError),
    DiffOutput(String),
    SummaryRenderer(String),
}

impl fmt::Display for MergeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input(error) => error.fmt(formatter),
            Self::Codec(error) => error.fmt(formatter),
            Self::DiffOutput(message) => write!(formatter, "unexpected diff output: {message}"),
            Self::SummaryRenderer(message) => {
                write!(formatter, "summary renderer failed: {message}")
            }
        }
    }
}

impl std::error::Error for MergeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Input(error) => Some(error),
            Self::Codec(error) => Some(error),
            Self::DiffOutput(_) | Self::SummaryRenderer(_) => None,
        }
    }
}

impl From<CodecError> for MergeError {
    fn from(error: CodecError) -> Self {
        Self::Codec(error)
    }
}

/// Three-way body conflict hunk, in diff3 shape.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyConflict {
    pub base: Vec<u8>,
    pub ours: Vec<u8>,
    pub theirs: Vec<u8>,
}

/// Protected anchor identity: occurrence plus selection length and digest.
/// Absolute marker endpoints are derived from the merged body and are not
/// part of this identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnchorIdentity {
    pub occurrence: String,
    pub byte_length: usize,
    pub expected_sha1: Sha1Digest,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiscussionConflictKind {
    AnchorOccurrence {
        base: Option<AnchorIdentity>,
        ours: AnchorIdentity,
        theirs: AnchorIdentity,
    },
    Summary {
        base: Option<String>,
        ours: String,
        theirs: String,
    },
    EventIdCollision {
        event_id: String,
        ours: EventElement,
        theirs: EventElement,
    },
    EventIdAcrossDiscussions {
        event_id: String,
        first_discussion: String,
        second_discussion: String,
    },
    DeleteVsModify,
    CleanupVsReply,
    MarkerAssociation {
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscussionConflict {
    pub discussion_id: String,
    pub kind: DiscussionConflictKind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConflictReport {
    pub body: Vec<BodyConflict>,
    pub definitions: Vec<DiscussionConflict>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeOutcome {
    Clean(Vec<u8>),
    Conflicts(ConflictReport),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyChoice {
    Base,
    Ours,
    Theirs,
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscussionChoice {
    Base,
    Ours,
    Theirs,
    Delete,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConflictPlan {
    pub body: BTreeMap<usize, BodyChoice>,
    pub discussions: BTreeMap<String, DiscussionChoice>,
}

impl ConflictPlan {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn choose_body(mut self, index: usize, choice: BodyChoice) -> Self {
        self.body.insert(index, choice);
        self
    }

    pub fn choose_discussion(
        mut self,
        discussion_id: impl Into<String>,
        choice: DiscussionChoice,
    ) -> Self {
        self.discussions.insert(discussion_id.into(), choice);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveError {
    Merge(MergeError),
    MissingBodyChoice {
        index: usize,
    },
    ExtraBodyChoice {
        index: usize,
    },
    MissingDiscussionChoice {
        discussion_id: String,
    },
    ExtraDiscussionChoice {
        discussion_id: String,
    },
    UnavailableChoice {
        discussion_id: String,
        choice: DiscussionChoice,
    },
    MarkerAssociation {
        discussion_id: Option<String>,
        message: String,
    },
}

impl fmt::Display for ResolveError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Merge(error) => error.fmt(formatter),
            Self::MissingBodyChoice { index } => {
                write!(formatter, "missing body choice for hunk {index}")
            }
            Self::ExtraBodyChoice { index } => {
                write!(formatter, "extra body choice for nonexistent hunk {index}")
            }
            Self::MissingDiscussionChoice { discussion_id } => {
                write!(formatter, "missing discussion choice for `{discussion_id}`")
            }
            Self::ExtraDiscussionChoice { discussion_id } => write!(
                formatter,
                "extra discussion choice for unconflicted discussion `{discussion_id}`"
            ),
            Self::UnavailableChoice {
                discussion_id,
                choice,
            } => write!(
                formatter,
                "choice {choice:?} is unavailable for discussion `{discussion_id}`"
            ),
            Self::MarkerAssociation {
                discussion_id,
                message,
            } => match discussion_id {
                Some(discussion_id) => write!(
                    formatter,
                    "marker association for discussion `{discussion_id}`: {message}"
                ),
                None => write!(formatter, "marker association: {message}"),
            },
        }
    }
}

impl std::error::Error for ResolveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Merge(error) => Some(error),
            _ => None,
        }
    }
}

impl From<MergeError> for ResolveError {
    fn from(error: MergeError) -> Self {
        Self::Merge(error)
    }
}

impl From<CodecError> for ResolveError {
    fn from(error: CodecError) -> Self {
        Self::Merge(MergeError::Codec(error))
    }
}

struct SideDocument {
    body_with_markers: Vec<u8>,
    definitions: BTreeMap<String, Discussion>,
}

fn parse_input(side: Side, raw: &[u8]) -> Result<Document, MergeError> {
    let document = Document::parse(raw);
    if document.is_valid() {
        Ok(document)
    } else {
        Err(MergeError::Input(InputError {
            side,
            diagnostics: document.diagnostics().to_vec(),
        }))
    }
}

fn split_document(document: &Document) -> SideDocument {
    let raw = document.raw();
    let mut definition_starts: Vec<usize> = document
        .discussions()
        .iter()
        .map(|record| record.definition_span.start)
        .collect();
    definition_starts.sort_unstable();
    let body_end = definition_starts.first().copied().unwrap_or(raw.len());
    let mut definitions = BTreeMap::new();
    for record in document.discussions() {
        definitions.insert(record.id.clone(), record.to_discussion());
    }
    SideDocument {
        body_with_markers: raw[..body_end].to_vec(),
        definitions,
    }
}

fn marker_line(marker: u8, length: usize, label: &[u8]) -> Vec<u8> {
    let mut line = vec![marker; length];
    if !label.is_empty() {
        line.push(b' ');
        line.extend_from_slice(label);
    }
    line.push(b'\n');
    line
}

fn safe_marker_length(inputs: [&[u8]; 3]) -> usize {
    let mut max_run = 0usize;
    for input in inputs {
        let mut last = 0u8;
        let mut run = 0usize;
        for &byte in input {
            if matches!(byte, b'<' | b'|' | b'=' | b'>') {
                if run > 0 && byte == last {
                    run += 1;
                } else {
                    last = byte;
                    run = 1;
                }
                max_run = max_run.max(run);
            } else {
                run = 0;
            }
        }
    }
    max_run.saturating_add(1).max(7)
}

fn split_lines(bytes: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    let mut start = 0usize;
    while start < bytes.len() {
        let end = bytes[start..]
            .iter()
            .position(|&byte| byte == b'\n')
            .map(|offset| start + offset + 1)
            .unwrap_or(bytes.len());
        lines.push(&bytes[start..end]);
        start = end;
    }
    lines
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum BodyPart {
    Context(Vec<u8>),
    Conflict(BodyConflict),
}

fn parse_body_conflicts(
    marked: &[u8],
    marker_len: usize,
) -> Result<(Vec<BodyPart>, Vec<BodyConflict>), MergeError> {
    let start_marker = marker_line(b'<', marker_len, b"ours");
    let base_marker = marker_line(b'|', marker_len, b"original");
    let separator = marker_line(b'=', marker_len, b"");
    let end_marker = marker_line(b'>', marker_len, b"theirs");
    let lines = split_lines(marked);
    let mut parts = Vec::new();
    let mut context = Vec::new();
    let mut conflicts = Vec::new();
    let mut index = 0usize;
    while index < lines.len() {
        if lines[index] != start_marker.as_slice() {
            context.extend_from_slice(lines[index]);
            index += 1;
            continue;
        }
        if !context.is_empty() {
            parts.push(BodyPart::Context(std::mem::take(&mut context)));
        }
        index += 1;
        let mut ours = Vec::new();
        while index < lines.len()
            && lines[index] != base_marker.as_slice()
            && lines[index] != separator.as_slice()
        {
            ours.extend_from_slice(lines[index]);
            index += 1;
        }
        let mut base = Vec::new();
        if index < lines.len() && lines[index] == base_marker.as_slice() {
            index += 1;
            while index < lines.len() && lines[index] != separator.as_slice() {
                base.extend_from_slice(lines[index]);
                index += 1;
            }
        }
        if index >= lines.len() || lines[index] != separator.as_slice() {
            return Err(MergeError::DiffOutput(
                "unterminated body conflict hunk".into(),
            ));
        }
        index += 1;
        let mut theirs = Vec::new();
        while index < lines.len() && lines[index] != end_marker.as_slice() {
            theirs.extend_from_slice(lines[index]);
            index += 1;
        }
        if index >= lines.len() || lines[index] != end_marker.as_slice() {
            return Err(MergeError::DiffOutput(
                "unterminated body conflict hunk".into(),
            ));
        }
        index += 1;
        let conflict = BodyConflict { base, ours, theirs };
        parts.push(BodyPart::Conflict(conflict.clone()));
        conflicts.push(conflict);
    }
    if !context.is_empty() {
        parts.push(BodyPart::Context(context));
    }
    if conflicts.is_empty() {
        return Err(MergeError::DiffOutput(
            "conflict output contained no hunks".into(),
        ));
    }
    Ok((parts, conflicts))
}

enum BodyMerge {
    Clean(Vec<u8>),
    Conflicts {
        parts: Vec<BodyPart>,
        hunks: Vec<BodyConflict>,
    },
}

fn merge_bodies(base: &[u8], ours: &[u8], theirs: &[u8]) -> Result<BodyMerge, MergeError> {
    let marker_len = safe_marker_length([base, ours, theirs]);
    let mut options = MergeOptions::new();
    options.set_conflict_style(ConflictStyle::Diff3);
    options.set_conflict_marker_length(marker_len);
    options.set_incomplete_hunk_style(IncompleteHunkStyle::Git);
    match options.merge_bytes(base, ours, theirs) {
        Ok(merged) => Ok(BodyMerge::Clean(merged)),
        Err(marked) => {
            let (parts, hunks) = parse_body_conflicts(&marked, marker_len)?;
            Ok(BodyMerge::Conflicts { parts, hunks })
        }
    }
}

fn anchor_identity(discussion: &Discussion) -> AnchorIdentity {
    AnchorIdentity {
        occurrence: discussion.occurrence.clone(),
        byte_length: discussion.anchor.byte_length,
        expected_sha1: discussion.anchor.expected_sha1,
    }
}

fn same_semantic(left: &Discussion, right: &Discussion) -> bool {
    left.id == right.id
        && anchor_identity(left) == anchor_identity(right)
        && left.summary == right.summary
        && left.events == right.events
}

fn same_state(left: Option<&Discussion>, right: Option<&Discussion>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => same_semantic(left, right),
        _ => false,
    }
}

fn merge_field<T: Clone + PartialEq>(base: Option<&T>, ours: &T, theirs: &T) -> Result<T, ()> {
    if ours == theirs {
        Ok(ours.clone())
    } else if base == Some(ours) {
        Ok(theirs.clone())
    } else if base == Some(theirs) {
        Ok(ours.clone())
    } else {
        Err(())
    }
}

fn events_by_id(events: &[EventElement]) -> Result<BTreeMap<String, EventElement>, MergeError> {
    let mut by_id = BTreeMap::new();
    for event in events {
        let id = event.id()?.to_string();
        by_id.insert(id, event.clone());
    }
    Ok(by_id)
}

fn union_events(
    ours_events: &BTreeMap<String, EventElement>,
    theirs_events: &BTreeMap<String, EventElement>,
) -> (Vec<EventElement>, Vec<(String, EventElement, EventElement)>) {
    let mut ids: BTreeSet<String> = BTreeSet::new();
    ids.extend(ours_events.keys().cloned());
    ids.extend(theirs_events.keys().cloned());
    let mut merged = Vec::new();
    let mut collisions = Vec::new();
    for id in ids {
        match (ours_events.get(&id), theirs_events.get(&id)) {
            (Some(ours_event), Some(theirs_event)) if ours_event == theirs_event => {
                merged.push(ours_event.clone());
            }
            (Some(ours_event), Some(theirs_event)) => {
                collisions.push((id, ours_event.clone(), theirs_event.clone()));
            }
            (Some(event), None) | (None, Some(event)) => merged.push(event.clone()),
            (None, None) => {}
        }
    }
    (merged, collisions)
}

fn is_pure_reply_extension(base: &Discussion, modified: &Discussion) -> bool {
    if anchor_identity(base) != anchor_identity(modified) {
        return false;
    }
    let (Ok(base_events), Ok(modified_events)) =
        (events_by_id(&base.events), events_by_id(&modified.events))
    else {
        return false;
    };
    modified_events.len() > base_events.len()
        && base_events
            .iter()
            .all(|(id, event)| modified_events.get(id) == Some(event))
}

fn merge_both_present<F>(
    id: &str,
    base: Option<&Discussion>,
    ours: &Discussion,
    theirs: &Discussion,
    summarize: &F,
    conflicts: &mut Vec<DiscussionConflict>,
) -> Result<Option<Discussion>, MergeError>
where
    F: Fn(&str, &str, &Anchor, &[EventElement]) -> Result<String, MergeError>,
{
    let base_identity = base.map(anchor_identity);
    let ours_identity = anchor_identity(ours);
    let theirs_identity = anchor_identity(theirs);
    let identities_identical = ours_identity == theirs_identity;
    let identity = match merge_field(base_identity.as_ref(), &ours_identity, &theirs_identity) {
        Ok(identity) => Some(identity),
        Err(()) => {
            conflicts.push(DiscussionConflict {
                discussion_id: id.to_string(),
                kind: DiscussionConflictKind::AnchorOccurrence {
                    base: base_identity,
                    ours: ours_identity,
                    theirs: theirs_identity,
                },
            });
            None
        }
    };

    let ours_events = events_by_id(&ours.events)?;
    let theirs_events = events_by_id(&theirs.events)?;
    let events_identical = ours_events == theirs_events;
    let (events, collisions) = union_events(&ours_events, &theirs_events);
    let has_collisions = !collisions.is_empty();
    for (event_id, ours_event, theirs_event) in collisions {
        conflicts.push(DiscussionConflict {
            discussion_id: id.to_string(),
            kind: DiscussionConflictKind::EventIdCollision {
                event_id,
                ours: ours_event,
                theirs: theirs_event,
            },
        });
    }

    let has_summary_conflict =
        identities_identical && events_identical && ours.summary != theirs.summary;
    if has_summary_conflict {
        conflicts.push(DiscussionConflict {
            discussion_id: id.to_string(),
            kind: DiscussionConflictKind::Summary {
                base: base.map(|discussion| discussion.summary.clone()),
                ours: ours.summary.clone(),
                theirs: theirs.summary.clone(),
            },
        });
    }

    if identity.is_none() || has_collisions || has_summary_conflict {
        return Ok(None);
    }
    let Some(identity) = identity else {
        return Ok(None);
    };
    let marker_endpoint = base
        .map(|discussion| discussion.anchor.marker_endpoint)
        .unwrap_or(ours.anchor.marker_endpoint);
    let anchor = Anchor::new(
        marker_endpoint,
        identity.byte_length,
        identity.expected_sha1,
    );
    let summary = summarize(id, &identity.occurrence, &anchor, &events)?;
    let merged = Discussion::new(id.to_string(), identity.occurrence, summary, anchor, events)?;
    Ok(Some(merged))
}

fn merge_definitions<F>(
    base: &BTreeMap<String, Discussion>,
    ours: &BTreeMap<String, Discussion>,
    theirs: &BTreeMap<String, Discussion>,
    summarize: &F,
) -> Result<(BTreeMap<String, Discussion>, Vec<DiscussionConflict>), MergeError>
where
    F: Fn(&str, &str, &Anchor, &[EventElement]) -> Result<String, MergeError>,
{
    let mut ids: BTreeSet<String> = BTreeSet::new();
    ids.extend(base.keys().cloned());
    ids.extend(ours.keys().cloned());
    ids.extend(theirs.keys().cloned());

    let mut merged = BTreeMap::new();
    let mut conflicts = Vec::new();
    for id in ids {
        let base_discussion = base.get(&id);
        let ours_discussion = ours.get(&id);
        let theirs_discussion = theirs.get(&id);

        if same_state(ours_discussion, theirs_discussion) {
            if let Some(discussion) = ours_discussion {
                merged.insert(id, discussion.clone());
            }
            continue;
        }
        if same_state(ours_discussion, base_discussion) {
            if let Some(discussion) = theirs_discussion {
                merged.insert(id, discussion.clone());
            }
            continue;
        }
        if same_state(theirs_discussion, base_discussion) {
            if let Some(discussion) = ours_discussion {
                merged.insert(id, discussion.clone());
            }
            continue;
        }

        match (ours_discussion, theirs_discussion) {
            (None, Some(modified)) | (Some(modified), None) => {
                if let Some(base_discussion) = base_discussion {
                    let kind = if is_pure_reply_extension(base_discussion, modified) {
                        DiscussionConflictKind::CleanupVsReply
                    } else {
                        DiscussionConflictKind::DeleteVsModify
                    };
                    conflicts.push(DiscussionConflict {
                        discussion_id: id,
                        kind,
                    });
                }
            }
            (Some(ours_discussion), Some(theirs_discussion)) => {
                if let Some(merged_discussion) = merge_both_present(
                    &id,
                    base_discussion,
                    ours_discussion,
                    theirs_discussion,
                    summarize,
                    &mut conflicts,
                )? {
                    merged.insert(id, merged_discussion);
                }
            }
            (None, None) => {}
        }
    }
    Ok((merged, conflicts))
}

fn check_cross_discussion_events(
    merged: &BTreeMap<String, Discussion>,
    conflicts: &mut Vec<DiscussionConflict>,
) -> Result<(), MergeError> {
    let mut owners: BTreeMap<String, String> = BTreeMap::new();
    for (discussion_id, discussion) in merged {
        for event in &discussion.events {
            let event_id = event.id()?.to_string();
            if let Some(first_discussion) = owners.insert(event_id.clone(), discussion_id.clone()) {
                conflicts.push(DiscussionConflict {
                    discussion_id: discussion_id.clone(),
                    kind: DiscussionConflictKind::EventIdAcrossDiscussions {
                        event_id,
                        first_discussion,
                        second_discussion: discussion_id.clone(),
                    },
                });
            }
        }
    }
    Ok(())
}

/// Merges documents and derives summaries for both-side compatible event unions
/// using `summarize(discussion_id, occurrence, anchor, merged_events)`.
pub fn merge_with<F>(
    base: &[u8],
    ours: &[u8],
    theirs: &[u8],
    summarize: F,
) -> Result<MergeOutcome, MergeError>
where
    F: Fn(&str, &str, &Anchor, &[EventElement]) -> Result<String, MergeError>,
{
    let base_document = parse_input(Side::Base, base)?;
    let ours_document = parse_input(Side::Ours, ours)?;
    let theirs_document = parse_input(Side::Theirs, theirs)?;

    let base_parts = split_document(&base_document);
    let ours_parts = split_document(&ours_document);
    let theirs_parts = split_document(&theirs_document);

    let (merged_body, body_conflicts) = match merge_bodies(
        &base_parts.body_with_markers,
        &ours_parts.body_with_markers,
        &theirs_parts.body_with_markers,
    )? {
        BodyMerge::Clean(merged) => (Some(merged), Vec::new()),
        BodyMerge::Conflicts { hunks, .. } => (None, hunks),
    };

    let (merged_definitions, mut definition_conflicts) = merge_definitions(
        &base_parts.definitions,
        &ours_parts.definitions,
        &theirs_parts.definitions,
        &summarize,
    )?;
    check_cross_discussion_events(&merged_definitions, &mut definition_conflicts)?;

    let mut report = ConflictReport {
        body: body_conflicts,
        definitions: definition_conflicts,
    };
    if !report.body.is_empty() || !report.definitions.is_empty() {
        return Ok(MergeOutcome::Conflicts(report));
    }
    let Some(body) = merged_body else {
        return Err(MergeError::DiffOutput(
            "body merge reported no bytes and no conflicts".into(),
        ));
    };
    let discussions: Vec<Discussion> = merged_definitions.into_values().collect();
    match encode(&body, &discussions) {
        Ok(bytes) => Ok(MergeOutcome::Clean(bytes)),
        Err(error) => {
            let marker_conflict = match &error {
                CodecError::MarkerWithoutDiscussion(id)
                | CodecError::DiscussionWithoutMarker(id)
                | CodecError::DuplicateMarker(id) => Some(DiscussionConflict {
                    discussion_id: id.clone(),
                    kind: DiscussionConflictKind::MarkerAssociation {
                        message: error.to_string(),
                    },
                }),
                _ => None,
            };
            if let Some(conflict) = marker_conflict {
                report.definitions.push(conflict);
                Ok(MergeOutcome::Conflicts(report))
            } else {
                Err(MergeError::Codec(error))
            }
        }
    }
}

struct MergeAnalysis {
    base: SideDocument,
    ours: SideDocument,
    theirs: SideDocument,
    body: BodyMerge,
    merged_definitions: BTreeMap<String, Discussion>,
    conflicts: Vec<DiscussionConflict>,
}

fn analyze_merge<F>(
    base: &[u8],
    ours: &[u8],
    theirs: &[u8],
    summarize: &F,
) -> Result<MergeAnalysis, MergeError>
where
    F: Fn(&str, &str, &Anchor, &[EventElement]) -> Result<String, MergeError>,
{
    let base_document = parse_input(Side::Base, base)?;
    let ours_document = parse_input(Side::Ours, ours)?;
    let theirs_document = parse_input(Side::Theirs, theirs)?;
    let base_parts = split_document(&base_document);
    let ours_parts = split_document(&ours_document);
    let theirs_parts = split_document(&theirs_document);
    let body = merge_bodies(
        &base_parts.body_with_markers,
        &ours_parts.body_with_markers,
        &theirs_parts.body_with_markers,
    )?;
    let (merged_definitions, mut conflicts) = merge_definitions(
        &base_parts.definitions,
        &ours_parts.definitions,
        &theirs_parts.definitions,
        summarize,
    )?;
    check_cross_discussion_events(&merged_definitions, &mut conflicts)?;
    if conflicts.is_empty()
        && let BodyMerge::Clean(body_bytes) = &body
    {
        let discussions: Vec<Discussion> = merged_definitions.values().cloned().collect();
        if let Err(error) = encode(body_bytes, &discussions) {
            match &error {
                CodecError::MarkerWithoutDiscussion(id)
                | CodecError::DiscussionWithoutMarker(id)
                | CodecError::DuplicateMarker(id) => {
                    conflicts.push(DiscussionConflict {
                        discussion_id: id.clone(),
                        kind: DiscussionConflictKind::MarkerAssociation {
                            message: error.to_string(),
                        },
                    });
                }
                _ => return Err(MergeError::Codec(error)),
            }
        }
    }
    Ok(MergeAnalysis {
        base: base_parts,
        ours: ours_parts,
        theirs: theirs_parts,
        body,
        merged_definitions,
        conflicts,
    })
}

fn build_resolved_body(
    body_merge: &BodyMerge,
    plan: &ConflictPlan,
) -> Result<Vec<u8>, ResolveError> {
    match body_merge {
        BodyMerge::Clean(bytes) => Ok(bytes.clone()),
        BodyMerge::Conflicts { parts, .. } => {
            let mut output = Vec::new();
            let mut hunk_index = 0usize;
            for part in parts {
                match part {
                    BodyPart::Context(bytes) => output.extend_from_slice(bytes),
                    BodyPart::Conflict(hunk) => {
                        let Some(choice) = plan.body.get(&hunk_index).copied() else {
                            return Err(ResolveError::MissingBodyChoice { index: hunk_index });
                        };
                        let chosen: &[u8] = match choice {
                            BodyChoice::Base => &hunk.base,
                            BodyChoice::Ours => &hunk.ours,
                            BodyChoice::Theirs => &hunk.theirs,
                            BodyChoice::Delete => &[],
                        };
                        output.extend_from_slice(chosen);
                        hunk_index += 1;
                    }
                }
            }
            Ok(output)
        }
    }
}

fn rebuild_discussion(discussion: &Discussion) -> Result<Discussion, ResolveError> {
    Discussion::new(
        discussion.id.clone(),
        discussion.occurrence.clone(),
        discussion.summary.clone(),
        discussion.anchor.clone(),
        discussion.events.clone(),
    )
    .map_err(ResolveError::from)
}

fn resolve_events(
    choice: DiscussionChoice,
    ours: &Discussion,
    theirs: &Discussion,
) -> Result<Vec<EventElement>, ResolveError> {
    let ours_events = events_by_id(&ours.events).map_err(ResolveError::Merge)?;
    let theirs_events = events_by_id(&theirs.events).map_err(ResolveError::Merge)?;
    let mut ids: BTreeSet<String> = BTreeSet::new();
    ids.extend(ours_events.keys().cloned());
    ids.extend(theirs_events.keys().cloned());
    let mut events = Vec::new();
    for id in ids {
        match (ours_events.get(&id), theirs_events.get(&id)) {
            (Some(ours_event), Some(theirs_event)) if ours_event == theirs_event => {
                events.push(ours_event.clone());
            }
            (Some(ours_event), Some(theirs_event)) => match choice {
                DiscussionChoice::Ours => events.push(ours_event.clone()),
                DiscussionChoice::Theirs => events.push(theirs_event.clone()),
                DiscussionChoice::Base | DiscussionChoice::Delete => {}
            },
            (Some(event), None) | (None, Some(event)) => events.push(event.clone()),
            (None, None) => {}
        }
    }
    Ok(events)
}

#[derive(Clone, Copy)]
struct DiscussionSides<'a> {
    base: Option<&'a Discussion>,
    ours: Option<&'a Discussion>,
    theirs: Option<&'a Discussion>,
    merged: Option<&'a Discussion>,
}

fn resolve_discussion<F>(
    id: &str,
    sides: DiscussionSides<'_>,
    kinds: &[&DiscussionConflictKind],
    choice: DiscussionChoice,
    summarize: &F,
) -> Result<(Option<Discussion>, Option<usize>), ResolveError>
where
    F: Fn(&str, &str, &Anchor, &[EventElement]) -> Result<String, MergeError>,
{
    let DiscussionSides {
        base,
        ours,
        theirs,
        merged,
    } = sides;
    if choice == DiscussionChoice::Base && base.is_none() {
        return Err(ResolveError::UnavailableChoice {
            discussion_id: id.to_string(),
            choice,
        });
    }
    let selected_side = match choice {
        DiscussionChoice::Base => base,
        DiscussionChoice::Ours => ours,
        DiscussionChoice::Theirs => theirs,
        DiscussionChoice::Delete => None,
    };
    let marker_preference = selected_side.map(|discussion| discussion.anchor.marker_endpoint);
    if choice == DiscussionChoice::Delete {
        return Ok((None, None));
    }
    let has_delete_conflict = kinds.iter().any(|kind| {
        matches!(
            kind,
            DiscussionConflictKind::DeleteVsModify | DiscussionConflictKind::CleanupVsReply
        )
    });
    if has_delete_conflict {
        let resolved = match selected_side {
            Some(discussion) => Some(rebuild_discussion(discussion)?),
            None => None,
        };
        return Ok((resolved, marker_preference));
    }
    if choice == DiscussionChoice::Base {
        let Some(base_discussion) = base else {
            return Err(ResolveError::UnavailableChoice {
                discussion_id: id.to_string(),
                choice,
            });
        };
        return Ok((
            Some(rebuild_discussion(base_discussion)?),
            marker_preference,
        ));
    }
    let has_summary_conflict = kinds
        .iter()
        .any(|kind| matches!(kind, DiscussionConflictKind::Summary { .. }));
    let has_anchor_conflict = kinds
        .iter()
        .any(|kind| matches!(kind, DiscussionConflictKind::AnchorOccurrence { .. }));
    let has_event_conflict = kinds
        .iter()
        .any(|kind| matches!(kind, DiscussionConflictKind::EventIdCollision { .. }));
    if !has_summary_conflict && !has_anchor_conflict && !has_event_conflict {
        let resolved = match merged {
            Some(discussion) => discussion.clone(),
            None => match selected_side {
                Some(discussion) => discussion.clone(),
                None => return Ok((None, marker_preference)),
            },
        };
        return Ok((Some(rebuild_discussion(&resolved)?), marker_preference));
    }
    let Some(ours_discussion) = ours else {
        let resolved = match selected_side {
            Some(discussion) => Some(rebuild_discussion(discussion)?),
            None => None,
        };
        return Ok((resolved, marker_preference));
    };
    let Some(theirs_discussion) = theirs else {
        let resolved = match selected_side {
            Some(discussion) => Some(rebuild_discussion(discussion)?),
            None => None,
        };
        return Ok((resolved, marker_preference));
    };
    let chosen_discussion = if choice == DiscussionChoice::Ours {
        ours_discussion
    } else {
        theirs_discussion
    };
    let base_identity = base.map(anchor_identity);
    let ours_identity = anchor_identity(ours_discussion);
    let theirs_identity = anchor_identity(theirs_discussion);
    let identity = if has_anchor_conflict {
        if choice == DiscussionChoice::Ours {
            ours_identity
        } else {
            theirs_identity
        }
    } else {
        match merge_field(base_identity.as_ref(), &ours_identity, &theirs_identity) {
            Ok(identity) => identity,
            Err(()) => {
                if choice == DiscussionChoice::Ours {
                    ours_identity
                } else {
                    theirs_identity
                }
            }
        }
    };
    let events = resolve_events(choice, ours_discussion, theirs_discussion)?;
    let marker_endpoint = marker_preference.unwrap_or(ours_discussion.anchor.marker_endpoint);
    let anchor = Anchor::new(
        marker_endpoint,
        identity.byte_length,
        identity.expected_sha1,
    );
    let summary = if has_summary_conflict {
        chosen_discussion.summary.clone()
    } else {
        summarize(id, &identity.occurrence, &anchor, &events).map_err(ResolveError::Merge)?
    };
    let discussion = Discussion::new(id.to_string(), identity.occurrence, summary, anchor, events)?;
    Ok((Some(discussion), Some(marker_endpoint)))
}

fn find_marker_occurrences(
    body: &[u8],
    target_token: &[u8],
    all_tokens: &[Vec<u8>],
) -> Vec<(Range<usize>, usize)> {
    let mut occurrences = Vec::new();
    let mut index = 0usize;
    let mut body_offset = 0usize;
    while index < body.len() {
        let matched = all_tokens
            .iter()
            .find(|token| body[index..].starts_with(token.as_slice()));
        if let Some(token) = matched {
            let end = index + token.len();
            if token.as_slice() == target_token {
                occurrences.push((index..end, body_offset));
            }
            index = end;
        } else {
            index += 1;
            body_offset += 1;
        }
    }
    occurrences
}

fn remove_ranges(body: &mut Vec<u8>, mut ranges: Vec<Range<usize>>) {
    ranges.sort_by_key(|range| range.start);
    for range in ranges.into_iter().rev() {
        body.drain(range);
    }
}

fn reconcile_marker(
    body: &mut Vec<u8>,
    discussion_id: &str,
    present: bool,
    preferred_endpoint: Option<usize>,
    all_tokens: &[Vec<u8>],
) -> Result<(), ResolveError> {
    let token = marker_token(discussion_id).into_bytes();
    let occurrences = find_marker_occurrences(body, &token, all_tokens);
    if !present {
        let ranges = occurrences.into_iter().map(|(range, _)| range).collect();
        remove_ranges(body, ranges);
        return Ok(());
    }
    match occurrences.len() {
        1 => Ok(()),
        0 => Err(ResolveError::MarkerAssociation {
            discussion_id: Some(discussion_id.to_string()),
            message: format!("discussion `{discussion_id}` requires a marker but none is present"),
        }),
        _ => {
            let Some(preferred) = preferred_endpoint else {
                return Err(ResolveError::MarkerAssociation {
                    discussion_id: Some(discussion_id.to_string()),
                    message: format!(
                        "discussion `{discussion_id}` has duplicate markers and no side preference"
                    ),
                });
            };
            let matching: Vec<Range<usize>> = occurrences
                .iter()
                .filter(|(_, offset)| *offset == preferred)
                .map(|(range, _)| range.clone())
                .collect();
            if matching.len() != 1 {
                return Err(ResolveError::MarkerAssociation {
                    discussion_id: Some(discussion_id.to_string()),
                    message: format!(
                        "cannot choose a single marker for discussion `{discussion_id}` at endpoint {preferred}"
                    ),
                });
            }
            let keep = matching[0].clone();
            let remove: Vec<Range<usize>> = occurrences
                .into_iter()
                .filter_map(|(range, _)| if range == keep { None } else { Some(range) })
                .collect();
            remove_ranges(body, remove);
            Ok(())
        }
    }
}

/// Applies an explicit conflict-resolution plan and rebuilds a canonical document.
/// Body hunks and discussion conflict IDs must match the merge conflicts exactly.
pub fn resolve_with<F>(
    base: &[u8],
    ours: &[u8],
    theirs: &[u8],
    plan: &ConflictPlan,
    summarize: F,
) -> Result<Vec<u8>, ResolveError>
where
    F: Fn(&str, &str, &Anchor, &[EventElement]) -> Result<String, MergeError>,
{
    let analysis = analyze_merge(base, ours, theirs, &summarize)?;
    let hunk_count = match &analysis.body {
        BodyMerge::Clean(_) => 0,
        BodyMerge::Conflicts { hunks, .. } => hunks.len(),
    };
    for index in 0..hunk_count {
        if !plan.body.contains_key(&index) {
            return Err(ResolveError::MissingBodyChoice { index });
        }
    }
    for &index in plan.body.keys() {
        if index >= hunk_count {
            return Err(ResolveError::ExtraBodyChoice { index });
        }
    }
    let mut conflicts_by_id: BTreeMap<String, Vec<&DiscussionConflictKind>> = BTreeMap::new();
    for conflict in &analysis.conflicts {
        conflicts_by_id
            .entry(conflict.discussion_id.clone())
            .or_default()
            .push(&conflict.kind);
    }
    for discussion_id in conflicts_by_id.keys() {
        if !plan.discussions.contains_key(discussion_id) {
            return Err(ResolveError::MissingDiscussionChoice {
                discussion_id: discussion_id.clone(),
            });
        }
    }
    for discussion_id in plan.discussions.keys() {
        if !conflicts_by_id.contains_key(discussion_id) {
            return Err(ResolveError::ExtraDiscussionChoice {
                discussion_id: discussion_id.clone(),
            });
        }
    }
    let mut body = build_resolved_body(&analysis.body, plan)?;
    let mut definitions = analysis.merged_definitions.clone();
    let mut marker_checks: Vec<(String, Option<usize>, bool)> = Vec::new();
    for (discussion_id, kinds) in &conflicts_by_id {
        let Some(choice) = plan.discussions.get(discussion_id).copied() else {
            return Err(ResolveError::MissingDiscussionChoice {
                discussion_id: discussion_id.clone(),
            });
        };
        let (resolved, marker_preference) = resolve_discussion(
            discussion_id,
            DiscussionSides {
                base: analysis.base.definitions.get(discussion_id),
                ours: analysis.ours.definitions.get(discussion_id),
                theirs: analysis.theirs.definitions.get(discussion_id),
                merged: analysis.merged_definitions.get(discussion_id),
            },
            kinds,
            choice,
            &summarize,
        )?;
        let present = if let Some(discussion) = resolved {
            definitions.insert(discussion_id.clone(), discussion);
            true
        } else {
            definitions.remove(discussion_id);
            false
        };
        marker_checks.push((discussion_id.clone(), marker_preference, present));
    }
    let mut finalized = BTreeMap::new();
    for (discussion_id, discussion) in definitions {
        finalized.insert(discussion_id, rebuild_discussion(&discussion)?);
    }
    let definitions = finalized;
    let mut all_ids: BTreeSet<String> = BTreeSet::new();
    all_ids.extend(analysis.base.definitions.keys().cloned());
    all_ids.extend(analysis.ours.definitions.keys().cloned());
    all_ids.extend(analysis.theirs.definitions.keys().cloned());
    all_ids.extend(definitions.keys().cloned());
    all_ids.extend(conflicts_by_id.keys().cloned());
    let all_tokens: Vec<Vec<u8>> = all_ids
        .iter()
        .map(|discussion_id| marker_token(discussion_id).into_bytes())
        .collect();
    for (discussion_id, preferred_endpoint, present) in &marker_checks {
        reconcile_marker(
            &mut body,
            discussion_id,
            *present,
            *preferred_endpoint,
            &all_tokens,
        )?;
    }
    let discussions: Vec<Discussion> = definitions.into_values().collect();
    match encode(&body, &discussions) {
        Ok(bytes) => Ok(bytes),
        Err(error) => match &error {
            CodecError::MarkerWithoutDiscussion(id)
            | CodecError::DiscussionWithoutMarker(id)
            | CodecError::DuplicateMarker(id) => Err(ResolveError::MarkerAssociation {
                discussion_id: Some(id.clone()),
                message: error.to_string(),
            }),
            _ => Err(ResolveError::Merge(MergeError::Codec(error))),
        },
    }
}
