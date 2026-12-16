//! Random core event histories: exact-version decisions, event immutability,
//! and union semilattice laws.

use std::collections::{BTreeMap, BTreeSet};

use teff_core::{
    ActorId, Anchor, CommonBase, DecisionKind, DiscussionId, Effect, EventId, History, HistoryError,
    OccurrenceId, ProposalVerdict, ProposalVersion, Resolution, ReviewAction, Revision,
    SubmittedEvent, VersionId, fragment_sha1, merge_from_common_base,
};

const VERSION_COUNT: usize = 3;
const EVENT_COUNT: usize = 8;

struct ByteReader<'a> {
    bytes: &'a [u8],
    cursor: usize,
}

impl<'a> ByteReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, cursor: 0 }
    }

    fn byte(&mut self) -> u8 {
        let byte = self.bytes.get(self.cursor).copied().unwrap_or(0);
        self.cursor = self.cursor.saturating_add(1);
        byte
    }

    fn u64(&mut self) -> u64 {
        let mut bytes = [0u8; 8];
        for slot in &mut bytes {
            *slot = self.byte();
        }
        u64::from_le_bytes(bytes)
    }
}

fn uuid_v7(namespace: u16, low: u64) -> String {
    format!(
        "0190a5e0-{namespace:04x}-7000-8000-{:012x}",
        low & 0x0000_ffff_ffff_ffff
    )
}

fn discussion_id(namespace: u16, low: u64) -> DiscussionId {
    DiscussionId::parse(&uuid_v7(namespace, low)).expect("harness UUIDv7 is canonical")
}

fn occurrence_id(namespace: u16, low: u64) -> OccurrenceId {
    OccurrenceId::parse(&uuid_v7(namespace, low)).expect("harness UUIDv7 is canonical")
}

fn version_id(namespace: u16, low: u64) -> VersionId {
    VersionId::parse(&uuid_v7(namespace, low)).expect("harness UUIDv7 is canonical")
}

fn event_id(namespace: u16, low: u64) -> EventId {
    EventId::parse(&uuid_v7(namespace, low)).expect("harness UUIDv7 is canonical")
}

fn pool_event_id(index: usize) -> EventId {
    event_id(0x5000 + index as u16, index as u64)
}

fn decision_from(byte: u8) -> DecisionKind {
    match byte % 3 {
        0 => DecisionKind::Accept,
        1 => DecisionKind::Reject,
        _ => DecisionKind::Withdraw,
    }
}

fn read_version(reader: &mut ByteReader<'_>, index: usize) -> ProposalVersion {
    let id_low = reader.u64();
    let thread_choice = (reader.byte() % 3) as u16;
    let thread_low = reader.u64();
    let revision = Revision::new(reader.u64());
    let occurrence_choice = (reader.byte() % 2) as u16;
    let occurrence_low = reader.u64();
    let marker_endpoint = (reader.u64() % 1024) as usize;
    let byte_length = (reader.u64() % 1024) as usize;
    let digest_input = reader.u64().to_le_bytes();
    let effect = [reader.byte(), reader.byte()];
    ProposalVersion {
        id: version_id(0x4000 + index as u16, id_low),
        thread: discussion_id(0x2000 + thread_choice, thread_low),
        revision,
        occurrence: occurrence_id(0x3000 + occurrence_choice, occurrence_low),
        anchor: Anchor::new(marker_endpoint, byte_length, fragment_sha1(&digest_input)),
        effect: Effect::new(effect.to_vec()),
    }
}

struct PoolEvent {
    event: SubmittedEvent,
    flags: u8,
}

fn read_pool_event(
    reader: &mut ByteReader<'_>,
    index: usize,
    versions: &[ProposalVersion],
) -> PoolEvent {
    let flags = reader.byte();
    let actor = ActorId::new(format!("actor-{}", reader.byte() % 5));
    let action_kind = reader.byte() % 4;
    let version = versions[(reader.byte() as usize) % versions.len()].clone();
    let id = pool_event_id(index);
    let action = match action_kind {
        0 => ReviewAction::Propose {
            version,
            reason: format!("reason-{}", reader.byte()),
        },
        1 => {
            let mask = reader.byte();
            let mut seen_versions = BTreeSet::new();
            for (slot, candidate) in versions.iter().enumerate() {
                if mask & (1u8 << slot) != 0 {
                    seen_versions.insert(candidate.clone());
                }
            }
            ReviewAction::Decide {
                version,
                decision: decision_from(reader.byte()),
                seen_versions,
            }
        }
        2 => {
            let thread = versions[(reader.byte() as usize) % versions.len()].thread;
            ReviewAction::Reply {
                thread,
                body: format!("reply-{}", reader.byte()),
            }
        }
        _ => {
            let thread = versions[(reader.byte() as usize) % versions.len()].thread;
            let mask = reader.byte();
            let mut seen_replies = BTreeSet::new();
            for previous in 0..index {
                if mask & (1u8 << (previous % 8)) != 0 {
                    seen_replies.insert(pool_event_id(previous));
                }
            }
            ReviewAction::Resolve {
                resolution: Resolution::new(thread, seen_replies),
            }
        }
    };
    PoolEvent {
        event: SubmittedEvent::new(id, actor, action),
        flags,
    }
}

fn history_from_pool(pool: &[PoolEvent], bit: u8) -> History {
    let events = pool
        .iter()
        .filter(|event| event.flags & (1 << bit) != 0)
        .map(|event| event.event.clone());
    History::from_events(events).expect("harness pool event ids are unique")
}

fn all_pool_history(pool: &[PoolEvent]) -> History {
    History::from_events(pool.iter().map(|entry| entry.event.clone()))
        .expect("harness pool event ids are unique")
}

fn exact_version_variants(base: &ProposalVersion) -> Vec<ProposalVersion> {
    let mut variants = Vec::new();
    let mut changed = base.clone();
    changed.id = version_id(0x4fee, 0x1111);
    variants.push(changed);

    let mut changed = base.clone();
    changed.thread = discussion_id(0x2fff, 0x2222);
    variants.push(changed);

    let mut changed = base.clone();
    changed.revision = Revision::new(base.revision.value().wrapping_add(1));
    variants.push(changed);

    let mut changed = base.clone();
    changed.occurrence = occurrence_id(0x3fff, 0x3333);
    variants.push(changed);

    let mut changed = base.clone();
    changed.anchor = Anchor::new(
        base.anchor.marker_endpoint.wrapping_add(1),
        base.anchor.byte_length,
        base.anchor.expected_sha1,
    );
    variants.push(changed);

    let mut changed = base.clone();
    changed.anchor = Anchor::new(
        base.anchor.marker_endpoint,
        base.anchor.byte_length.wrapping_add(1),
        base.anchor.expected_sha1,
    );
    variants.push(changed);

    let mut changed = base.clone();
    let mut digest_material = b"exact-version-variant".to_vec();
    let mut variant_sha1 = fragment_sha1(&digest_material);
    while variant_sha1 == base.anchor.expected_sha1 {
        digest_material.push(b'x');
        variant_sha1 = fragment_sha1(&digest_material);
    }
    changed.anchor = Anchor::new(
        base.anchor.marker_endpoint,
        base.anchor.byte_length,
        variant_sha1,
    );
    variants.push(changed);

    let mut changed = base.clone();
    let mut effect = base.effect.as_bytes().to_vec();
    effect.push(0xab);
    changed.effect = Effect::new(effect);
    variants.push(changed);

    for variant in &variants {
        assert_ne!(variant, base, "exact-version variant matched its base");
    }
    variants
}

fn expected_verdict(history: &History, version: &ProposalVersion) -> ProposalVerdict {
    let mut kinds = BTreeSet::new();
    for event in history.iter() {
        if let ReviewAction::Decide {
            version: decided_version,
            decision,
            ..
        } = event.action()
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
            .expect("one decision kind"),
        _ => ProposalVerdict::Opposed(kinds),
    }
}

fn validate_exact_versions(history: &History, candidates: &BTreeSet<ProposalVersion>) {
    for version in candidates {
        let verdict = expected_verdict(history, version);
        assert_eq!(
            history.proposal_verdict(version),
            verdict,
            "proposal verdict used non-exact version for {}",
            version.id
        );
        let decided = !matches!(verdict, ProposalVerdict::Pending);
        let rejected = match &verdict {
            ProposalVerdict::Pending
            | ProposalVerdict::Decided(DecisionKind::Accept)
            | ProposalVerdict::Decided(DecisionKind::Withdraw) => false,
            ProposalVerdict::Decided(DecisionKind::Reject) => true,
            ProposalVerdict::Opposed(kinds) => kinds.contains(&DecisionKind::Reject),
        };
        assert_eq!(
            history.is_decided(version),
            decided,
            "is_decided disagreed with exact verdict for {}",
            version.id
        );
        assert_eq!(
            history.is_rejected(version),
            rejected,
            "is_rejected disagreed with exact verdict for {}",
            version.id
        );

        let proposed = history.proposed_versions().contains(version);
        let expected_superseded = if proposed && !decided {
            history.iter().any(|event| match event.action() {
                ReviewAction::Decide {
                    version: accepted,
                    decision: DecisionKind::Accept,
                    seen_versions,
                } => {
                    accepted.occurrence == version.occurrence
                        && accepted.effect != version.effect
                        && seen_versions.contains(version)
                }
                _ => false,
            })
        } else {
            false
        };
        assert_eq!(
            history.is_superseded(version),
            expected_superseded,
            "supersession disagreed for {}",
            version.id
        );
    }
}

fn validate_effect_laws(history: &History, occurrences: &BTreeSet<OccurrenceId>) {
    for occurrence in occurrences {
        let mut expected_effects = BTreeSet::new();
        let mut expected_contributors: BTreeMap<Effect, BTreeSet<ActorId>> = BTreeMap::new();
        for event in history.iter() {
            if let ReviewAction::Decide {
                version,
                decision: DecisionKind::Accept,
                ..
            } = event.action()
                && version.occurrence == *occurrence
            {
                expected_effects.insert(version.effect.clone());
                expected_contributors
                    .entry(version.effect.clone())
                    .or_default()
                    .insert(event.actor().clone());
            }
        }

        assert_eq!(
            history.accepted_effects(*occurrence),
            expected_effects,
            "accepted effects disagreed"
        );
        for effect in &expected_effects {
            assert_eq!(
                history.accepted_contributors(*occurrence, effect),
                expected_contributors[effect],
                "accepted contributors disagreed"
            );
            assert!(history.has_accepted(*occurrence, effect));
        }
        let absent = Effect::new(b"absent-fuzz-effect".to_vec());
        if !expected_effects.contains(&absent) {
            assert!(!history.has_accepted(*occurrence, &absent));
            assert!(
                history
                    .accepted_contributors(*occurrence, &absent)
                    .is_empty()
            );
        }

        if expected_effects.len() >= 2 {
            assert!(history.is_conflicted(*occurrence));
            let conflict = history
                .conflict(*occurrence)
                .expect("two accepted effects form a conflict");
            assert_eq!(conflict.occurrence, *occurrence);
            assert_eq!(conflict.effects, expected_effects);
            assert_eq!(conflict.contributors, expected_contributors);
            assert_eq!(history.sole_applicable_effect(*occurrence), None);
            assert!(
                !history.is_sole_applicable(*occurrence, &absent)
                    || expected_effects.contains(&absent)
            );
        } else {
            assert!(!history.is_conflicted(*occurrence));
            assert!(history.conflict(*occurrence).is_none());
            let sole = expected_effects.iter().next().cloned();
            assert_eq!(history.sole_applicable_effect(*occurrence), sole);
            if let Some(effect) = &sole {
                assert!(history.is_sole_applicable(*occurrence, effect));
                assert!(!history.is_sole_applicable(*occurrence, &absent));
            } else {
                assert!(!history.is_sole_applicable(*occurrence, &absent));
            }
        }
    }
}

fn collision_variant(event: &SubmittedEvent) -> SubmittedEvent {
    SubmittedEvent::reply(
        event.id(),
        ActorId::new("collision-actor"),
        discussion_id(0x2abc, 0),
        "collision-payload",
    )
}

fn validate_event_immutability(pool: &[PoolEvent]) {
    let original = pool[0].event.clone();
    let mut only = History::from_events([original.clone()]).expect("single event history");
    let snapshot = only.clone();
    let colliding = collision_variant(&original);
    assert_ne!(colliding, original, "collision variant matched original");

    only.insert(original.clone())
        .expect("identical event id insert is idempotent");
    assert_eq!(
        only, snapshot,
        "idempotent insert mutated the history or event"
    );
    match only.insert(colliding.clone()) {
        Err(HistoryError::EventIdCollision { event_id }) => {
            assert_eq!(event_id, original.id())
        }
        other => panic!("conflicting event id insert must fail, got {other:?}"),
    }
    assert_eq!(
        only, snapshot,
        "failed colliding insert mutated the history or event"
    );
    assert_eq!(only.get(original.id()), Some(&original));
    assert_eq!(
        only.get(original.id()).map(SubmittedEvent::action),
        Some(original.action())
    );

    let other = History::from_events([colliding]).expect("single event history");
    let other_snapshot = other.clone();
    match only.union(&other) {
        Err(HistoryError::EventIdCollision { event_id }) => {
            assert_eq!(event_id, original.id())
        }
        other_result => panic!("colliding union must fail, got {other_result:?}"),
    }
    assert_eq!(only, snapshot, "failed union mutated left history");
    assert_eq!(other, other_snapshot, "failed union mutated right history");

    let source = History::from_events([original.clone(), pool[1].event.clone()])
        .expect("distinct event ids");
    let source_snapshot = source.clone();
    let merged = source
        .union(&History::new())
        .expect("union with empty succeeds");
    assert_eq!(merged, source);
    assert_eq!(source, source_snapshot, "union mutated its source history");
    assert_eq!(merged.get(original.id()), Some(&original));
    assert_eq!(merged.get(pool[1].event.id()), Some(&pool[1].event));
    assert_eq!(
        merged
            .iter()
            .map(SubmittedEvent::id)
            .collect::<Vec<EventId>>(),
        source_snapshot
            .iter()
            .map(SubmittedEvent::id)
            .collect::<Vec<EventId>>(),
        "event iteration order changed across union"
    );
}

fn validate_union_laws(a: &History, b: &History, c: &History) {
    let a_snapshot = a.clone();
    let b_snapshot = b.clone();
    let c_snapshot = c.clone();
    let empty = History::new();

    assert_eq!(a.union(&empty).expect("union empty"), *a);
    assert_eq!(empty.union(a).expect("empty union"), *a);
    assert_eq!(a.union(a).expect("union idempotent"), *a);

    let ab = a.union(b).expect("pool events never collide");
    let ba = b.union(a).expect("pool events never collide");
    assert_eq!(ab, ba, "union is not commutative");
    assert!(ab.contains_history(a));
    assert!(ab.contains_history(b));
    assert!(ab.contains_history(&empty));
    assert_eq!(
        ab.len(),
        a.iter()
            .chain(b.iter())
            .map(SubmittedEvent::id)
            .collect::<BTreeSet<_>>()
            .len(),
        "union length is not the id-set union"
    );
    for event in ab.iter() {
        if let Some(left) = a.get(event.id()) {
            assert_eq!(
                left, event,
                "union replaced the immutable event payload from left"
            );
        }
        if let Some(right) = b.get(event.id()) {
            assert_eq!(
                right, event,
                "union replaced the immutable event payload from right"
            );
        }
        assert!(
            a.get(event.id()).is_some() || b.get(event.id()).is_some(),
            "union invented an event that existed on neither side"
        );
    }

    let bc = b.union(c).expect("pool events never collide");
    let abc_left = ab.union(c).expect("pool events never collide");
    let abc_right = a.union(&bc).expect("pool events never collide");
    assert_eq!(abc_left, abc_right, "union is not associative");
    let ca = c.union(a).expect("pool events never collide");
    assert_eq!(abc_left, ca.union(b).expect("pool events never collide"));
    assert!(abc_left.contains_history(a));
    assert!(abc_left.contains_history(b));
    assert!(abc_left.contains_history(c));
    assert_eq!(abc_left, abc_left.union(&abc_left).expect("idempotent"));

    assert_eq!(*a, a_snapshot, "union mutated left input");
    assert_eq!(*b, b_snapshot, "union mutated middle input");
    assert_eq!(*c, c_snapshot, "union mutated right input");
}

fn validate_common_base(
    a: &History,
    b: &History,
    ab: &History,
    pool: &[PoolEvent],
    revision: Revision,
) {
    let common_events = pool
        .iter()
        .filter(|entry| entry.flags & 0b001 != 0 && entry.flags & 0b010 != 0)
        .map(|entry| entry.event.clone());
    let common = History::from_events(common_events).expect("pool event ids are unique");
    let base = CommonBase::new(revision, common.clone());
    let result = merge_from_common_base(&base, a, b)
        .expect("common base events are present identically in both histories");
    assert_eq!(result.base_revision, revision);
    assert_eq!(result.history, *ab);

    let fixed_missing = SubmittedEvent::reply(
        event_id(0x5f20, 0),
        ActorId::new("missing-base-actor"),
        discussion_id(0x2bcd, 0),
        "missing-base-payload",
    );
    assert!(
        !a.contains_history(
            &History::from_events([fixed_missing.clone()]).expect("single fixed event")
        ),
        "fixed missing-base event cannot collide with generated history"
    );
    let mut base_events: Vec<SubmittedEvent> = common.iter().cloned().collect();
    base_events.push(fixed_missing.clone());
    let missing_history = History::from_events(base_events).expect("distinct event ids");
    match merge_from_common_base(
        &CommonBase::new(revision, missing_history),
        a,
        b,
    ) {
        Err(teff_core::MergeError::CommonBaseMissing { event_id }) => {
            assert_eq!(event_id, fixed_missing.id())
        }
        other => panic!("missing common base event must fail, got {other:?}"),
    }

    let original = pool[0].event.clone();
    let colliding = collision_variant(&original);
    let left = History::from_events([original.clone()]).expect("single event");
    let right = History::from_events([original]).expect("single event");
    let mismatch_base =
        History::from_events([colliding.clone()]).expect("single mismatching event");
    match merge_from_common_base(&CommonBase::new(revision, mismatch_base), &left, &right) {
        Err(teff_core::MergeError::CommonBaseMismatch { event_id }) => {
            assert_eq!(event_id, colliding.id())
        }
        other => panic!("mismatching common base event must fail, got {other:?}"),
    }
}

/// Generates random histories from `data` and checks exact-version decisions,
/// event immutability, union laws, effect laws, and common-base checks.
pub fn check_core_history(data: &[u8]) {
    let mut reader = ByteReader::new(data);
    let mut versions = Vec::with_capacity(VERSION_COUNT);
    for index in 0..VERSION_COUNT {
        versions.push(read_version(&mut reader, index));
    }
    let mut pool = Vec::with_capacity(EVENT_COUNT);
    for index in 0..EVENT_COUNT {
        pool.push(read_pool_event(&mut reader, index, &versions));
    }

    let all = all_pool_history(&pool);
    let a = history_from_pool(&pool, 0);
    let b = history_from_pool(&pool, 1);
    let c = history_from_pool(&pool, 2);

    let mut candidates = BTreeSet::new();
    for version in &versions {
        candidates.insert(version.clone());
        for variant in exact_version_variants(version) {
            candidates.insert(variant);
        }
    }
    let occurrences: BTreeSet<OccurrenceId> = candidates
        .iter()
        .map(|version| version.occurrence)
        .chain(std::iter::once(occurrence_id(0x3abc, 0)))
        .collect();

    validate_exact_versions(&all, &candidates);
    validate_exact_versions(&a, &candidates);
    validate_exact_versions(&b, &candidates);
    validate_exact_versions(&c, &candidates);
    validate_effect_laws(&all, &occurrences);
    validate_effect_laws(&a, &occurrences);
    validate_effect_laws(&b, &occurrences);
    validate_event_immutability(&pool);
    validate_union_laws(&a, &b, &c);

    let ab = a.union(&b).expect("pool events never collide");
    validate_exact_versions(&ab, &candidates);
    validate_effect_laws(&ab, &occurrences);
    validate_common_base(&a, &b, &ab, &pool, Revision::new(data.len() as u64));

    let target = versions[0].clone();
    let decision = decision_from(data.last().copied().unwrap_or(0));
    let decision_event_id = event_id(0x5f00, 0);
    let mut exact = History::new();
    exact
        .insert(SubmittedEvent::decide(
            decision_event_id,
            ActorId::new("exact-actor"),
            target.clone(),
            decision,
            BTreeSet::from([versions[1].clone()]),
        ))
        .expect("single exact decision");
    assert_eq!(
        exact.proposal_verdict(&target),
        ProposalVerdict::Decided(decision)
    );
    assert!(exact.is_decided(&target));
    assert_eq!(exact.is_rejected(&target), decision == DecisionKind::Reject);

    for (variant_index, variant) in exact_version_variants(&target).into_iter().enumerate() {
        assert_ne!(variant, target);
        assert_eq!(
            exact.proposal_verdict(&variant),
            ProposalVerdict::Pending,
            "decision transferred to a one-field variant"
        );
        assert!(!exact.is_decided(&variant));
        assert!(!exact.is_rejected(&variant));

        let variant_event_id = event_id(0x5f10 + variant_index as u16, 0xf00d);
        let mut both = exact.clone();
        both.insert(SubmittedEvent::decide(
            variant_event_id,
            ActorId::new("variant-actor"),
            variant.clone(),
            DecisionKind::Reject,
            BTreeSet::new(),
        ))
        .expect("distinct exact decision events");
        assert_eq!(
            both.proposal_verdict(&target),
            ProposalVerdict::Decided(decision)
        );
        assert_eq!(
            both.proposal_verdict(&variant),
            ProposalVerdict::Decided(DecisionKind::Reject)
        );
        assert_eq!(both.is_rejected(&target), decision == DecisionKind::Reject);
        assert!(both.is_rejected(&variant));
        assert_eq!(
            exact.proposal_verdict(&variant),
            ProposalVerdict::Pending,
            "inserting a variant decision mutated the original history"
        );
    }
}

pub fn run_core_history(data: &[u8]) {
    check_core_history(data);
}
