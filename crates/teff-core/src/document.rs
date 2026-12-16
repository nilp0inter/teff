use crate::body::{Anchor, Body, SpliceError, guarded_splice};
use crate::digest::Sha1Digest;
use crate::ids::{DiscussionId, OccurrenceId, Revision};
use crate::policy::UnsettledPolicy;
use crate::review::History;
use std::fmt;
use teff_merkle::{merkle_root, verify_root};

pub const SCHEMA_LEAF_DOMAIN: &[u8] = b"teff/discussion/schema/v1\0";
pub const DISCUSSION_ID_LEAF_DOMAIN: &[u8] = b"teff/discussion/id/v1\0";
pub const SUMMARY_LEAF_DOMAIN: &[u8] = b"teff/discussion/summary/v1\0";
pub const ANCHOR_LEAF_DOMAIN: &[u8] = b"teff/discussion/anchor/v1\0";
pub const EVENT_LEAF_DOMAIN: &[u8] = b"teff/discussion/event/v1\0";
pub const TEFF_REVIEW_SCHEMA: &str = "teff-review";
pub const TEFF_REVIEW_SCHEMA_VERSION: u32 = 1;

fn tagged_leaf(domain: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut leaf = Vec::with_capacity(domain.len() + payload.len());
    leaf.extend_from_slice(domain);
    leaf.extend_from_slice(payload);
    leaf
}

pub fn schema_leaf(schema_version: u32) -> Vec<u8> {
    let mut leaf =
        Vec::with_capacity(SCHEMA_LEAF_DOMAIN.len() + TEFF_REVIEW_SCHEMA.len() + size_of::<u32>());
    leaf.extend_from_slice(SCHEMA_LEAF_DOMAIN);
    leaf.extend_from_slice(TEFF_REVIEW_SCHEMA.as_bytes());
    leaf.extend_from_slice(&schema_version.to_be_bytes());
    leaf
}

pub fn discussion_id_leaf(discussion_id: DiscussionId) -> Vec<u8> {
    tagged_leaf(DISCUSSION_ID_LEAF_DOMAIN, discussion_id.as_bytes())
}

pub fn summary_leaf(summary: &[u8]) -> Vec<u8> {
    tagged_leaf(SUMMARY_LEAF_DOMAIN, summary)
}

/// Anchor leaf binds occurrence, byte length, and expected fragment digest,
/// never absolute marker position.
pub fn anchor_leaf(occurrence: OccurrenceId, anchor: &Anchor) -> Vec<u8> {
    let mut leaf = Vec::with_capacity(ANCHOR_LEAF_DOMAIN.len() + 16 + 8 + 20);
    leaf.extend_from_slice(ANCHOR_LEAF_DOMAIN);
    leaf.extend_from_slice(occurrence.as_bytes());
    leaf.extend_from_slice(&(anchor.byte_length as u64).to_be_bytes());
    leaf.extend_from_slice(anchor.expected_sha1.as_bytes());
    leaf
}

pub fn event_leaf(event: &[u8]) -> Vec<u8> {
    tagged_leaf(EVENT_LEAF_DOMAIN, event)
}

/// Canonical order: schema, discussion ID, summary, anchor+occurrence, events.
pub fn canonical_discussion_leaves(
    discussion_id: DiscussionId,
    occurrence: OccurrenceId,
    summary: &[u8],
    anchor: &Anchor,
    events: &[Vec<u8>],
) -> Vec<Vec<u8>> {
    let mut leaves = Vec::with_capacity(events.len() + 4);
    leaves.push(schema_leaf(TEFF_REVIEW_SCHEMA_VERSION));
    leaves.push(discussion_id_leaf(discussion_id));
    leaves.push(summary_leaf(summary));
    leaves.push(anchor_leaf(occurrence, anchor));
    leaves.extend(events.iter().map(|event| event_leaf(event)));
    leaves
}

pub fn discussion_root(leaves: &[&[u8]]) -> Sha1Digest {
    merkle_root(leaves)
}

pub fn verify_discussion_root(leaves: &[&[u8]], expected: Sha1Digest) -> bool {
    verify_root(leaves, expected)
}

fn leaf_refs(leaves: &[Vec<u8>]) -> Vec<&[u8]> {
    leaves.iter().map(Vec::as_slice).collect()
}

fn root_of_leaves(leaves: &[Vec<u8>]) -> Sha1Digest {
    let refs = leaf_refs(leaves);
    discussion_root(&refs)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecordHealth {
    Corrupt,
    Clean,
    Desynchronized,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscussionRecord {
    pub id: DiscussionId,
    pub occurrence: OccurrenceId,
    pub anchor: Anchor,
    pub leaves: Vec<Vec<u8>>,
    pub root: Sha1Digest,
    pub well_formed: bool,
    pub marker_ok: bool,
    pub unresolved: bool,
}

impl DiscussionRecord {
    /// Canonical record with a summary leaf, anchor leaf and no event leaves.
    pub fn clean(
        id: DiscussionId,
        occurrence: OccurrenceId,
        anchor: Anchor,
        summary: impl Into<Vec<u8>>,
        unresolved: bool,
    ) -> Self {
        let summary = summary.into();
        Self::clean_with_events(id, occurrence, anchor, &summary, &[], unresolved)
    }

    /// Canonical record with caller-ordered event leaves after summary and anchor.
    pub fn clean_with_events(
        id: DiscussionId,
        occurrence: OccurrenceId,
        anchor: Anchor,
        summary: &[u8],
        events: &[Vec<u8>],
        unresolved: bool,
    ) -> Self {
        let leaves = canonical_discussion_leaves(id, occurrence, summary, &anchor, events);
        let root = root_of_leaves(&leaves);
        Self {
            id,
            occurrence,
            anchor,
            leaves,
            root,
            well_formed: true,
            marker_ok: true,
            unresolved,
        }
    }

    pub fn with_root(mut self, root: Sha1Digest) -> Self {
        self.root = root;
        self
    }

    pub fn is_intact(&self) -> bool {
        if !(self.well_formed && self.marker_ok) || self.leaves.len() < 4 {
            return false;
        }
        if self.leaves[0] != schema_leaf(TEFF_REVIEW_SCHEMA_VERSION)
            || self.leaves[1] != discussion_id_leaf(self.id)
            || !self.leaves[2].starts_with(SUMMARY_LEAF_DOMAIN)
            || self.leaves[3] != anchor_leaf(self.occurrence, &self.anchor)
            || !self.leaves[4..]
                .iter()
                .all(|leaf| leaf.starts_with(EVENT_LEAF_DOMAIN))
        {
            return false;
        }
        let refs = leaf_refs(&self.leaves);
        verify_discussion_root(&refs, self.root)
    }

    pub fn actual_sha1(&self, body: &Body) -> Option<Sha1Digest> {
        self.anchor.actual_sha1(body)
    }

    pub fn is_synced(&self, body: &Body) -> bool {
        self.anchor.is_synced(body)
    }

    pub fn health(&self, body: &Body) -> RecordHealth {
        if !self.is_intact() {
            RecordHealth::Corrupt
        } else if self.is_synced(body) {
            RecordHealth::Clean
        } else {
            RecordHealth::Desynchronized
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Document {
    Ambiguous {
        raw: Vec<u8>,
    },
    Parsed {
        body: Body,
        records: Vec<DiscussionRecord>,
        structure_ok: bool,
    },
}

impl Document {
    pub fn parsed(
        body: impl Into<Body>,
        records: Vec<DiscussionRecord>,
        structure_ok: bool,
    ) -> Self {
        Self::Parsed {
            body: body.into(),
            records,
            structure_ok,
        }
    }

    pub fn ambiguous(raw: impl Into<Vec<u8>>) -> Self {
        Self::Ambiguous { raw: raw.into() }
    }

    pub fn body(&self) -> Option<&Body> {
        match self {
            Self::Ambiguous { .. } => None,
            Self::Parsed { body, .. } => Some(body),
        }
    }

    pub fn records(&self) -> Option<&[DiscussionRecord]> {
        match self {
            Self::Ambiguous { .. } => None,
            Self::Parsed { records, .. } => Some(records),
        }
    }

    /// Validity ignores synchronization; corruption or ambiguity invalidates.
    pub fn valid(&self) -> bool {
        match self {
            Self::Ambiguous { .. } => false,
            Self::Parsed {
                records,
                structure_ok,
                ..
            } => *structure_ok && records.iter().all(DiscussionRecord::is_intact),
        }
    }

    pub fn has_stale(&self) -> bool {
        match self {
            Self::Ambiguous { .. } => false,
            Self::Parsed { body, records, .. } => records
                .iter()
                .any(|record| record.is_intact() && !record.is_synced(body)),
        }
    }

    pub fn validation_report(&self) -> ValidationReport {
        match self {
            Self::Ambiguous { .. } => ValidationReport {
                structure_ok: false,
                ambiguous: true,
                corrupt: Vec::new(),
                desynchronized: Vec::new(),
                clean: Vec::new(),
            },
            Self::Parsed {
                body,
                records,
                structure_ok,
            } => {
                let mut corrupt = Vec::new();
                let mut desynchronized = Vec::new();
                let mut clean = Vec::new();
                for record in records {
                    if !record.is_intact() {
                        corrupt.push(record.id);
                    } else if record.is_synced(body) {
                        clean.push(record.id);
                    } else {
                        desynchronized.push(record.id);
                    }
                }
                ValidationReport {
                    structure_ok: *structure_ok,
                    ambiguous: false,
                    corrupt,
                    desynchronized,
                    clean,
                }
            }
        }
    }

    pub fn quarantine(&self) -> Quarantine {
        match self {
            Self::Ambiguous { raw } => Quarantine {
                affected_discussions: Vec::new(),
                preserved_records: Vec::new(),
                preserved_raw_document: Some(raw.clone()),
                commit_blocked: true,
                ordinary_writes_disabled: true,
            },
            Self::Parsed {
                records,
                structure_ok,
                ..
            } => {
                if !*structure_ok {
                    return Quarantine {
                        affected_discussions: records.iter().map(|record| record.id).collect(),
                        preserved_records: records.clone(),
                        preserved_raw_document: None,
                        commit_blocked: true,
                        ordinary_writes_disabled: true,
                    };
                }
                let corrupt: Vec<DiscussionRecord> = records
                    .iter()
                    .filter(|record| !record.is_intact())
                    .cloned()
                    .collect();
                Quarantine {
                    affected_discussions: corrupt.iter().map(|record| record.id).collect(),
                    commit_blocked: !corrupt.is_empty(),
                    preserved_records: corrupt,
                    preserved_raw_document: None,
                    ordinary_writes_disabled: false,
                }
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Quarantine {
    pub affected_discussions: Vec<DiscussionId>,
    pub preserved_records: Vec<DiscussionRecord>,
    pub preserved_raw_document: Option<Vec<u8>>,
    pub commit_blocked: bool,
    pub ordinary_writes_disabled: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Default)]
pub struct ValidationReport {
    pub structure_ok: bool,
    pub ambiguous: bool,
    pub corrupt: Vec<DiscussionId>,
    pub desynchronized: Vec<DiscussionId>,
    pub clean: Vec<DiscussionId>,
}

impl ValidationReport {
    pub fn is_valid(&self) -> bool {
        !self.ambiguous && self.structure_ok && self.corrupt.is_empty()
    }

    pub fn has_desync(&self) -> bool {
        !self.desynchronized.is_empty()
    }

    pub fn outcome(&self) -> ValidationOutcome {
        if self.is_valid() {
            if self.desynchronized.is_empty() {
                ValidationOutcome::Clean
            } else {
                ValidationOutcome::Desynchronized {
                    discussions: self.desynchronized.clone(),
                }
            }
        } else {
            ValidationOutcome::Invalid {
                corrupt: self.corrupt.clone(),
                ambiguous: self.ambiguous,
                structure_ok: self.structure_ok,
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ValidationOutcome {
    Clean,
    Desynchronized {
        discussions: Vec<DiscussionId>,
    },
    Invalid {
        corrupt: Vec<DiscussionId>,
        ambiguous: bool,
        structure_ok: bool,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct State {
    pub revision: Revision,
    pub doc: Document,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RefusalReason {
    StaleRevision {
        expected: Revision,
        actual: Revision,
    },
    AmbiguousDocument,
    StructureInvalid,
    TargetNotFound {
        discussion: DiscussionId,
    },
    DuplicateDiscussion {
        discussion: DiscussionId,
    },
    CorruptTarget {
        discussion: DiscussionId,
    },
    InvalidNextRecord {
        discussion: DiscussionId,
    },
    CorruptDocument {
        discussions: Vec<DiscussionId>,
    },
    DesynchronizedTarget {
        discussion: DiscussionId,
    },
    Conflict {
        occurrence: OccurrenceId,
    },
    NoAcceptedEffect {
        occurrence: OccurrenceId,
    },
}

impl fmt::Display for RefusalReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "operation refused: {self:?}")
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DomainError {
    Refused(RefusalReason),
    Unsettled(UnsettledPolicy),
}

impl From<RefusalReason> for DomainError {
    fn from(reason: RefusalReason) -> Self {
        Self::Refused(reason)
    }
}

impl From<UnsettledPolicy> for DomainError {
    fn from(policy: UnsettledPolicy) -> Self {
        Self::Unsettled(policy)
    }
}

impl fmt::Display for DomainError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(reason) => reason.fmt(formatter),
            Self::Unsettled(policy) => policy.fmt(formatter),
        }
    }
}

impl std::error::Error for DomainError {}

impl State {
    pub fn new(revision: Revision, doc: Document) -> Self {
        Self { revision, doc }
    }

    pub fn validation_report(&self) -> ValidationReport {
        self.doc.validation_report()
    }

    pub fn quarantine(&self) -> Quarantine {
        self.doc.quarantine()
    }

    fn check_revision(&self, expected: Revision) -> Result<(), DomainError> {
        if expected == self.revision {
            Ok(())
        } else {
            Err(RefusalReason::StaleRevision {
                expected,
                actual: self.revision,
            }
            .into())
        }
    }

    fn parsed_parts(&self) -> Result<(&Body, &[DiscussionRecord], bool), DomainError> {
        match &self.doc {
            Document::Ambiguous { .. } => Err(RefusalReason::AmbiguousDocument.into()),
            Document::Parsed {
                body,
                records,
                structure_ok,
            } => Ok((body, records.as_slice(), *structure_ok)),
        }
    }

    /// Add a new discussion record at the current body revision.
    pub fn add_record(
        &self,
        expected_revision: Revision,
        next: DiscussionRecord,
    ) -> Result<State, DomainError> {
        self.check_revision(expected_revision)?;
        let (body, records, structure_ok) = self.parsed_parts()?;
        if !structure_ok {
            return Err(RefusalReason::StructureInvalid.into());
        }
        if records.iter().any(|record| record.id == next.id) {
            return Err(RefusalReason::DuplicateDiscussion {
                discussion: next.id,
            }
            .into());
        }
        if !next.is_intact() {
            return Err(RefusalReason::InvalidNextRecord {
                discussion: next.id,
            }
            .into());
        }
        if !next.is_synced(body) {
            return Err(RefusalReason::DesynchronizedTarget {
                discussion: next.id,
            }
            .into());
        }
        let mut next_records = records.to_vec();
        next_records.push(next);
        Ok(State {
            revision: self.revision.next(),
            doc: Document::Parsed {
                body: body.clone(),
                records: next_records,
                structure_ok: true,
            },
        })
    }

    /// Direct metadata/history edit; synchronization of the target body is not required.
    pub fn edit_record(
        &self,
        expected_revision: Revision,
        next: DiscussionRecord,
    ) -> Result<State, DomainError> {
        self.check_revision(expected_revision)?;
        let (body, records, structure_ok) = self.parsed_parts()?;
        if !structure_ok {
            return Err(RefusalReason::StructureInvalid.into());
        }
        if !next.is_intact() {
            return Err(RefusalReason::InvalidNextRecord {
                discussion: next.id,
            }
            .into());
        }
        let index = records
            .iter()
            .position(|record| record.id == next.id)
            .ok_or(RefusalReason::TargetNotFound {
                discussion: next.id,
            })?;
        if !records[index].is_intact() {
            return Err(RefusalReason::CorruptTarget {
                discussion: next.id,
            }
            .into());
        }
        let mut next_records = records.to_vec();
        next_records[index] = next;
        Ok(State {
            revision: self.revision.next(),
            doc: Document::Parsed {
                body: body.clone(),
                records: next_records,
                structure_ok: true,
            },
        })
    }

    /// Apply the unique accepted effect for a discussion occurrence with guarded splice.
    pub fn apply_accepted_effect(
        &self,
        expected_revision: Revision,
        history: &History,
        target: DiscussionId,
    ) -> Result<State, DomainError> {
        self.check_revision(expected_revision)?;
        let (body, records, structure_ok) = self.parsed_parts()?;
        if !structure_ok {
            return Err(RefusalReason::StructureInvalid.into());
        }
        let index = records
            .iter()
            .position(|record| record.id == target)
            .ok_or(RefusalReason::TargetNotFound { discussion: target })?;
        let current = records[index].clone();
        if !current.is_intact() {
            return Err(RefusalReason::CorruptTarget { discussion: target }.into());
        }
        if !current.is_synced(body) {
            return Err(RefusalReason::DesynchronizedTarget { discussion: target }.into());
        }
        if let Some(version) = history.find_opposed_verdict_in_occurrence(current.occurrence) {
            return Err(UnsettledPolicy::OpposedVerdicts {
                version: version.id,
            }
            .into());
        }
        let effect = match history.sole_applicable_effect(current.occurrence) {
            Some(effect) => effect,
            None => {
                if history.is_conflicted(current.occurrence) {
                    return Err(RefusalReason::Conflict {
                        occurrence: current.occurrence,
                    }
                    .into());
                }
                return Err(RefusalReason::NoAcceptedEffect {
                    occurrence: current.occurrence,
                }
                .into());
            }
        };

        let target_range = current
            .anchor
            .selected_range(body)
            .map_err(|_| RefusalReason::DesynchronizedTarget { discussion: target })?;
        if !target_range.is_empty() {
            for (other_index, other) in records.iter().enumerate() {
                if other_index == index {
                    continue;
                }
                if let Ok(other_range) = other.anchor.selected_range(body)
                    && target_range.start < other_range.end
                    && other_range.start < target_range.end
                {
                    return Err(UnsettledPolicy::PartialOverlapApplication.into());
                }
            }
        }

        let current_fragment = current
            .anchor
            .selected(body)
            .map_err(|_| RefusalReason::DesynchronizedTarget { discussion: target })?;
        if current_fragment == effect.as_bytes()
            && current.anchor.byte_length == effect.as_bytes().len()
        {
            return Ok(self.clone());
        }

        let spliced = guarded_splice(body, &current.anchor, effect.as_bytes()).map_err(
            |error| match error {
                SpliceError::Selection(_) | SpliceError::DigestMismatch { .. } => {
                    DomainError::from(RefusalReason::DesynchronizedTarget { discussion: target })
                }
            },
        )?;
        let mut updated = current;
        updated.anchor = spliced.anchor;
        if updated.leaves.len() < 4 {
            return Err(RefusalReason::InvalidNextRecord { discussion: target }.into());
        }
        updated.leaves[3] = anchor_leaf(updated.occurrence, &updated.anchor);
        updated.root = root_of_leaves(&updated.leaves);
        let mut next_records = records.to_vec();
        next_records[index] = updated;

        // Shift every later physical marker endpoint, including corrupt and
        // desynchronized records. Leaves and roots exclude the endpoint.
        let delta =
            effect.as_bytes().len() as isize - (target_range.end - target_range.start) as isize;
        if delta != 0 {
            for (other_index, other) in next_records.iter_mut().enumerate() {
                if other_index == index {
                    continue;
                }
                if other.anchor.marker_endpoint >= target_range.end {
                    if delta >= 0 {
                        other.anchor.marker_endpoint += delta as usize;
                    } else {
                        other.anchor.marker_endpoint -= (-delta) as usize;
                    }
                }
            }
        }

        Ok(State {
            revision: self.revision.next(),
            doc: Document::Parsed {
                body: spliced.body,
                records: next_records,
                structure_ok: true,
            },
        })
    }

    /// Commit checks revision and validity; desynchronization alone does not block it.
    pub fn commit(&self, expected_revision: Revision) -> Result<State, DomainError> {
        self.check_revision(expected_revision)?;
        match &self.doc {
            Document::Ambiguous { .. } => Err(RefusalReason::AmbiguousDocument.into()),
            Document::Parsed {
                records,
                structure_ok,
                ..
            } => {
                if !structure_ok {
                    return Err(RefusalReason::StructureInvalid.into());
                }
                let corrupt: Vec<DiscussionId> = records
                    .iter()
                    .filter(|record| !record.is_intact())
                    .map(|record| record.id)
                    .collect();
                if !corrupt.is_empty() {
                    return Err(RefusalReason::CorruptDocument {
                        discussions: corrupt,
                    }
                    .into());
                }
                Ok(State {
                    revision: self.revision.next(),
                    doc: self.doc.clone(),
                })
            }
        }
    }

    /// Cleanup outcome is not fixed while a concurrent reply may exist.
    pub fn publication_cleanup(&self) -> Result<State, DomainError> {
        Err(UnsettledPolicy::CleanupVersusReply.into())
    }

    /// Explicit recovery authorization and rewrite mechanics are unsettled.
    pub fn explicit_recovery(&self) -> Result<State, DomainError> {
        Err(UnsettledPolicy::RecoveryPolicy.into())
    }
}
