use crate::body::Anchor;
use crate::ids::{ActorId, DiscussionId, EventId, OccurrenceId, Revision, VersionId};
use crate::policy::UnsettledPolicy;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Replacement effect for one proposal target.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct Effect(Vec<u8>);

impl Effect {
    pub fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self(bytes.into())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

impl From<Vec<u8>> for Effect {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl From<&[u8]> for Effect {
    fn from(bytes: &[u8]) -> Self {
        Self(bytes.to_vec())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum DecisionKind {
    Accept,
    Reject,
    Withdraw,
}

/// An exact proposal version; decisions never transfer between versions.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ProposalVersion {
    pub id: VersionId,
    pub thread: DiscussionId,
    pub revision: Revision,
    pub occurrence: OccurrenceId,
    pub anchor: Anchor,
    pub effect: Effect,
}

/// Mutable draft prepared before it is submitted as an immutable event.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProposalDraft {
    pub author: ActorId,
    pub thread: DiscussionId,
    pub revision: Revision,
    pub occurrence: OccurrenceId,
    pub anchor: Anchor,
    pub effect: Effect,
    pub reason: String,
}

impl ProposalDraft {
    pub fn new(
        author: ActorId,
        thread: DiscussionId,
        revision: Revision,
        occurrence: OccurrenceId,
        anchor: Anchor,
        effect: Effect,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            author,
            thread,
            revision,
            occurrence,
            anchor,
            effect,
            reason: reason.into(),
        }
    }

    pub fn edit_effect(&mut self, effect: Effect) {
        self.effect = effect;
    }

    pub fn edit_anchor(&mut self, anchor: Anchor) {
        self.anchor = anchor;
    }

    pub fn edit_reason(&mut self, reason: impl Into<String>) {
        self.reason = reason.into();
    }

    /// Consume the draft and create an immutable submitted proposal event.
    pub fn submit(self, event_id: EventId, version_id: VersionId) -> SubmittedEvent {
        let version = ProposalVersion {
            id: version_id,
            thread: self.thread,
            revision: self.revision,
            occurrence: self.occurrence,
            anchor: self.anchor,
            effect: self.effect,
        };
        SubmittedEvent::propose(event_id, self.author, version, self.reason)
    }
}

/// Resolution records the reply ids seen when the thread was resolved.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Resolution {
    pub thread: DiscussionId,
    pub seen_replies: BTreeSet<EventId>,
}

impl Resolution {
    pub fn new(thread: DiscussionId, seen_replies: BTreeSet<EventId>) -> Self {
        Self {
            thread,
            seen_replies,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReviewAction {
    Propose {
        version: ProposalVersion,
        reason: String,
    },
    Reply {
        thread: DiscussionId,
        body: String,
    },
    Resolve {
        resolution: Resolution,
    },
    Decide {
        version: ProposalVersion,
        decision: DecisionKind,
        seen_versions: BTreeSet<ProposalVersion>,
    },
}

/// Immutable submitted event. Fields are private and there are no mutators.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubmittedEvent {
    id: EventId,
    actor: ActorId,
    action: ReviewAction,
}

impl SubmittedEvent {
    pub fn new(id: EventId, actor: ActorId, action: ReviewAction) -> Self {
        Self { id, actor, action }
    }

    pub fn propose(
        event_id: EventId,
        actor: ActorId,
        version: ProposalVersion,
        reason: impl Into<String>,
    ) -> Self {
        Self::new(
            event_id,
            actor,
            ReviewAction::Propose {
                version,
                reason: reason.into(),
            },
        )
    }

    pub fn reply(
        event_id: EventId,
        actor: ActorId,
        thread: DiscussionId,
        body: impl Into<String>,
    ) -> Self {
        Self::new(
            event_id,
            actor,
            ReviewAction::Reply {
                thread,
                body: body.into(),
            },
        )
    }

    pub fn resolve(event_id: EventId, actor: ActorId, resolution: Resolution) -> Self {
        Self::new(event_id, actor, ReviewAction::Resolve { resolution })
    }

    pub fn decide(
        event_id: EventId,
        actor: ActorId,
        version: ProposalVersion,
        decision: DecisionKind,
        seen_versions: BTreeSet<ProposalVersion>,
    ) -> Self {
        Self::new(
            event_id,
            actor,
            ReviewAction::Decide {
                version,
                decision,
                seen_versions,
            },
        )
    }

    pub fn id(&self) -> EventId {
        self.id
    }

    pub fn actor(&self) -> &ActorId {
        &self.actor
    }

    pub fn action(&self) -> &ReviewAction {
        &self.action
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HistoryError {
    EventIdCollision { event_id: EventId },
}

impl fmt::Display for HistoryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EventIdCollision { event_id } => {
                write!(formatter, "event id {event_id} has conflicting content")
            }
        }
    }
}

impl std::error::Error for HistoryError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MergeError {
    EventIdCollision { event_id: EventId },
    CommonBaseMissing { event_id: EventId },
    CommonBaseMismatch { event_id: EventId },
}

impl fmt::Display for MergeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EventIdCollision { event_id } => {
                write!(formatter, "event id {event_id} collides during merge")
            }
            Self::CommonBaseMissing { event_id } => {
                write!(
                    formatter,
                    "common-base event {event_id} is missing from a branch"
                )
            }
            Self::CommonBaseMismatch { event_id } => {
                write!(
                    formatter,
                    "common-base event {event_id} differs in a branch"
                )
            }
        }
    }
}

impl std::error::Error for MergeError {}

/// Causal history is a set of immutable submitted events keyed by event id.
#[derive(Clone, Debug, Eq, PartialEq, Default)]
pub struct History {
    events: BTreeMap<EventId, SubmittedEvent>,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_events<I>(events: I) -> Result<Self, HistoryError>
    where
        I: IntoIterator<Item = SubmittedEvent>,
    {
        let mut history = Self::new();
        for event in events {
            history.insert(event)?;
        }
        Ok(history)
    }

    pub fn insert(&mut self, event: SubmittedEvent) -> Result<(), HistoryError> {
        match self.events.get(&event.id) {
            Some(existing) if existing == &event => Ok(()),
            Some(_) => Err(HistoryError::EventIdCollision { event_id: event.id }),
            None => {
                self.events.insert(event.id, event);
                Ok(())
            }
        }
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn get(&self, event_id: EventId) -> Option<&SubmittedEvent> {
        self.events.get(&event_id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &SubmittedEvent> {
        self.events.values()
    }

    /// Event-union semilattice operation. Conflicting ids are rejected.
    pub fn union(&self, other: &History) -> Result<History, HistoryError> {
        let mut merged = self.clone();
        for event in other.events.values() {
            merged.insert(event.clone())?;
        }
        Ok(merged)
    }

    pub fn contains_history(&self, base: &History) -> bool {
        base.events
            .iter()
            .all(|(id, event)| self.events.get(id) == Some(event))
    }

    pub fn proposed_versions(&self) -> BTreeSet<ProposalVersion> {
        self.events
            .values()
            .filter_map(|event| match &event.action {
                ReviewAction::Propose { version, .. } => Some(version.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn proposal_verdict(&self, version: &ProposalVersion) -> ProposalVerdict {
        let mut kinds = BTreeSet::new();
        for event in self.events.values() {
            if let ReviewAction::Decide {
                version: decided_version,
                decision,
                ..
            } = &event.action
                && decided_version == version
            {
                kinds.insert(*decision);
            }
        }
        match kinds.len() {
            0 => ProposalVerdict::Pending,
            1 => kinds
                .iter()
                .next()
                .copied()
                .map(ProposalVerdict::Decided)
                .unwrap_or(ProposalVerdict::Pending),
            _ => ProposalVerdict::Opposed(kinds),
        }
    }

    pub fn is_decided(&self, version: &ProposalVersion) -> bool {
        self.events.values().any(|event| {
            matches!(
                &event.action,
                ReviewAction::Decide {
                    version: decided_version,
                    ..
                } if decided_version == version
            )
        })
    }

    pub fn is_rejected(&self, version: &ProposalVersion) -> bool {
        self.events.values().any(|event| {
            matches!(
                &event.action,
                ReviewAction::Decide {
                    version: decided_version,
                    decision: DecisionKind::Reject,
                    ..
                } if decided_version == version
            )
        })
    }

    pub fn accepts_after(&self, accepted: &ProposalVersion, seen_target: &ProposalVersion) -> bool {
        self.events.values().any(|event| {
            matches!(
                &event.action,
                ReviewAction::Decide {
                    version,
                    decision: DecisionKind::Accept,
                    seen_versions,
                } if version == accepted && seen_versions.contains(seen_target)
            )
        })
    }

    pub fn is_superseded(&self, version: &ProposalVersion) -> bool {
        if !self.proposed_versions().contains(version) || self.is_decided(version) {
            return false;
        }
        let accepted_versions: BTreeSet<ProposalVersion> = self
            .events
            .values()
            .filter_map(|event| match &event.action {
                ReviewAction::Decide {
                    version,
                    decision: DecisionKind::Accept,
                    ..
                } => Some(version.clone()),
                _ => None,
            })
            .collect();
        accepted_versions.into_iter().any(|accepted| {
            self.accepts_after(&accepted, version)
                && accepted.occurrence == version.occurrence
                && accepted.effect != version.effect
        })
    }

    pub fn accepted_effects(&self, occurrence: OccurrenceId) -> BTreeSet<Effect> {
        self.events
            .values()
            .filter_map(|event| match &event.action {
                ReviewAction::Decide {
                    version,
                    decision: DecisionKind::Accept,
                    ..
                } if version.occurrence == occurrence => Some(version.effect.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn accepted_contributors(
        &self,
        occurrence: OccurrenceId,
        effect: &Effect,
    ) -> BTreeSet<ActorId> {
        self.events
            .values()
            .filter_map(|event| match &event.action {
                ReviewAction::Decide {
                    version,
                    decision: DecisionKind::Accept,
                    ..
                } if version.occurrence == occurrence && &version.effect == effect => {
                    Some(event.actor.clone())
                }
                _ => None,
            })
            .collect()
    }

    pub fn has_accepted(&self, occurrence: OccurrenceId, effect: &Effect) -> bool {
        !self.accepted_contributors(occurrence, effect).is_empty()
    }

    pub fn conflict(&self, occurrence: OccurrenceId) -> Option<Conflict> {
        let effects = self.accepted_effects(occurrence);
        if effects.len() < 2 {
            return None;
        }
        let contributors = effects
            .iter()
            .map(|effect| {
                (
                    effect.clone(),
                    self.accepted_contributors(occurrence, effect),
                )
            })
            .collect();
        Some(Conflict {
            occurrence,
            effects,
            contributors,
        })
    }

    pub fn is_conflicted(&self, occurrence: OccurrenceId) -> bool {
        self.conflict(occurrence).is_some()
    }

    pub fn sole_applicable_effect(&self, occurrence: OccurrenceId) -> Option<Effect> {
        let effects = self.accepted_effects(occurrence);
        if effects.len() == 1 {
            effects.into_iter().next()
        } else {
            None
        }
    }

    pub fn is_sole_applicable(&self, occurrence: OccurrenceId, effect: &Effect) -> bool {
        self.sole_applicable_effect(occurrence).as_ref() == Some(effect)
    }

    pub fn find_opposed_verdict_in_occurrence(
        &self,
        occurrence: OccurrenceId,
    ) -> Option<ProposalVersion> {
        let mut versions = BTreeSet::new();
        for event in self.events.values() {
            match &event.action {
                ReviewAction::Propose { version, .. } | ReviewAction::Decide { version, .. }
                    if version.occurrence == occurrence =>
                {
                    versions.insert(version.clone());
                }
                _ => {}
            }
        }
        versions
            .into_iter()
            .find(|version| matches!(self.proposal_verdict(version), ProposalVerdict::Opposed(_)))
    }

    pub fn replies_for(&self, thread: DiscussionId) -> BTreeSet<EventId> {
        self.events
            .values()
            .filter_map(|event| match &event.action {
                ReviewAction::Reply {
                    thread: reply_thread,
                    ..
                } if *reply_thread == thread => Some(event.id),
                _ => None,
            })
            .collect()
    }

    pub fn thread_status(&self, thread: DiscussionId) -> ThreadStatus {
        let replies = self.replies_for(thread);
        let mut any_resolution = false;
        let mut covered = false;
        for event in self.events.values() {
            if let ReviewAction::Resolve { resolution } = &event.action
                && resolution.thread == thread
            {
                any_resolution = true;
                if replies
                    .iter()
                    .all(|reply_id| resolution.seen_replies.contains(reply_id))
                {
                    covered = true;
                }
            }
        }
        if covered {
            ThreadStatus::Resolved
        } else if any_resolution {
            ThreadStatus::Reopened
        } else {
            ThreadStatus::Open
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProposalVerdict {
    Pending,
    Decided(DecisionKind),
    Opposed(BTreeSet<DecisionKind>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThreadStatus {
    Open,
    Resolved,
    Reopened,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Conflict {
    pub occurrence: OccurrenceId,
    pub effects: BTreeSet<Effect>,
    pub contributors: BTreeMap<Effect, BTreeSet<ActorId>>,
}

/// Caller-supplied common base. Inclusion is checked; independence is not modeled.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommonBase {
    pub revision: Revision,
    pub history: History,
}

impl CommonBase {
    pub fn new(revision: Revision, history: History) -> Self {
        Self { revision, history }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MergeResult {
    pub base_revision: Revision,
    pub history: History,
}

/// Merge two branches only with an explicit common base present in both.
pub fn merge_from_common_base(
    base: &CommonBase,
    left: &History,
    right: &History,
) -> Result<MergeResult, MergeError> {
    for (event_id, base_event) in &base.history.events {
        match left.get(*event_id) {
            None => {
                return Err(MergeError::CommonBaseMissing {
                    event_id: *event_id,
                });
            }
            Some(event) if event != base_event => {
                return Err(MergeError::CommonBaseMismatch {
                    event_id: *event_id,
                });
            }
            Some(_) => {}
        }
        match right.get(*event_id) {
            None => {
                return Err(MergeError::CommonBaseMissing {
                    event_id: *event_id,
                });
            }
            Some(event) if event != base_event => {
                return Err(MergeError::CommonBaseMismatch {
                    event_id: *event_id,
                });
            }
            Some(_) => {}
        }
    }
    let history = left.union(right).map_err(|error| match error {
        HistoryError::EventIdCollision { event_id } => MergeError::EventIdCollision { event_id },
    })?;
    Ok(MergeResult {
        base_revision: base.revision,
        history,
    })
}

/// Merging without a common base withholds conflict and supersession claims.
pub fn merge_without_common_base(
    _left: &History,
    _right: &History,
) -> Result<MergeResult, UnsettledPolicy> {
    Err(UnsettledPolicy::MissingCommonBaseProvenance)
}
