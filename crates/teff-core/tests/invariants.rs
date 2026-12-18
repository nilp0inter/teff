use proptest::prelude::*;
use std::collections::BTreeSet;
use teff_core::*;

fn fixture_uuid(value: u64) -> String {
    let low = value & 0x0000_ffff_ffff_ffff;
    format!("01900000-0000-7000-8000-{low:012x}")
}

fn did(value: u64) -> DiscussionId {
    DiscussionId::parse(&fixture_uuid(value)).expect("valid fixture UUIDv7")
}

fn eid(value: u64) -> EventId {
    EventId::parse(&fixture_uuid(value)).expect("valid fixture UUIDv7")
}

fn oid(value: u64) -> OccurrenceId {
    OccurrenceId::parse(&fixture_uuid(value)).expect("valid fixture UUIDv7")
}

fn vid(value: u64) -> VersionId {
    VersionId::parse(&fixture_uuid(value)).expect("valid fixture UUIDv7")
}

fn root_of(leaves: &[Vec<u8>]) -> Sha1Digest {
    let refs: Vec<&[u8]> = leaves.iter().map(Vec::as_slice).collect();
    discussion_root(&refs)
}

fn version(
    id: u64,
    thread: u64,
    revision: u64,
    occurrence: u64,
    anchor: Anchor,
    effect: &[u8],
) -> ProposalVersion {
    ProposalVersion {
        id: vid(id),
        thread: did(thread),
        revision: Revision::new(revision),
        occurrence: oid(occurrence),
        anchor,
        effect: Effect::new(effect.to_vec()),
    }
}

fn accept_event(
    event_id: u64,
    actor: &str,
    version: ProposalVersion,
    seen_versions: BTreeSet<ProposalVersion>,
) -> SubmittedEvent {
    SubmittedEvent::decide(
        eid(event_id),
        ActorId::new(actor),
        version,
        DecisionKind::Accept,
        seen_versions,
    )
}

fn pool_event(id: u64) -> SubmittedEvent {
    let thread = did(id % 3);
    let version = ProposalVersion {
        id: vid(id),
        thread,
        revision: Revision::new(id % 4),
        occurrence: oid(id % 2),
        anchor: Anchor::for_fragment(0, b""),
        effect: Effect::new(vec![(id % 3) as u8]),
    };
    match id % 4 {
        0 => SubmittedEvent::propose(
            eid(id),
            ActorId::new("alice"),
            version,
            format!("reason {id}"),
        ),
        1 => SubmittedEvent::decide(
            eid(id),
            ActorId::new("bob"),
            version,
            DecisionKind::Accept,
            BTreeSet::new(),
        ),
        2 => SubmittedEvent::reply(
            eid(id),
            ActorId::new("alice"),
            thread,
            format!("reply {id}"),
        ),
        _ => SubmittedEvent::resolve(
            eid(id),
            ActorId::new("bob"),
            Resolution::new(thread, BTreeSet::new()),
        ),
    }
}

fn pool_history(ids: &BTreeSet<u64>) -> History {
    History::from_events(ids.iter().copied().map(pool_event)).unwrap()
}

fn clean_input(kind: u8) -> CheckInput {
    let anchor = Anchor::for_fragment(2, b"30");
    let record =
        DiscussionRecord::clean(did(1), oid(1), anchor.clone(), b"discussion".to_vec(), true);
    match kind % 5 {
        0 => CheckInput::Readable(Document::parsed(
            Body::new(b"plain markdown".to_vec()),
            Vec::new(),
            true,
        )),
        1 => CheckInput::Readable(Document::parsed(
            Body::new(b"30".to_vec()),
            vec![record],
            true,
        )),
        2 => CheckInput::Readable(Document::parsed(
            Body::new(b"31".to_vec()),
            vec![record],
            true,
        )),
        3 => CheckInput::Readable(Document::parsed(
            Body::new(b"30".to_vec()),
            vec![record.with_root(fragment_sha1(b"corrupt"))],
            true,
        )),
        _ => CheckInput::Unreadable,
    }
}

fn assert_unchanged_refusal(
    state: &State,
    before: &State,
    result: Result<State, DomainError>,
    expected: DomainError,
) {
    assert_eq!(result, Err(expected));
    assert_eq!(state, before);
    assert_eq!(state.revision, before.revision);
}

// PUB-01, PUB-02: marker-only body projection and hidden metadata invisibility.
proptest! {
    #[test]
    fn prop_pub_01_marker_only_projection(
        prefix in prop::collection::vec(any::<u8>(), 0..8),
        suffix in prop::collection::vec(any::<u8>(), 0..8),
        summary in prop::collection::vec(any::<u8>(), 0..8),
        metadata in prop::collection::vec(any::<u8>(), 0..8),
        slot in any::<usize>(),
    ) {
        let mut base: Vec<DocElement> = prefix
            .into_iter()
            .map(DocElement::Byte)
            .collect();
        base.push(DocElement::Footnote { summary, metadata });
        base.extend(suffix.into_iter().map(DocElement::Byte));

        let mut with_marker = base.clone();
        let position = slot % (base.len() + 1);
        with_marker.insert(position, DocElement::Marker);

        prop_assert_eq!(body_bytes(&base), body_bytes(&with_marker));
        prop_assert_eq!(
            public_projection(&with_marker).iter().filter(|e| matches!(e, PublicElement::Marker)).count(),
            1
        );
    }

    #[test]
    fn prop_pub_02_hidden_metadata_only_edit(
        prefix in prop::collection::vec(any::<u8>(), 0..8),
        suffix in prop::collection::vec(any::<u8>(), 0..8),
        summary in prop::collection::vec(any::<u8>(), 0..8),
        metadata in prop::collection::vec(any::<u8>(), 0..8),
        replacement in prop::collection::vec(any::<u8>(), 0..8),
    ) {
        let mut elements: Vec<DocElement> = prefix.into_iter().map(DocElement::Byte).collect();
        elements.push(DocElement::Footnote {
            summary: summary.clone(),
            metadata,
        });
        elements.extend(suffix.into_iter().map(DocElement::Byte));

        let mapped = map_hidden_metadata(&elements, |_| replacement.clone());
        prop_assert_eq!(body_bytes(&elements), body_bytes(&mapped));
        prop_assert_eq!(public_projection(&elements), public_projection(&mapped));
        prop_assert!(public_projection(&mapped).contains(&PublicElement::Summary(summary)));
    }
}

// SEL-01: guarded backward selection and splice at the exact selected fragment.
proptest! {
    #[test]
    fn prop_sel_01_guarded_splice(
        prefix in "[a-z]{0,12}",
        fragment in "[a-z]{0,12}",
        suffix in "[a-z]{0,12}",
        replacement in "[a-z]{0,12}",
    ) {
        let body = Body::new(format!("{prefix}{fragment}{suffix}").into_bytes());
        let endpoint = prefix.len() + fragment.len();
        let anchor = Anchor::for_fragment(endpoint, fragment.as_bytes());
        let spliced = guarded_splice(&body, &anchor, replacement.as_bytes()).unwrap();
        let expected = format!("{prefix}{replacement}{suffix}").into_bytes();
        prop_assert_eq!(spliced.body.as_bytes(), expected.as_slice());
        prop_assert!(spliced.anchor.is_synced(&spliced.body));
        prop_assert_eq!(spliced.anchor.byte_length, replacement.len());

        let stale = Anchor::new(endpoint, fragment.len(), fragment_sha1(b"other"));
        let mismatch = matches!(
            guarded_splice(&body, &stale, replacement.as_bytes()),
            Err(SpliceError::DigestMismatch { .. })
        );
        prop_assert!(mismatch);
    }

    #[test]
    fn prop_sel_01_zero_length(
        prefix in "[a-z]{0,12}",
        suffix in "[a-z]{0,12}",
        replacement in "[a-z]{0,12}",
    ) {
        let body = Body::new(format!("{prefix}{suffix}").into_bytes());
        let anchor = Anchor::for_fragment(prefix.len(), b"");
        let spliced = guarded_splice(&body, &anchor, replacement.as_bytes()).unwrap();
        let expected = format!("{prefix}{replacement}{suffix}").into_bytes();
        prop_assert_eq!(spliced.body.as_bytes(), expected.as_slice());
    }
}

// REV-01: a decision is observed only for its exact version.
proptest! {
    #[test]
    fn prop_rev_01_exact_version(
        actor in "[a-z]{1,8}",
        occurrence in any::<u64>(),
        rev_a in any::<u64>(),
        rev_b in any::<u64>(),
    ) {
        let anchor = Anchor::for_fragment(0, b"");
        let occurrence_value = occurrence;
        let occurrence = oid(occurrence_value);
        let u = version(1, 7, rev_a, occurrence_value, anchor.clone(), b"a");
        let v = version(2, 7, rev_b, occurrence_value, anchor, b"a");
        let mut history = History::new();
        history
            .insert(accept_event(1, &actor, u.clone(), BTreeSet::new()))
            .unwrap();

        prop_assert_eq!(u.occurrence, occurrence);
        prop_assert_eq!(v.occurrence, occurrence);
        prop_assert_eq!(history.proposal_verdict(&u), ProposalVerdict::Decided(DecisionKind::Accept));
        prop_assert_eq!(history.proposal_verdict(&v), ProposalVerdict::Pending);
        prop_assert!(!history.is_decided(&v));
    }
}

// REV-02: reply identity, arbitrary seen sets, and thread-local resolution.
proptest! {
    #[test]
    fn prop_rev_02_reply_identity_and_resolution(
        reply_count in 2usize..5,
        actor in "[a-z]{1,8}",
        seen_flags in prop::collection::vec(any::<bool>(), 5..6),
        seen_noise in prop::collection::btree_set(400u64..410, 0..5),
    ) {
        let first = did(1);
        let second = did(2);
        let actor_id = ActorId::new(actor.clone());
        let anchor = Anchor::for_fragment(0, b"");
        let shared = version(50, 1, 0, 7, anchor.clone(), b"shared");
        let other = version(51, 2, 0, 7, anchor, b"shared");
        prop_assert_eq!(shared.occurrence, other.occurrence);

        let mut history = History::new();
        history
            .insert(SubmittedEvent::propose(
                eid(12),
                ActorId::new(actor.clone()),
                shared.clone(),
                "shared",
            ))
            .unwrap();
        history
            .insert(SubmittedEvent::propose(
                eid(13),
                ActorId::new(actor.clone()),
                other.clone(),
                "other",
            ))
            .unwrap();
        history
            .insert(accept_event(10, &actor, shared, BTreeSet::new()))
            .unwrap();
        history
            .insert(accept_event(11, &actor, other, BTreeSet::new()))
            .unwrap();

        let mut reply_ids = BTreeSet::new();
        let mut seen = BTreeSet::new();
        for (index, is_seen) in seen_flags.iter().take(reply_count).enumerate() {
            let reply_id = eid(100 + index as u64);
            reply_ids.insert(reply_id);
            if *is_seen {
                seen.insert(reply_id);
            }
            history
                .insert(SubmittedEvent::reply(
                    reply_id,
                    ActorId::new(actor.clone()),
                    first,
                    format!("reply {index}"),
                ))
                .unwrap();
        }
        for noise in seen_noise {
            seen.insert(eid(noise));
        }
        history
            .insert(SubmittedEvent::resolve(
                eid(200),
                ActorId::new(actor.clone()),
                Resolution::new(first, seen),
            ))
            .unwrap();

        prop_assert_eq!(&history.replies_for(first), &reply_ids);
        prop_assert_eq!(history.replies_for(first).len(), reply_count);
        for reply_id in &reply_ids {
            prop_assert_eq!(history.get(*reply_id).unwrap().actor(), &actor_id);
        }

        // A complete seen set preserves resolution; any unseen reply reopens it.
        let all_seen = seen_flags[..reply_count].iter().all(|seen| *seen);
        let expected = if all_seen {
            ThreadStatus::Resolved
        } else {
            ThreadStatus::Reopened
        };
        prop_assert_eq!(history.thread_status(first), expected);

        history
            .insert(SubmittedEvent::reply(
                eid(300),
                ActorId::new(actor),
                second,
                "other thread",
            ))
            .unwrap();
        prop_assert_eq!(history.thread_status(first), expected);
        prop_assert_eq!(history.thread_status(second), ThreadStatus::Open);

        let late_reply = eid(301);
        history
            .insert(SubmittedEvent::reply(
                late_reply,
                ActorId::new("late"),
                first,
                "late same-thread reply",
            ))
            .unwrap();
        prop_assert!(history.replies_for(first).contains(&late_reply));
        prop_assert_eq!(history.thread_status(first), ThreadStatus::Reopened);
    }
}

// REV-03: supersession requires every stated condition and never invents a reject.
proptest! {
    #[test]
    fn prop_rev_03_supersession_conditions(
        seen_target in any::<bool>(),
        same_occurrence in any::<bool>(),
        same_effect in any::<bool>(),
        decided in any::<bool>(),
        seen_noise in prop::collection::btree_set(0u64..8, 0..5),
    ) {
        let anchor = Anchor::for_fragment(0, b"");
        let target = version(20, 1, 0, 10, anchor.clone(), b"target");
        let accepted_effect: &[u8] = if same_effect {
            b"target"
        } else {
            b"accepted"
        };
        let accepted = version(
            21,
            1,
            1,
            if same_occurrence { 10 } else { 11 },
            anchor,
            accepted_effect,
        );
        let mut seen: BTreeSet<ProposalVersion> = seen_noise
            .iter()
            .map(|id| {
                version(
                    100 + *id,
                    2,
                    0,
                    12,
                    Anchor::for_fragment(0, b""),
                    b"noise",
                )
            })
            .collect();
        if seen_target {
            seen.insert(target.clone());
        }
        let mut events = vec![
            SubmittedEvent::propose(
                eid(30),
                ActorId::new("alice"),
                target.clone(),
                "target",
            ),
            SubmittedEvent::propose(
                eid(31),
                ActorId::new("alice"),
                accepted.clone(),
                "accepted",
            ),
            accept_event(32, "bob", accepted, seen),
        ];
        if decided {
            events.push(SubmittedEvent::decide(
                eid(33),
                ActorId::new("bob"),
                target.clone(),
                DecisionKind::Withdraw,
                BTreeSet::new(),
            ));
        }
        let history = History::from_events(events).unwrap();
        let expected = seen_target && same_occurrence && !same_effect && !decided;
        prop_assert_eq!(history.is_decided(&target), decided);
        prop_assert_eq!(history.is_superseded(&target), expected);
        prop_assert!(!history.is_rejected(&target));
        if decided {
            prop_assert_eq!(
                history.proposal_verdict(&target),
                ProposalVerdict::Decided(DecisionKind::Withdraw)
            );
        } else {
            prop_assert_eq!(history.proposal_verdict(&target), ProposalVerdict::Pending);
        }
    }

    #[test]
    fn prop_rev_03_reject_only_is_not_supersession(
        effect in prop::collection::vec(any::<u8>(), 0..8),
    ) {
        let target = version(40, 1, 0, 10, Anchor::for_fragment(0, b""), &effect);
        let mut seen = BTreeSet::new();
        seen.insert(target.clone());
        let history = History::from_events([
            SubmittedEvent::propose(
                eid(40),
                ActorId::new("alice"),
                target.clone(),
                "target",
            ),
            SubmittedEvent::decide(
                eid(41),
                ActorId::new("bob"),
                target.clone(),
                DecisionKind::Reject,
                seen,
            ),
        ])
        .unwrap();
        prop_assert!(!history.is_superseded(&target));
        prop_assert!(history.is_rejected(&target));
        prop_assert_eq!(
            history.proposal_verdict(&target),
            ProposalVerdict::Decided(DecisionKind::Reject)
        );
    }
}

// REV-05: merge observations are order-independent. Left-only and right-only
// cases are additional Rust properties, not claims about the Lean compatibility theorem.
proptest! {
    #[test]
    fn prop_rev_05_merge_observations(
        case in 0u8..4,
        left_bytes in prop::collection::vec(any::<u8>(), 0..8),
        right_bytes in prop::collection::vec(any::<u8>(), 0..8),
        left_actor in "[a-z]{1,8}",
        right_actor in "[a-z]{1,8}",
    ) {
        let (left_effect, right_effect) = match case {
            0 => {
                prop_assume!(left_bytes != right_bytes);
                (
                    Some(Effect::new(left_bytes.clone())),
                    Some(Effect::new(right_bytes.clone())),
                )
            }
            1 => {
                let effect = Effect::new(left_bytes.clone());
                (Some(effect.clone()), Some(effect))
            }
            2 => (Some(Effect::new(left_bytes.clone())), None),
            _ => (None, Some(Effect::new(right_bytes.clone()))),
        };
        let expected_sole = match case {
            0 => None,
            1 | 2 => Some(Effect::new(left_bytes.clone())),
            _ => Some(Effect::new(right_bytes.clone())),
        };
        let occurrence_value = 77;
        let anchor = Anchor::for_fragment(2, b"30");
        let left_version = left_effect.as_ref().map(|effect| {
            version(
                100,
                1,
                0,
                occurrence_value,
                anchor.clone(),
                effect.as_bytes(),
            )
        });
        let right_version = right_effect.as_ref().map(|effect| {
            version(
                101,
                1,
                0,
                occurrence_value,
                anchor,
                effect.as_bytes(),
            )
        });
        let mut left = History::new();
        if let Some(version) = left_version {
            left.insert(accept_event(
                1000,
                &left_actor,
                version,
                BTreeSet::new(),
            ))
            .unwrap();
        }
        let mut right = History::new();
        if let Some(version) = right_version {
            right.insert(accept_event(
                1001,
                &right_actor,
                version,
                BTreeSet::new(),
            ))
            .unwrap();
        }
        let base = CommonBase::new(Revision::ZERO, History::new());
        let forward = merge_from_common_base(&base, &left, &right)
            .unwrap()
            .history;
        let reverse = merge_from_common_base(&base, &right, &left)
            .unwrap()
            .history;
        let occurrence = oid(occurrence_value);
        prop_assert_eq!(&forward, &reverse);
        prop_assert_eq!(forward.conflict(occurrence), reverse.conflict(occurrence));
        prop_assert_eq!(
            forward.sole_applicable_effect(occurrence),
            reverse.sole_applicable_effect(occurrence)
        );
        prop_assert_eq!(
            forward.sole_applicable_effect(occurrence),
            expected_sole
        );
        if case == 0 {
            prop_assert!(forward.conflict(occurrence).is_some());
            prop_assert!(forward.sole_applicable_effect(occurrence).is_none());
        } else {
            prop_assert!(forward.conflict(occurrence).is_none());
        }
    }
}

// REV-04: union is an idempotent, commutative, associative semilattice.
proptest! {
    #[test]
    fn prop_rev_04_union_laws(
        a_ids in prop::collection::btree_set(0u64..12, 0..12),
        b_ids in prop::collection::btree_set(0u64..12, 0..12),
        c_ids in prop::collection::btree_set(0u64..12, 0..12),
    ) {
        let a = pool_history(&a_ids);
        let b = pool_history(&b_ids);
        let c = pool_history(&c_ids);

        prop_assert_eq!(a.union(&b).unwrap(), b.union(&a).unwrap());
        prop_assert_eq!(a.union(&a).unwrap(), a.clone());
        prop_assert_eq!(
            a.union(&b).unwrap().union(&c).unwrap(),
            a.union(&b.union(&c).unwrap()).unwrap()
        );
    }

    #[test]
    fn prop_rev_04_contributor_union(
        a_actors in prop::collection::btree_set(0u64..3, 1..4),
        b_actors in prop::collection::btree_set(0u64..3, 1..4),
    ) {
        let anchor = Anchor::for_fragment(0, b"");
        let v = version(9, 4, 0, 12, anchor, b"shared");
        let occurrence = v.occurrence;
        let effect = v.effect.clone();
        let mut left = History::new();
        let mut right = History::new();

        for actor in &a_actors {
            left.insert(accept_event(
                10 + *actor,
                &format!("actor-{actor}"),
                v.clone(),
                BTreeSet::new(),
            ))
            .unwrap();
        }
        for actor in &b_actors {
            right.insert(accept_event(
                30 + *actor,
                &format!("actor-{actor}"),
                v.clone(),
                BTreeSet::new(),
            ))
            .unwrap();
        }
        let base = CommonBase::new(Revision::ZERO, History::new());
        let merged = merge_from_common_base(&base, &left, &right).unwrap().history;

        let mut expected = BTreeSet::new();
        expected.extend(a_actors.iter().map(|id| ActorId::new(format!("actor-{id}"))));
        expected.extend(b_actors.iter().map(|id| ActorId::new(format!("actor-{id}"))));
        prop_assert_eq!(merged.accepted_contributors(occurrence, &effect), expected);
        prop_assert_eq!(merged.accepted_effects(occurrence).len(), 1);
        prop_assert_eq!(merged.sole_applicable_effect(occurrence), Some(effect));
        prop_assert!(merged.conflict(occurrence).is_none());
    }
}

// DOC-01: updating one record preserves unrelated records exactly.
proptest! {
    #[test]
    fn prop_doc_01_unrelated_record_preservation(
        p0 in "[a-z]{0,6}",
        frag_a in "[a-z]{0,6}",
        p1 in "[a-z]{0,6}",
        frag_b in "[a-z]{0,6}",
        p2 in "[a-z]{0,6}",
        payload_a in "[a-z]{0,12}",
        payload_b in "[a-z]{0,12}",
        new_payload in "[a-z]{0,12}",
    ) {
        let body_text = format!("{p0}{frag_a}{p1}{frag_b}{p2}");
        let body = Body::new(body_text.into_bytes());
        let endpoint_a = p0.len() + frag_a.len();
        let endpoint_b = endpoint_a + p1.len() + frag_b.len();
        let anchor_a = Anchor::for_fragment(endpoint_a, frag_a.as_bytes());
        let anchor_b = Anchor::for_fragment(endpoint_b, frag_b.as_bytes());

        let record_a = DiscussionRecord::clean(
            did(1),
            oid(10),
            anchor_a.clone(),
            payload_a.into_bytes(),
            false,
        );
        let record_b = DiscussionRecord::clean(
            did(2),
            oid(20),
            anchor_b,
            payload_b.into_bytes(),
            false,
        );
        let state = State::new(
            Revision::ZERO,
            Document::parsed(body.clone(), vec![record_a, record_b.clone()], true),
        );
        let new_a = DiscussionRecord::clean(
            did(1),
            oid(10),
            anchor_a,
            new_payload.into_bytes(),
            false,
        );
        let updated = state.edit_record(Revision::ZERO, new_a.clone()).unwrap();
        prop_assert_eq!(updated.revision, Revision::new(1));
        prop_assert_eq!(updated.doc.body(), Some(&body));
        let records = updated.doc.records().unwrap();
        prop_assert_eq!(&records[0], &new_a);
        prop_assert_eq!(&records[1], &record_b);
        prop_assert!(updated.doc.valid());
    }
}

// INT-03, INT-05: quarantine preserves corrupt bytes and allows unrelated edit.
proptest! {
    #[test]
    fn prop_int_03_05_quarantine(
        payload_a in "[a-z]{0,12}",
        payload_b in "[a-z]{0,12}",
        new_payload in "[a-z]{0,12}",
        raw in prop::collection::vec(any::<u8>(), 0..24),
    ) {
        let body = Body::new(b"abcdef".to_vec());
        let anchor_a = Anchor::for_fragment(2, b"ab");
        let anchor_b = Anchor::for_fragment(6, b"ef");
        let record_a = DiscussionRecord::clean(
            did(1),
            oid(1),
            anchor_a.clone(),
            payload_a.into_bytes(),
            false,
        );
        let mut corrupt_b = DiscussionRecord::clean(
            did(2),
            oid(2),
            anchor_b,
            payload_b.into_bytes(),
            false,
        );
        corrupt_b.marker_ok = false;

        let state = State::new(
            Revision::ZERO,
            Document::parsed(body.clone(), vec![record_a, corrupt_b.clone()], true),
        );
        let quarantine = state.quarantine();
        prop_assert_eq!(&quarantine.affected_discussions, &vec![did(2)]);
        prop_assert_eq!(&quarantine.preserved_records, &vec![corrupt_b.clone()]);
        prop_assert!(quarantine.commit_blocked);
        prop_assert!(!quarantine.ordinary_writes_disabled);

        let new_a = DiscussionRecord::clean(
            did(1),
            oid(1),
            anchor_a,
            new_payload.into_bytes(),
            false,
        );
        let updated = state.edit_record(Revision::ZERO, new_a).unwrap();
        let records = updated.doc.records().unwrap();
        prop_assert_eq!(&records[1], &corrupt_b);
        prop_assert_eq!(updated.doc.body(), Some(&body));
        prop_assert_eq!(updated.quarantine().preserved_records, vec![corrupt_b]);
        let commit_blocked = matches!(
            updated.commit(updated.revision),
            Err(DomainError::Refused(RefusalReason::CorruptDocument { .. }))
        );
        prop_assert!(commit_blocked);

        let ambiguous = State::new(Revision::ZERO, Document::ambiguous(raw.clone()));
        let q = ambiguous.quarantine();
        prop_assert_eq!(q.preserved_raw_document, Some(raw));
        prop_assert!(q.commit_blocked);
        prop_assert!(q.ordinary_writes_disabled);
        let ambiguous_commit = matches!(
            ambiguous.commit(Revision::ZERO),
            Err(DomainError::Refused(RefusalReason::AmbiguousDocument))
        );
        prop_assert!(ambiguous_commit);
    }
}

// INT-04: external target edit is desync, permits commit, blocks apply, and warns.
proptest! {
    #[test]
    fn prop_int_04_desync(
        prefix in "[a-z]{0,6}",
        fragment in "[a-z]{1,12}",
        suffix in "[a-z]{0,6}",
        payload in "[a-z]{0,12}",
        replacement in "[a-z]{0,12}",
    ) {
        let mut chars = fragment.chars();
        let first = chars.next().unwrap();
        let rest = chars.as_str();
        let other = if first == 'z' { 'a' } else { 'z' };
        let changed = format!("{other}{rest}");
        prop_assume!(changed != fragment);

        let original_body = Body::new(format!("{prefix}{fragment}{suffix}").into_bytes());
        let changed_body = Body::new(format!("{prefix}{changed}{suffix}").into_bytes());
        let endpoint = prefix.len() + fragment.len();
        let anchor = Anchor::for_fragment(endpoint, fragment.as_bytes());
        let record = DiscussionRecord::clean(
            did(1),
            oid(5),
            anchor.clone(),
            payload.into_bytes(),
            false,
        );
        prop_assert_eq!(record.health(&original_body), RecordHealth::Clean);
        prop_assert_eq!(record.health(&changed_body), RecordHealth::Desynchronized);

        let desync = State::new(
            Revision::ZERO,
            Document::parsed(changed_body, vec![record.clone()], true),
        );
        let report = desync.validation_report();
        prop_assert!(report.is_valid());
        prop_assert_eq!(report.outcome(), ValidationOutcome::Desynchronized {
            discussions: vec![did(1)],
        });
        prop_assert_eq!(file_status(&desync.doc, false), CheckStatus::Ok);
        prop_assert_eq!(file_status(&desync.doc, true), CheckStatus::Invalid);

        let committed = desync.commit(Revision::ZERO).unwrap();
        prop_assert_eq!(committed.revision, Revision::new(1));

        let v = version(1, 1, 0, 5, anchor, replacement.as_bytes());
        let history = History::from_events([
            accept_event(1, "alice", v, BTreeSet::new()),
        ])
        .unwrap();
        let blocked = matches!(
            desync.apply_accepted_effect(Revision::ZERO, &history, did(1)),
            Err(DomainError::Refused(RefusalReason::DesynchronizedTarget { .. }))
        );
        prop_assert!(blocked);
    }
}

// INT-01: refused operations preserve the exact state and revision.
proptest! {
    #[test]
    fn prop_int_01_bad_next_record(
        bad_kind in 0u8..3,
        summary in prop::collection::vec(any::<u8>(), 0..8),
    ) {
        let anchor = Anchor::for_fragment(2, b"30");
        let target = DiscussionRecord::clean(
            did(1),
            oid(1),
            anchor.clone(),
            b"target".to_vec(),
            false,
        );
        let other = DiscussionRecord::clean(
            did(2),
            oid(2),
            anchor.clone(),
            b"other".to_vec(),
            false,
        );
        let state = State::new(
            Revision::new(7),
            Document::parsed(Body::new(b"30".to_vec()), vec![target, other], true),
        );
        let before = state.clone();
        let mut next = DiscussionRecord::clean(did(1), oid(1), anchor, summary, false);
        match bad_kind {
            0 => next.well_formed = false,
            1 => next.marker_ok = false,
            _ => next = next.with_root(fragment_sha1(b"bad next")),
        }
        assert_unchanged_refusal(
            &state,
            &before,
            state.edit_record(state.revision, next),
            DomainError::Refused(RefusalReason::InvalidNextRecord {
                discussion: did(1),
            }),
        );
    }

    #[test]
    fn prop_int_01_corrupt_or_root_mismatch_target(
        corruption in 0u8..3,
        revision in 1u64..1_000,
        replacement in "[a-z]{0,8}",
    ) {
        let anchor = Anchor::for_fragment(2, b"30");
        let mut target = DiscussionRecord::clean(
            did(1),
            oid(1),
            anchor.clone(),
            b"target".to_vec(),
            false,
        );
        match corruption {
            0 => target.well_formed = false,
            1 => target.marker_ok = false,
            _ => target = target.with_root(fragment_sha1(b"bad root")),
        }
        let other = DiscussionRecord::clean(
            did(2),
            oid(2),
            anchor.clone(),
            b"other".to_vec(),
            false,
        );
        let state = State::new(
            Revision::new(revision),
            Document::parsed(Body::new(b"30".to_vec()), vec![target, other], true),
        );
        let before = state.clone();
        let next = DiscussionRecord::clean(
            did(1),
            oid(1),
            anchor.clone(),
            b"next".to_vec(),
            false,
        );
        let accepted = version(1, 1, 0, 1, anchor, replacement.as_bytes());
        let history = History::from_events([accept_event(
            1,
            "alice",
            accepted,
            BTreeSet::new(),
        )])
        .unwrap();
        let expected = DomainError::Refused(RefusalReason::CorruptTarget {
            discussion: did(1),
        });
        assert_unchanged_refusal(
            &state,
            &before,
            state.edit_record(state.revision, next),
            expected.clone(),
        );
        assert_unchanged_refusal(
            &state,
            &before,
            state.apply_accepted_effect(state.revision, &history, did(1)),
            expected,
        );
    }

    #[test]
    fn prop_int_01_unsynced_apply(
        prefix in "[a-z]{0,4}",
        fragment in "[a-z]{1,6}",
        suffix in "[a-z]{0,4}",
        replacement in "[a-z]{0,8}",
        revision in 1u64..1_000,
    ) {
        let mut chars = fragment.chars();
        let first = chars.next().unwrap();
        let other = if first == 'z' { 'a' } else { 'z' };
        let changed = format!("{other}{}", chars.as_str());
        let original_body = Body::new(format!("{prefix}{fragment}{suffix}").into_bytes());
        let changed_body = Body::new(format!("{prefix}{changed}{suffix}").into_bytes());
        let endpoint = prefix.len() + fragment.len();
        let anchor = Anchor::for_fragment(endpoint, fragment.as_bytes());
        let record = DiscussionRecord::clean(
            did(1),
            oid(1),
            anchor.clone(),
            b"target".to_vec(),
            false,
        );
        prop_assert!(record.is_intact());
        prop_assert!(record.is_synced(&original_body));
        prop_assert!(!record.is_synced(&changed_body));
        let state = State::new(
            Revision::new(revision),
            Document::parsed(changed_body, vec![record], true),
        );
        let before = state.clone();
        let accepted = version(1, 1, 0, 1, anchor, replacement.as_bytes());
        let history = History::from_events([accept_event(
            1,
            "alice",
            accepted,
            BTreeSet::new(),
        )])
        .unwrap();
        assert_unchanged_refusal(
            &state,
            &before,
            state.apply_accepted_effect(state.revision, &history, did(1)),
            DomainError::Refused(RefusalReason::DesynchronizedTarget {
                discussion: did(1),
            }),
        );
    }

    #[test]
    fn prop_int_01_conflicted_apply(
        left in "[a-z]{1,8}",
        right in "[a-z]{1,8}",
    ) {
        prop_assume!(left != right);
        let anchor = Anchor::for_fragment(2, b"30");
        let record = DiscussionRecord::clean(
            did(1),
            oid(5),
            anchor.clone(),
            b"target".to_vec(),
            false,
        );
        let state = State::new(
            Revision::new(9),
            Document::parsed(Body::new(b"30".to_vec()), vec![record], true),
        );
        let before = state.clone();
        let left_version = version(1, 1, 0, 5, anchor.clone(), left.as_bytes());
        let right_version = version(2, 1, 0, 5, anchor, right.as_bytes());
        let history = History::from_events([
            accept_event(1, "alice", left_version, BTreeSet::new()),
            accept_event(2, "bob", right_version, BTreeSet::new()),
        ])
        .unwrap();
        assert_unchanged_refusal(
            &state,
            &before,
            state.apply_accepted_effect(state.revision, &history, did(1)),
            DomainError::Refused(RefusalReason::Conflict { occurrence: oid(5) }),
        );
    }

    #[test]
    fn prop_int_01_idempotent_reapply(
        revision in 1u64..1_000,
        fragment in "[a-z]{1,8}",
        replacement in "[a-z]{0,8}",
    ) {
        let anchor = Anchor::for_fragment(fragment.len(), fragment.as_bytes());
        let record = DiscussionRecord::clean(
            did(1),
            oid(1),
            anchor.clone(),
            b"target".to_vec(),
            false,
        );
        let state = State::new(
            Revision::new(revision),
            Document::parsed(Body::new(fragment.as_bytes().to_vec()), vec![record], true),
        );
        let accepted = version(1, 1, 0, 1, anchor, replacement.as_bytes());
        let history = History::from_events([accept_event(
            1,
            "alice",
            accepted,
            BTreeSet::new(),
        )])
        .unwrap();
        let applied = state
            .apply_accepted_effect(state.revision, &history, did(1))
            .unwrap();
        let reapplied = applied
            .apply_accepted_effect(applied.revision, &history, did(1))
            .unwrap();
        prop_assert_eq!(&reapplied, &applied);
        prop_assert_eq!(reapplied.revision, applied.revision);
        if replacement == fragment {
            prop_assert_eq!(applied, state);
        } else {
            prop_assert_eq!(applied.revision, Revision::new(revision + 1));
            prop_assert_eq!(
                applied.doc.body().unwrap().as_bytes(),
                replacement.as_bytes()
            );
            prop_assert!(applied.doc.valid());
        }
    }
}

// INT-02: every operation rejects non-current stamps and honors current validity.
proptest! {
    #[test]
    fn prop_int_02_operation_stamps_and_commit_equivalence(
        r in 1u64..1_000_000,
        operation in 0u8..3,
        stamp_kind in 0u8..3,
        valid in any::<bool>(),
        fragment in "[a-z]{1,8}",
        replacement in "[a-z]{0,8}",
        summary in "[a-z]{0,8}",
    ) {
        let anchor = Anchor::for_fragment(fragment.len(), fragment.as_bytes());
        let record = DiscussionRecord::clean(
            did(1),
            oid(1),
            anchor.clone(),
            b"summary".to_vec(),
            false,
        );
        let state = State::new(
            Revision::new(r),
            Document::parsed(
                Body::new(fragment.as_bytes().to_vec()),
                vec![record],
                valid,
            ),
        );
        let before = state.clone();
        let stamp = match stamp_kind {
            0 => Revision::new(r - 1),
            1 => Revision::new(r),
            _ => Revision::new(r + 1),
        };
        let next = DiscussionRecord::clean(
            did(1),
            oid(1),
            anchor.clone(),
            summary.into_bytes(),
            false,
        );
        let accepted = version(1, 1, 0, 1, anchor, replacement.as_bytes());
        let history = History::from_events([accept_event(
            1,
            "alice",
            accepted,
            BTreeSet::new(),
        )])
        .unwrap();
        let result = match operation {
            0 => state.edit_record(stamp, next.clone()),
            1 => state.apply_accepted_effect(stamp, &history, did(1)),
            _ => state.commit(stamp),
        };
        if stamp != state.revision {
            assert_unchanged_refusal(
                &state,
                &before,
                result,
                DomainError::Refused(RefusalReason::StaleRevision {
                    expected: stamp,
                    actual: state.revision,
                }),
            );
        } else if !valid {
            assert_unchanged_refusal(
                &state,
                &before,
                result,
                DomainError::Refused(RefusalReason::StructureInvalid),
            );
        } else {
            let succeeded = result.unwrap();
            match operation {
                0 => {
                    prop_assert_eq!(succeeded.revision, Revision::new(r + 1));
                    prop_assert_eq!(&succeeded.doc.records().unwrap()[0], &next);
                    prop_assert!(succeeded.doc.valid());
                }
                1 => {
                    if replacement == fragment {
                        // Applying an already-present effect is intentionally idempotent.
                        prop_assert_eq!(succeeded, state);
                    } else {
                        prop_assert_eq!(succeeded.revision, Revision::new(r + 1));
                        prop_assert_eq!(
                            succeeded.doc.body().unwrap().as_bytes(),
                            replacement.as_bytes()
                        );
                        prop_assert!(succeeded.doc.valid());
                    }
                }
                _ => {
                    prop_assert_eq!(succeeded.revision, Revision::new(r + 1));
                    prop_assert_eq!(succeeded.doc, state.doc);
                }
            }
        }
    }
}

// CI-03, CI-04, CI-05, CI-06: order, severity, strict monotonicity, empty.
proptest! {
    #[test]
    fn prop_ci_order_and_severity(
        kinds in prop::collection::vec(0u8..5, 0..12),
        status_ids in prop::collection::vec(0u8..3, 0..12),
    ) {
        let statuses: Vec<CheckStatus> = status_ids
            .iter()
            .map(|id| match id {
                0 => CheckStatus::Ok,
                1 => CheckStatus::Invalid,
                _ => CheckStatus::Unreadable,
            })
            .collect();
        let expected_rank = statuses.iter().map(|s| s.rank()).max().unwrap_or(0);
        prop_assert_eq!(aggregate_status(statuses.clone()).rank(), expected_rank);
        let mut reversed_statuses = statuses.clone();
        reversed_statuses.reverse();
        prop_assert_eq!(aggregate_status(statuses), aggregate_status(reversed_statuses));

        let inputs: Vec<CheckInput> = kinds.iter().map(|kind| clean_input(*kind)).collect();
        let mut reversed_inputs = inputs.clone();
        reversed_inputs.reverse();
        for strict in [false, true] {
            prop_assert_eq!(ci_status(&inputs, strict), ci_status(&reversed_inputs, strict));
        }
        prop_assert!(ci_status(&inputs, false).rank() <= ci_status(&inputs, true).rank());
        if inputs.is_empty() {
            prop_assert_eq!(ci_status(&inputs, false), CheckStatus::Unreadable);
            prop_assert_eq!(ci_status(&inputs, true), CheckStatus::Unreadable);
        }
        if inputs.iter().any(|input| matches!(input, CheckInput::Unreadable)) {
            prop_assert_eq!(ci_status(&inputs, false), CheckStatus::Unreadable);
            prop_assert_eq!(ci_status(&inputs, true), CheckStatus::Unreadable);
        }
    }
}

// CI-01: the pure status functions are repeatable and do not mutate their inputs.
proptest! {
    #[test]
    fn prop_ci_01_repeatability_and_input_immutability(
        kinds in prop::collection::vec(0u8..5, 0..12),
        strict in any::<bool>(),
    ) {
        let inputs: Vec<CheckInput> = kinds.iter().map(|kind| clean_input(*kind)).collect();
        let before = inputs.clone();
        let first = ci_status(&inputs, strict);
        let second = ci_status(&inputs, strict);
        prop_assert_eq!(first, second);
        prop_assert_eq!(&inputs, &before);
        let first_items: Vec<CheckStatus> = inputs
            .iter()
            .map(|input| item_status(input, strict))
            .collect();
        let second_items: Vec<CheckStatus> = inputs
            .iter()
            .map(|input| item_status(input, strict))
            .collect();
        prop_assert_eq!(first_items, second_items);
        prop_assert_eq!(&inputs, &before);
    }

    #[test]
    fn prop_ci_02_single_input_replacement(
        kinds in prop::collection::vec(0u8..5, 1..12),
        replacement_kind in 0u8..5,
        index in any::<usize>(),
        strict in any::<bool>(),
    ) {
        let inputs: Vec<CheckInput> = kinds.iter().map(|kind| clean_input(*kind)).collect();
        let replacement = clean_input(replacement_kind);
        let changed_index = index % inputs.len();
        let mut changed = inputs.clone();
        changed[changed_index] = replacement.clone();
        let changed_statuses: Vec<CheckStatus> = changed
            .iter()
            .map(|input| item_status(input, strict))
            .collect();
        for index in 0..inputs.len() {
            if index == changed_index {
                prop_assert_eq!(
                    changed_statuses[index],
                    item_status(&replacement, strict)
                );
            } else {
                prop_assert_eq!(
                    item_status(&changed[index], strict),
                    item_status(&inputs[index], strict)
                );
            }
        }
        let expected = aggregate_status(changed_statuses.iter().copied());
        let expected_rank = changed_statuses
            .iter()
            .map(|status| status.rank())
            .max()
            .unwrap();
        prop_assert_eq!(expected.rank(), expected_rank);
        prop_assert_eq!(ci_status(&changed, strict), expected);
    }

    #[test]
    fn prop_ci_07_empty_body(strict in any::<bool>()) {
        let document = Document::parsed(Body::new(Vec::<u8>::new()), Vec::new(), true);
        prop_assert!(document.valid());
        prop_assert_eq!(file_status(&document, false), CheckStatus::Ok);
        prop_assert_eq!(file_status(&document, true), CheckStatus::Ok);
        prop_assert_eq!(
            ci_status(&[CheckInput::Readable(document)], strict),
            CheckStatus::Ok
        );
    }

    #[test]
    fn prop_ci_07_unresolved_pairwise(
        empty_body in any::<bool>(),
        unresolved_a in any::<bool>(),
        unresolved_b in any::<bool>(),
        summary_a in "[a-z]{0,8}",
        summary_b in "[a-z]{0,8}",
    ) {
        let (body, anchor) = if empty_body {
            (Body::new(Vec::<u8>::new()), Anchor::for_fragment(0, b""))
        } else {
            (
                Body::new(b"30".to_vec()),
                Anchor::for_fragment(2, b"30"),
            )
        };
        let baseline = Document::parsed(
            body.clone(),
            vec![
                DiscussionRecord::clean(
                    did(1),
                    oid(1),
                    anchor.clone(),
                    summary_a.as_bytes().to_vec(),
                    false,
                ),
                DiscussionRecord::clean(
                    did(2),
                    oid(2),
                    anchor.clone(),
                    summary_b.as_bytes().to_vec(),
                    false,
                ),
            ],
            true,
        );
        let toggled = Document::parsed(
            body,
            vec![
                DiscussionRecord::clean(
                    did(1),
                    oid(1),
                    anchor.clone(),
                    summary_a.as_bytes().to_vec(),
                    unresolved_a,
                ),
                DiscussionRecord::clean(
                    did(2),
                    oid(2),
                    anchor,
                    summary_b.as_bytes().to_vec(),
                    unresolved_b,
                ),
            ],
            true,
        );
        prop_assert!(baseline.valid());
        prop_assert!(toggled.valid());
        prop_assert!(!baseline.has_stale());
        prop_assert!(!toggled.has_stale());
        prop_assert_eq!(toggled.valid(), baseline.valid());
        let baseline_inputs = [CheckInput::Readable(baseline.clone())];
        let toggled_inputs = [CheckInput::Readable(toggled.clone())];
        for strict in [false, true] {
            prop_assert_eq!(file_status(&toggled, strict), file_status(&baseline, strict));
            prop_assert_eq!(file_status(&toggled, strict), CheckStatus::Ok);
            prop_assert_eq!(
                ci_status(&toggled_inputs, strict),
                ci_status(&baseline_inputs, strict)
            );
            prop_assert_eq!(ci_status(&toggled_inputs, strict), CheckStatus::Ok);
        }
    }
}

#[test]
fn id_uuid_v7_parse_display_validation_and_order() {
    let a = did(1);
    let b = did(2);
    assert_eq!(a.to_string(), "01900000-0000-7000-8000-000000000001");
    assert_eq!(DiscussionId::parse(&a.to_string()).unwrap(), a);
    assert_eq!(
        "01900000-0000-7000-8000-000000000001"
            .parse::<DiscussionId>()
            .unwrap(),
        a
    );
    assert!(a < b);
    assert_eq!(a.cmp(&b), std::cmp::Ordering::Less);
    assert_eq!(eid(3).to_string(), "01900000-0000-7000-8000-000000000003");
    assert!(oid(1) < oid(2));
    assert!(vid(1) < vid(2));

    let lettered = "01900000-0000-7000-8000-00000000000a";
    assert_eq!(DiscussionId::parse(lettered).unwrap().to_string(), lettered);
    let uppercase = lettered.to_uppercase();
    assert_eq!(
        DiscussionId::parse(&uppercase),
        Err(IdParseError::InvalidHex)
    );
    let compact = a.to_string().replace('-', "");
    assert_eq!(
        DiscussionId::parse(&compact),
        Err(IdParseError::InvalidLength)
    );
    let mut non_hyphen = a.to_string();
    non_hyphen.replace_range(8..9, ":");
    assert_eq!(
        DiscussionId::parse(&non_hyphen),
        Err(IdParseError::InvalidSeparator)
    );
    assert_eq!(
        DiscussionId::parse("01900000-0000-4000-8000-000000000001"),
        Err(IdParseError::NotVersion7)
    );
    assert_eq!(
        DiscussionId::parse("01900000-0000-7000-0000-000000000001"),
        Err(IdParseError::NotRfc4122Variant)
    );
    assert_eq!(
        DiscussionId::parse("01900000-0000-7000-c000-000000000001"),
        Err(IdParseError::NotRfc4122Variant)
    );

    let generated = DiscussionId::new_v7();
    let rendered = generated.to_string();
    assert_eq!(rendered.len(), 36);
    assert_eq!(&rendered[14..15], "7");
    assert_eq!(DiscussionId::parse(&rendered).unwrap(), generated);
}

#[test]
fn sel_01_utf8_boundary_guard() {
    let body = Body::new("é".as_bytes().to_vec());
    let zero = Anchor::for_fragment(2, b"");
    assert_eq!(zero.selected(&body).unwrap(), b"");
    let split = Anchor::new(2, 1, fragment_sha1(&[0xa9]));
    assert_eq!(
        split.selection_start(&body),
        Err(SelectionError::StartNotUtf8Boundary)
    );
    assert!(matches!(
        guarded_splice(&body, &split, b"x"),
        Err(SpliceError::Selection(SelectionError::StartNotUtf8Boundary))
    ));
}

#[test]
fn rev_02_resolution_reopen_and_other_thread() {
    let t1 = did(1);
    let t2 = did(2);
    let mut history = History::new();
    history
        .insert(SubmittedEvent::resolve(
            eid(1),
            ActorId::new("a"),
            Resolution::new(t1, BTreeSet::new()),
        ))
        .unwrap();
    assert_eq!(history.thread_status(t1), ThreadStatus::Resolved);

    let reply_id = eid(2);
    history
        .insert(SubmittedEvent::reply(
            reply_id,
            ActorId::new("b"),
            t1,
            "unseen",
        ))
        .unwrap();
    assert_eq!(history.thread_status(t1), ThreadStatus::Reopened);

    let mut seen = BTreeSet::new();
    seen.insert(reply_id);
    history
        .insert(SubmittedEvent::resolve(
            eid(3),
            ActorId::new("a"),
            Resolution::new(t1, seen),
        ))
        .unwrap();
    assert_eq!(history.thread_status(t1), ThreadStatus::Resolved);

    history
        .insert(SubmittedEvent::reply(
            eid(4),
            ActorId::new("c"),
            t2,
            "other thread",
        ))
        .unwrap();
    assert_eq!(history.thread_status(t1), ThreadStatus::Resolved);
    assert_eq!(history.thread_status(t2), ThreadStatus::Open);
}

#[test]
fn rev_03_supersession_is_not_rejection() {
    let anchor = Anchor::for_fragment(0, b"");
    let v60 = version(1, 0, 0, 0, anchor.clone(), b"60");
    let v45 = version(2, 0, 1, 0, anchor, b"45");
    let mut seen = BTreeSet::new();
    seen.insert(v45.clone());
    let history = History::from_events([
        SubmittedEvent::propose(eid(1), ActorId::new("alice"), v45.clone(), "45"),
        SubmittedEvent::propose(eid(2), ActorId::new("alice"), v60.clone(), "60"),
        accept_event(3, "bob", v60.clone(), seen),
    ])
    .unwrap();
    assert_eq!(history.proposal_verdict(&v45), ProposalVerdict::Pending);
    assert!(history.is_superseded(&v45));
    assert!(!history.is_rejected(&v45));
}

#[test]
fn rev_03_opposed_verdicts_are_explicit() {
    let anchor = Anchor::for_fragment(0, b"");
    let v = version(1, 0, 0, 0, anchor, b"60");
    let history = History::from_events([
        accept_event(1, "alice", v.clone(), BTreeSet::new()),
        SubmittedEvent::decide(
            eid(2),
            ActorId::new("bob"),
            v.clone(),
            DecisionKind::Reject,
            BTreeSet::new(),
        ),
    ])
    .unwrap();
    let mut kinds = BTreeSet::new();
    kinds.insert(DecisionKind::Accept);
    kinds.insert(DecisionKind::Reject);
    assert_eq!(
        history.proposal_verdict(&v),
        ProposalVerdict::Opposed(kinds)
    );
    assert!(
        history
            .find_opposed_verdict_in_occurrence(v.occurrence)
            .is_some()
    );
}

#[test]
fn rev_05_conflict_and_consistent_merge() {
    let body = Body::new(b"30".to_vec());
    let anchor = Anchor::for_fragment(2, b"30");
    let record = DiscussionRecord::clean(
        did(1),
        oid(5),
        anchor.clone(),
        b"discussion".to_vec(),
        false,
    );
    let state = State::new(Revision::ZERO, Document::parsed(body, vec![record], true));
    let v60 = version(1, 1, 0, 5, anchor.clone(), b"60");
    let v45 = version(2, 1, 0, 5, anchor.clone(), b"45");
    let left =
        History::from_events([accept_event(1, "alice", v60.clone(), BTreeSet::new())]).unwrap();
    let right =
        History::from_events([accept_event(2, "bob", v45.clone(), BTreeSet::new())]).unwrap();
    let base = CommonBase::new(Revision::ZERO, History::new());
    let merged = merge_from_common_base(&base, &left, &right)
        .unwrap()
        .history;
    let conflict = merged.conflict(v60.occurrence).unwrap();
    assert_eq!(conflict.effects.len(), 2);
    assert!(merged.sole_applicable_effect(v60.occurrence).is_none());
    assert!(matches!(
        state.apply_accepted_effect(Revision::ZERO, &merged, did(1)),
        Err(DomainError::Refused(RefusalReason::Conflict { .. }))
    ));

    let same_left =
        History::from_events([accept_event(10, "alice", v60.clone(), BTreeSet::new())]).unwrap();
    let same_right =
        History::from_events([accept_event(20, "bob", v60.clone(), BTreeSet::new())]).unwrap();
    let merged_same = merge_from_common_base(&base, &same_left, &same_right)
        .unwrap()
        .history;
    assert!(merged_same.conflict(v60.occurrence).is_none());
    assert_eq!(
        merged_same.sole_applicable_effect(v60.occurrence),
        Some(v60.effect.clone())
    );
    let applied = state
        .apply_accepted_effect(Revision::ZERO, &merged_same, did(1))
        .unwrap();
    assert_eq!(applied.revision, Revision::new(1));
    assert_eq!(applied.doc.body().unwrap().as_bytes(), b"60");
    let reapplied = applied
        .apply_accepted_effect(applied.revision, &merged_same, did(1))
        .unwrap();
    assert_eq!(reapplied.revision, applied.revision);
}

#[test]
fn unsettled_and_refusal_boundaries() {
    let body = Body::new(b"abcdef".to_vec());
    let anchor_a = Anchor::for_fragment(6, b"ef");
    let anchor_b = Anchor::for_fragment(5, b"cde");
    let record_a = DiscussionRecord::clean(did(1), oid(1), anchor_a.clone(), b"a".to_vec(), false);
    let record_b = DiscussionRecord::clean(did(2), oid(2), anchor_b.clone(), b"b".to_vec(), false);
    let state = State::new(
        Revision::ZERO,
        Document::parsed(body.clone(), vec![record_a, record_b], true),
    );
    let v_anchor = Anchor::for_fragment(0, b"");
    let v = version(1, 1, 0, 1, anchor_a, b"XY");
    let history = History::from_events([accept_event(1, "alice", v, BTreeSet::new())]).unwrap();
    assert!(matches!(
        state.apply_accepted_effect(Revision::ZERO, &history, did(1)),
        Err(DomainError::Unsettled(
            UnsettledPolicy::PartialOverlapApplication
        ))
    ));
    assert!(matches!(
        state.publication_cleanup(),
        Err(DomainError::Unsettled(UnsettledPolicy::CleanupVersusReply))
    ));
    assert!(matches!(
        state.explicit_recovery(),
        Err(DomainError::Unsettled(UnsettledPolicy::RecoveryPolicy))
    ));
    assert!(matches!(
        merge_without_common_base(&hist(&v_anchor), &History::new()),
        Err(UnsettledPolicy::MissingCommonBaseProvenance)
    ));
    assert!(matches!(
        state.commit(Revision::new(7)),
        Err(DomainError::Refused(RefusalReason::StaleRevision { .. }))
    ));
}

fn hist(anchor: &Anchor) -> History {
    let v = version(1, 1, 0, 1, anchor.clone(), b"x");
    History::from_events([accept_event(1, "alice", v, BTreeSet::new())]).unwrap()
}

#[test]
fn draft_is_mutable_until_submit_and_event_is_idempotent() {
    let anchor = Anchor::for_fragment(0, b"");
    let mut draft = ProposalDraft::new(
        ActorId::new("alice"),
        did(1),
        Revision::ZERO,
        oid(1),
        anchor.clone(),
        Effect::new(b"old".to_vec()),
        "first",
    );
    draft.edit_effect(Effect::new(b"new".to_vec()));
    draft.edit_reason("updated");
    let event = draft.submit(eid(1), vid(9));
    match event.action() {
        ReviewAction::Propose { version, reason } => {
            assert_eq!(version.effect.as_bytes(), b"new");
            assert_eq!(version.id, vid(9));
            assert_eq!(reason, "updated");
        }
        _ => panic!("expected proposal"),
    }
    let mut history = History::new();
    history.insert(event.clone()).unwrap();
    history.insert(event).unwrap();
    let conflict = SubmittedEvent::reply(eid(1), ActorId::new("bob"), did(1), "different payload");
    assert!(matches!(
        history.insert(conflict),
        Err(HistoryError::EventIdCollision { .. })
    ));
}

#[test]
fn add_thread_and_apply_shift_later_anchor() {
    let body = Body::new(b"abcdef".to_vec());
    let anchor_a = Anchor::for_fragment(4, b"cd");
    let anchor_b = Anchor::for_fragment(6, b"ef");
    let record_a = DiscussionRecord::clean(did(1), oid(1), anchor_a, b"first".to_vec(), false);
    let record_b =
        DiscussionRecord::clean(did(2), oid(2), anchor_b.clone(), b"second".to_vec(), false);
    let state = State::new(
        Revision::ZERO,
        Document::parsed(body.clone(), vec![record_a], true),
    );

    let added = state.add_record(Revision::ZERO, record_b.clone()).unwrap();
    assert_eq!(added.revision, Revision::new(1));
    assert_eq!(added.doc.records().unwrap().len(), 2);
    assert!(matches!(
        added.add_record(added.revision, record_b.clone()),
        Err(DomainError::Refused(
            RefusalReason::DuplicateDiscussion { .. }
        ))
    ));

    let target_anchor = added.doc.records().unwrap()[0].anchor.clone();
    let v = version(1, 1, 0, 1, target_anchor, b"XYZ");
    let history = History::from_events([accept_event(1, "alice", v, BTreeSet::new())]).unwrap();
    let applied = added
        .apply_accepted_effect(added.revision, &history, did(1))
        .unwrap();
    assert_eq!(applied.doc.body().unwrap().as_bytes(), b"abXYZef");
    let records = applied.doc.records().unwrap();
    assert!(records[0].is_synced(applied.doc.body().unwrap()));
    assert_eq!(records[1].leaves, record_b.leaves);
    assert_eq!(records[1].root, record_b.root);
    assert!(records[1].is_synced(applied.doc.body().unwrap()));
    assert_ne!(
        records[1].anchor.marker_endpoint,
        record_b.anchor.marker_endpoint
    );
    assert!(applied.doc.valid());
}

// DOC-01: endpoint is excluded from leaves; external insertion moves marker only.
proptest! {
    #[test]
    fn prop_doc_01_external_insertion_before_selection(
        prefix in "[a-z]{0,6}",
        inserted in "[a-z]{0,6}",
        fragment in "[a-z]{0,8}",
        suffix in "[a-z]{0,6}",
        summary in "[a-z]{0,8}",
        events in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..6), 0..5),
    ) {
        let body = Body::new(format!("{prefix}{fragment}{suffix}").into_bytes());
        let endpoint = prefix.len() + fragment.len();
        let anchor = Anchor::for_fragment(endpoint, fragment.as_bytes());
        let record = DiscussionRecord::clean_with_events(
            did(1),
            oid(1),
            anchor.clone(),
            summary.as_bytes(),
            &events,
            false,
        );
        prop_assert_eq!(record.leaves.len(), events.len() + 4);
        prop_assert_eq!(
            &record.leaves[0],
            &schema_leaf(TEFF_REVIEW_SCHEMA_VERSION)
        );
        prop_assert_eq!(&record.leaves[1], &discussion_id_leaf(did(1)));
        prop_assert_eq!(&record.leaves[2], &summary_leaf(summary.as_bytes()));
        prop_assert_eq!(&record.leaves[3], &anchor_leaf(oid(1), &anchor));
        for (index, event) in events.iter().enumerate() {
            prop_assert_eq!(&record.leaves[index + 4], &event_leaf(event));
        }
        prop_assert!(record.is_intact());
        prop_assert!(record.is_synced(&body));

        let inserted_body =
            Body::new(format!("{prefix}{inserted}{fragment}{suffix}").into_bytes());
        let mut moved = record.clone();
        moved.anchor.marker_endpoint = endpoint + inserted.len();
        prop_assert_eq!(&moved.leaves, &record.leaves);
        prop_assert_eq!(moved.root, record.root);
        prop_assert_eq!(
            anchor_leaf(oid(1), &moved.anchor),
            anchor_leaf(oid(1), &record.anchor)
        );
        prop_assert!(moved.is_intact());
        prop_assert!(moved.is_synced(&inserted_body));
        prop_assert_eq!(moved.health(&inserted_body), RecordHealth::Clean);
        let doc = Document::parsed(inserted_body, vec![moved], true);
        prop_assert_eq!(file_status(&doc, true), CheckStatus::Ok);
    }
}

// DOC-01: odd/even leaf counts verify, and changing any leaf changes the root.
proptest! {
    #[test]
    fn prop_doc_01_merkle_leaves_and_root_changes(
        summary in prop::collection::vec(any::<u8>(), 0..8),
        events in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..6), 0..7),
        index in any::<usize>(),
    ) {
        let anchor = Anchor::for_fragment(0, b"");
        let record = DiscussionRecord::clean_with_events(
            did(1),
            oid(1),
            anchor,
            &summary,
            &events,
            false,
        );
        prop_assert_eq!(record.leaves.len(), events.len() + 4);
        let refs: Vec<&[u8]> = record.leaves.iter().map(Vec::as_slice).collect();
        prop_assert_eq!(record.root, discussion_root(&refs));
        prop_assert!(verify_discussion_root(&refs, record.root));
        prop_assert!(record.is_intact());

        let leaf_index = index % record.leaves.len();
        let mut changed_leaves = record.leaves.clone();
        changed_leaves[leaf_index][0] ^= 0x01;
        prop_assert_ne!(&changed_leaves, &record.leaves);
        let changed_refs: Vec<&[u8]> = changed_leaves.iter().map(Vec::as_slice).collect();
        let changed_root = discussion_root(&changed_refs);
        prop_assert_ne!(changed_root, record.root);
        prop_assert!(!verify_discussion_root(&changed_refs, record.root));

        let mut changed_record = record.clone();
        changed_record.leaves = changed_leaves;
        prop_assert!(!changed_record.is_intact());
    }
}

#[test]
fn odd_and_even_leaf_counts_verify() {
    let anchor = Anchor::for_fragment(0, b"");
    for event_count in 0..=6usize {
        let events: Vec<Vec<u8>> = (0..event_count).map(|index| vec![index as u8]).collect();
        let record = DiscussionRecord::clean_with_events(
            did(1),
            oid(1),
            anchor.clone(),
            b"summary",
            &events,
            false,
        );
        assert_eq!(record.leaves.len(), event_count + 4);
        let refs: Vec<&[u8]> = record.leaves.iter().map(Vec::as_slice).collect();
        assert_eq!(record.root, discussion_root(&refs));
        assert!(verify_discussion_root(&refs, record.root));
        assert!(record.is_intact());
    }
}

// DOC-01: schema, discussion, summary, anchor, and events are all root-bound.
proptest! {
    #[test]
    fn prop_doc_01_all_bound_components_affect_root(
        summary in prop::collection::vec(any::<u8>(), 0..8),
        events in prop::collection::vec(prop::collection::vec(any::<u8>(), 1..6), 1..4),
    ) {
        let id = did(1);
        let occurrence = oid(1);
        let anchor = Anchor::for_fragment(5, b"allow");
        let base_leaves = canonical_discussion_leaves(
            id,
            occurrence,
            &summary,
            &anchor,
            &events,
        );
        let base_root = root_of(&base_leaves);
        let record = DiscussionRecord::clean_with_events(
            id,
            occurrence,
            anchor.clone(),
            &summary,
            &events,
            false,
        );
        prop_assert_eq!(record.root, base_root);
        prop_assert!(record.is_intact());

        let id_changed = canonical_discussion_leaves(
            did(2),
            occurrence,
            &summary,
            &anchor,
            &events,
        );
        prop_assert_ne!(root_of(&id_changed), base_root);

        let occurrence_changed = canonical_discussion_leaves(
            id,
            oid(2),
            &summary,
            &anchor,
            &events,
        );
        prop_assert_ne!(root_of(&occurrence_changed), base_root);

        let mut schema_changed = base_leaves.clone();
        schema_changed[0] = schema_leaf(TEFF_REVIEW_SCHEMA_VERSION + 1);
        prop_assert_ne!(root_of(&schema_changed), base_root);

        let mut changed_summary = summary.clone();
        if let Some(first) = changed_summary.first_mut() {
            *first ^= 0x01;
        } else {
            changed_summary.push(0);
        }
        let summary_changed = canonical_discussion_leaves(
            id,
            occurrence,
            &changed_summary,
            &anchor,
            &events,
        );
        prop_assert_ne!(root_of(&summary_changed), base_root);

        let anchor_length_changed =
            Anchor::new(anchor.marker_endpoint, anchor.byte_length + 1, anchor.expected_sha1);
        let length_leaves = canonical_discussion_leaves(
            id,
            occurrence,
            &summary,
            &anchor_length_changed,
            &events,
        );
        prop_assert_ne!(root_of(&length_leaves), base_root);

        let mut digest_bytes = *anchor.expected_sha1.as_bytes();
        digest_bytes[0] ^= 0x01;
        let anchor_digest_changed = Anchor::new(
            anchor.marker_endpoint,
            anchor.byte_length,
            Sha1Digest::from_bytes(digest_bytes),
        );
        let digest_leaves = canonical_discussion_leaves(
            id,
            occurrence,
            &summary,
            &anchor_digest_changed,
            &events,
        );
        prop_assert_ne!(root_of(&digest_leaves), base_root);

        let mut changed_events = events.clone();
        changed_events[0][0] ^= 0x01;
        let event_leaves = canonical_discussion_leaves(
            id,
            occurrence,
            &summary,
            &anchor,
            &changed_events,
        );
        prop_assert_ne!(root_of(&event_leaves), base_root);

        let mut changed_id_record = record.clone();
        changed_id_record.id = did(2);
        prop_assert!(!changed_id_record.is_intact());
        let mut changed_occurrence_record = record.clone();
        changed_occurrence_record.occurrence = oid(2);
        prop_assert!(!changed_occurrence_record.is_intact());
        let mut changed_anchor_record = record.clone();
        changed_anchor_record.anchor.byte_length += 1;
        prop_assert!(!changed_anchor_record.is_intact());
    }
}

#[test]
fn marker_move_between_identical_fragments_is_undetectable() {
    let body = Body::new(b"allow or allow".to_vec());
    let first = Anchor::for_fragment(5, b"allow");
    let second = Anchor::for_fragment(14, b"allow");
    assert_eq!(first.byte_length, second.byte_length);
    assert_eq!(first.expected_sha1, second.expected_sha1);
    assert_eq!(first.selected(&body).unwrap(), b"allow");
    assert_eq!(second.selected(&body).unwrap(), b"allow");

    let first_record = DiscussionRecord::clean(did(1), oid(1), first, b"summary".to_vec(), false);
    let mut second_record = first_record.clone();
    second_record.anchor = second;
    assert_eq!(first_record.leaves, second_record.leaves);
    assert_eq!(first_record.root, second_record.root);
    assert!(first_record.is_intact() && second_record.is_intact());
    assert!(first_record.is_synced(&body) && second_record.is_synced(&body));

    let first_doc = Document::parsed(body.clone(), vec![first_record], true);
    let second_doc = Document::parsed(body, vec![second_record], true);
    assert_eq!(
        first_doc.validation_report().outcome(),
        ValidationOutcome::Clean
    );
    assert_eq!(
        second_doc.validation_report().outcome(),
        ValidationOutcome::Clean
    );
    assert_eq!(file_status(&first_doc, true), CheckStatus::Ok);
    assert_eq!(file_status(&second_doc, true), CheckStatus::Ok);
}

#[test]
fn apply_shifts_corrupt_and_desync_followers_preserving_roots() {
    let body = Body::new(b"abcdef".to_vec());
    let anchor_a = Anchor::for_fragment(4, b"cd");
    let anchor_b = Anchor::for_fragment(6, b"ef");
    let anchor_c = Anchor::new(6, 2, fragment_sha1(b"xx"));
    let record_a =
        DiscussionRecord::clean(did(1), oid(1), anchor_a.clone(), b"target".to_vec(), false);
    let mut corrupt_b =
        DiscussionRecord::clean(did(2), oid(2), anchor_b.clone(), b"corrupt".to_vec(), false);
    corrupt_b.well_formed = false;
    let desync_c = DiscussionRecord::clean(did(3), oid(3), anchor_c, b"desync".to_vec(), false);
    let state = State::new(
        Revision::ZERO,
        Document::parsed(
            body.clone(),
            vec![record_a, corrupt_b.clone(), desync_c.clone()],
            true,
        ),
    );
    assert_eq!(corrupt_b.health(&body), RecordHealth::Corrupt);
    assert_eq!(desync_c.health(&body), RecordHealth::Desynchronized);

    let v = version(1, 1, 0, 1, anchor_a, b"XYZ");
    let history = History::from_events([accept_event(1, "alice", v, BTreeSet::new())]).unwrap();
    let applied = state
        .apply_accepted_effect(Revision::ZERO, &history, did(1))
        .unwrap();
    let body = applied.doc.body().unwrap();
    let records = applied.doc.records().unwrap();
    assert_eq!(records[1].anchor.marker_endpoint, 7);
    assert_eq!(records[1].leaves, corrupt_b.leaves);
    assert_eq!(records[1].root, corrupt_b.root);
    assert_eq!(records[1].health(body), RecordHealth::Corrupt);
    assert_eq!(records[2].anchor.marker_endpoint, 7);
    assert_eq!(records[2].leaves, desync_c.leaves);
    assert_eq!(records[2].root, desync_c.root);
    assert_eq!(records[2].health(body), RecordHealth::Desynchronized);
}

#[test]
fn ci_clean_and_open_reviews_pass_both_modes() {
    let plain = Document::parsed(Body::new(b"plain".to_vec()), Vec::new(), true);
    let anchor = Anchor::for_fragment(2, b"30");
    let open_record = DiscussionRecord::clean(did(1), oid(1), anchor, b"payload".to_vec(), true);
    let open = Document::parsed(Body::new(b"30".to_vec()), vec![open_record], true);
    for document in [&plain, &open] {
        assert_eq!(file_status(document, false), CheckStatus::Ok);
        assert_eq!(file_status(document, true), CheckStatus::Ok);
    }
    assert_eq!(ci_status(&[], false), CheckStatus::Unreadable);
    assert_eq!(
        ci_status(
            &[
                CheckInput::Readable(plain),
                CheckInput::Unreadable,
                CheckInput::Readable(open),
            ],
            false
        ),
        CheckStatus::Unreadable
    );
}
