use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::Path;

use teff_core::{
    Anchor, DecisionKind, DiscussionId, DiscussionRecord, Document as CoreDocument, Effect,
    EventId, History, OccurrenceId, ProposalVerdict, ProposalVersion, Resolution, Revision,
    Sha1Digest, State as CoreState, SubmittedEvent, ThreadStatus, ValidationOutcome, VersionId,
};
use teff_format::{
    DiagnosticKind, Discussion as FormatDiscussion, Document as FormatDocument, EventElement,
    METADATA_CLOSE, METADATA_OPEN, METADATA_SUMMARY_LINE, ParsedDiscussion,
    RecordHealth as FormatHealth, TargetStatus, definition_header, marker_token,
};

use crate::error::ServiceError;
use crate::types::{
    AddCommentRequest, AddSuggestionRequest, AnchorView, ApplyAcceptedRequest, AttributeView,
    BodyEdit, ConflictEffectView, ConflictView, DecideRequest, DecisionChoice, DiagnosticView,
    DirectEditRequest, DiscussionSummaryView, DiscussionView, DocumentView, EventView,
    ProposalVersionView, ProposalView, QuarantineSpanView, QuarantineView, ReattachRequest,
    ReopenRequest, ReplyRequest, ResolveRequest, ReviewRequest, ReviewStep, SpanView,
    SuggestRequest,
};

const UNKNOWN_ACTOR: &str = "unknown";
const FALLBACK_OCCURRENCE: &str = "0190a5e0-0000-7000-8000-000000000000";

pub(crate) struct LoadedDocument {
    raw: Vec<u8>,
    format: FormatDocument,
    state: CoreState,
    history: History,
}

impl LoadedDocument {
    pub(crate) fn load(raw: Vec<u8>) -> Result<Self, ServiceError> {
        let format = FormatDocument::parse(&raw);
        let history = map_history(&format);
        let state = build_state(&raw, &format, &history);
        Ok(Self {
            raw,
            format,
            state,
            history,
        })
    }

    pub(crate) fn raw(&self) -> &[u8] {
        &self.raw
    }

    pub(crate) fn into_raw(self) -> Vec<u8> {
        self.raw
    }

    pub(crate) fn core_document(&self) -> &CoreDocument {
        &self.state.doc
    }

    /// Commit-permitted check: valid content and not ambiguous. Valid
    /// desynchronization and unresolved reviews remain publishable.
    pub(crate) fn ensure_valid_for_commit(&self, path: &str) -> Result<(), ServiceError> {
        if !self.state.doc.valid() || self.is_ambiguous() {
            return Err(ServiceError::Validation(format!(
                "document {path} is not valid for commit"
            )));
        }
        Ok(())
    }

    pub(crate) fn quarantine_view(&self) -> QuarantineView {
        let core_quarantine = self.state.quarantine();
        QuarantineView {
            affected_discussions: core_quarantine
                .affected_discussions
                .iter()
                .map(ToString::to_string)
                .collect(),
            commit_blocked: core_quarantine.commit_blocked || !self.state.doc.valid(),
            ordinary_writes_disabled: core_quarantine.ordinary_writes_disabled,
            preserved_raw_document: core_quarantine.preserved_raw_document.is_some(),
            spans: self
                .format
                .quarantine()
                .iter()
                .map(|region| QuarantineSpanView {
                    span: SpanView {
                        start: region.span.start,
                        end: region.span.end,
                    },
                    kind: format!("{:?}", region.kind),
                })
                .collect(),
        }
    }

    pub(crate) fn is_ambiguous(&self) -> bool {
        matches!(self.state.doc, CoreDocument::Ambiguous { .. })
    }

    pub(crate) fn diagnostics_with_stale(&self) -> Vec<DiagnosticView> {
        let mut views = self.format_diagnostics();
        for pd in self.format.discussions() {
            if pd.root_valid && pd.target_status == TargetStatus::StaleTarget {
                views.push(DiagnosticView {
                    kind: "DesynchronizedTarget".to_owned(),
                    severity: "warning".to_owned(),
                    span: Some(SpanView {
                        start: pd.definition_span.start,
                        end: pd.definition_span.end,
                    }),
                    discussion_id: Some(pd.id.clone()),
                    message: "selection differs from the expected fragment digest".to_owned(),
                });
            }
        }
        views
    }

    pub(crate) fn format_diagnostics(&self) -> Vec<DiagnosticView> {
        self.format
            .diagnostics()
            .iter()
            .map(|diagnostic| DiagnosticView {
                kind: format!("{:?}", diagnostic.kind),
                severity: "error".to_owned(),
                span: Some(SpanView {
                    start: diagnostic.span.start,
                    end: diagnostic.span.end,
                }),
                discussion_id: diagnostic.discussion_id.clone(),
                message: diagnostic.message.clone(),
            })
            .collect()
    }

    pub(crate) fn discussion_summaries(&self) -> Vec<DiscussionSummaryView> {
        self.state
            .doc
            .records()
            .unwrap_or(&[])
            .iter()
            .map(|record| {
                let id = record.id.to_string();
                let health = match record
                    .health(self.state.doc.body().unwrap_or(&teff_core::Body::default()))
                {
                    teff_core::RecordHealth::Clean => "clean",
                    teff_core::RecordHealth::Desynchronized => "desync",
                    teff_core::RecordHealth::Corrupt => "bad",
                };
                let thread_status = self.history.thread_status(record.id);
                DiscussionSummaryView {
                    id: id.clone(),
                    occurrence: record.occurrence.to_string(),
                    health: health.to_owned(),
                    synced: record
                        .is_synced(self.state.doc.body().unwrap_or(&teff_core::Body::default())),
                    root_valid: record.is_intact(),
                    thread_status: thread_status_str(thread_status).to_owned(),
                    unresolved: thread_status != ThreadStatus::Resolved,
                }
            })
            .collect()
    }

    pub(crate) fn view(&self, path: &Path) -> DocumentView {
        let content_token = crate::types::ContentToken::from_bytes(&self.raw);
        let body = self.format.body();
        let public_markdown = self.format.public_markdown();
        let report = self.state.validation_report();
        let outcome = match report.outcome() {
            ValidationOutcome::Clean => "clean",
            ValidationOutcome::Desynchronized { .. } => "desynchronized",
            ValidationOutcome::Invalid { .. } => "invalid",
        };
        let quarantine = self.quarantine_view();
        let structure_ok = match &self.state.doc {
            CoreDocument::Parsed { structure_ok, .. } => *structure_ok,
            CoreDocument::Ambiguous { .. } => false,
        };
        let ambiguous = self.is_ambiguous();
        let discussions = self.discussion_views();
        let conflicts = self.conflict_views();
        DocumentView {
            path: path.display().to_string(),
            content_token,
            revision: self.state.revision.value(),
            raw_bytes: self.raw.len(),
            body: String::from_utf8_lossy(body).into_owned(),
            public_markdown: String::from_utf8_lossy(&public_markdown).into_owned(),
            valid: self.state.doc.valid(),
            has_stale: self.state.doc.has_stale(),
            ambiguous,
            structure_ok,
            outcome: outcome.to_owned(),
            quarantine,
            diagnostics: self.format_diagnostics(),
            discussions,
            conflicts,
        }
    }

    fn discussion_views(&self) -> Vec<DiscussionView> {
        let body = self.state.doc.body().cloned().unwrap_or_default();
        let records = self.state.doc.records().unwrap_or(&[]);
        let mut proposals = self
            .history
            .proposed_versions()
            .into_iter()
            .collect::<Vec<_>>();
        proposals.sort();
        records
            .iter()
            .map(|record| {
                let id = record.id.to_string();
                let parsed = self.format.discussion(&id);
                let thread_status = self.history.thread_status(record.id);
                let events = parsed.map(|pd| self.event_views(pd)).unwrap_or_default();
                let proposal_views = proposals
                    .iter()
                    .filter(|version| version.thread == record.id)
                    .map(|version| self.proposal_view(version))
                    .collect();
                let conflict = self.history.conflict(record.occurrence).map(conflict_view);
                let anchor = format_anchor_view(&record.anchor);
                let (
                    actual_sha1,
                    synced,
                    health,
                    root,
                    computed_root,
                    marker_span,
                    definition_span,
                    opaque_quarantined,
                ) = if let Some(pd) = parsed {
                    let health = match pd.health() {
                        FormatHealth::Clean => "clean",
                        FormatHealth::Desync => "desync",
                        FormatHealth::Bad => "bad",
                    };
                    (
                        pd.observed_sha1.map(|digest| digest.to_hex()),
                        record.is_synced(&body),
                        health,
                        Some(pd.stored_root.to_hex()),
                        Some(pd.computed_root.to_hex()),
                        Some(SpanView {
                            start: pd.marker_span.start,
                            end: pd.marker_span.end,
                        }),
                        Some(SpanView {
                            start: pd.definition_span.start,
                            end: pd.definition_span.end,
                        }),
                        !record.is_intact(),
                    )
                } else {
                    (
                        None,
                        record.is_synced(&body),
                        "bad",
                        None,
                        None,
                        None,
                        None,
                        true,
                    )
                };
                DiscussionView {
                    id: id.clone(),
                    occurrence: record.occurrence.to_string(),
                    summary: parsed.map(|pd| pd.summary.clone()).unwrap_or_default(),
                    anchor,
                    actual_sha1,
                    synced,
                    health: health.to_owned(),
                    root,
                    computed_root,
                    marker_span,
                    definition_span,
                    unresolved: thread_status != ThreadStatus::Resolved,
                    thread_status: thread_status_str(thread_status).to_owned(),
                    events,
                    proposals: proposal_views,
                    conflict,
                    opaque_quarantined,
                }
            })
            .collect()
    }

    fn event_views(&self, pd: &ParsedDiscussion) -> Vec<EventView> {
        let versions = self
            .history
            .proposed_versions()
            .into_iter()
            .map(|version| (version.id, version))
            .collect::<BTreeMap<VersionId, ProposalVersion>>();
        pd.events
            .iter()
            .map(|event| {
                let kind = attr(event, "kind").unwrap_or("event").to_owned();
                let version_id = match kind.as_str() {
                    "propose" => event
                        .proposal_fields()
                        .ok()
                        .flatten()
                        .and_then(|fields| VersionId::parse(&fields.version).ok()),
                    "decide" | "decision" => {
                        attr(event, "target_version").and_then(|value| VersionId::parse(value).ok())
                    }
                    _ => None,
                };
                let version = version_id.and_then(|id| versions.get(&id).cloned());
                let seen_replies = attr(event, "seen").map(split_csv).unwrap_or_default();
                let seen_versions = attr(event, "seen_versions")
                    .map(split_csv)
                    .unwrap_or_default();
                EventView {
                    id: event.id().unwrap_or("").to_owned(),
                    kind,
                    actor: attr(event, "actor").map(str::to_owned),
                    text: attr(event, "text")
                        .or_else(|| attr(event, "body"))
                        .map(str::to_owned),
                    reason: attr(event, "reason").map(str::to_owned),
                    version: version.as_ref().map(format_proposal_version_view),
                    decision: attr(event, "decision").map(str::to_owned),
                    seen_replies,
                    seen_versions,
                    attributes: event
                        .attributes
                        .iter()
                        .map(|(name, value)| AttributeView {
                            name: name.clone(),
                            value: value.clone(),
                        })
                        .collect(),
                }
            })
            .collect()
    }

    fn proposal_view(&self, version: &ProposalVersion) -> ProposalView {
        let verdict = match self.history.proposal_verdict(version) {
            ProposalVerdict::Pending => "pending",
            ProposalVerdict::Decided(DecisionKind::Accept) => "accepted",
            ProposalVerdict::Decided(DecisionKind::Reject) => "rejected",
            ProposalVerdict::Decided(DecisionKind::Withdraw) => "withdrawn",
            ProposalVerdict::Opposed(_) => "opposed",
        };
        ProposalView {
            version: format_proposal_version_view(version),
            verdict: verdict.to_owned(),
            superseded: self.history.is_superseded(version),
            rejected: self.history.is_rejected(version),
            accept_contributors: self
                .history
                .accepted_contributors(version.occurrence, &version.effect)
                .into_iter()
                .map(|actor| actor.to_string())
                .collect(),
        }
    }

    fn conflict_views(&self) -> Vec<ConflictView> {
        let mut occurrences = BTreeSet::new();
        for pd in self.format.discussions() {
            if let Ok(occurrence) = OccurrenceId::parse(&pd.occurrence) {
                occurrences.insert(occurrence);
            }
        }
        occurrences
            .into_iter()
            .filter_map(|occurrence| self.history.conflict(occurrence))
            .map(conflict_view)
            .collect()
    }

    pub(crate) fn prepare_add_comment(
        &self,
        request: &AddCommentRequest,
    ) -> Result<Vec<u8>, ServiceError> {
        if self.is_ambiguous() {
            return Err(ServiceError::Domain(teff_core::DomainError::Refused(
                teff_core::RefusalReason::AmbiguousDocument,
            )));
        }
        let full_body = self.format.body();
        let prefix_len = body_prefix_len(&self.format, &self.raw);
        let body = &full_body[..prefix_len];
        if request.start > request.end || request.end > body.len() {
            return Err(ServiceError::InvalidInput(
                "comment range is outside the body".to_owned(),
            ));
        }
        let body_obj = teff_core::Body::new(body.to_vec());
        if !body_obj.is_utf8_boundary(request.start) || !body_obj.is_utf8_boundary(request.end) {
            return Err(ServiceError::InvalidInput(
                "comment range must use UTF-8 boundaries".to_owned(),
            ));
        }
        self.ensure_body_range_not_quarantined(request.start, request.end)?;
        let id = DiscussionId::new_v7();
        let occurrence = OccurrenceId::new_v7();
        let event_id = EventId::new_v7();
        let anchor = Anchor::for_fragment(request.end, &body[request.start..request.end]);
        let event = make_event(
            event_id,
            "comment",
            vec![
                ("actor".to_owned(), request.actor.clone()),
                ("text".to_owned(), request.text.clone()),
            ],
        )?;
        let events = vec![event];
        let summary = summary_for_events(&events);
        let format_discussion = FormatDiscussion::new(
            id.to_string(),
            occurrence.to_string(),
            summary,
            anchor.clone(),
            events.clone(),
        )?;
        let core_record = record_from_discussion(&format_discussion, true)?;
        let validated = self.state.add_record(self.state.revision, core_record)?;
        let _ = validated;

        let mut markers = self
            .format
            .markers()
            .iter()
            .map(|marker| (marker.id.clone(), marker.body_offset))
            .collect::<Vec<_>>();
        markers.push((id.to_string(), request.end));
        let mut new_raw = self.rebuild_body_with_markers(body, &markers)?;
        self.ensure_raw_point_not_quarantined(marker_raw_offset(body, &markers, request.end))?;
        let block = definition_block(&format_discussion)?;
        new_raw = self.insert_definition(&new_raw, &id.to_string(), &block)?;
        self.validate_transition(&new_raw)?;
        Ok(new_raw)
    }

    pub(crate) fn prepare_reply(&self, request: &ReplyRequest) -> Result<Vec<u8>, ServiceError> {
        self.prepare_event_mutation(
            &request.discussion_id,
            "reply",
            vec![
                ("actor".to_owned(), request.actor.clone()),
                ("text".to_owned(), request.body.clone()),
            ],
            None,
            true,
        )
    }

    pub(crate) fn prepare_reopen(&self, request: &ReopenRequest) -> Result<Vec<u8>, ServiceError> {
        self.prepare_event_mutation(
            &request.discussion_id,
            "reply",
            vec![
                ("actor".to_owned(), request.actor.clone()),
                ("text".to_owned(), request.body.clone()),
            ],
            None,
            true,
        )
    }

    pub(crate) fn prepare_resolve(
        &self,
        request: &ResolveRequest,
    ) -> Result<Vec<u8>, ServiceError> {
        let discussion_id = parse_discussion_id(&request.discussion_id)?;
        let seen = self
            .history
            .replies_for(discussion_id)
            .into_iter()
            .map(|id| id.to_string())
            .collect::<Vec<_>>();
        self.prepare_event_mutation(
            &request.discussion_id,
            "resolve",
            vec![
                ("actor".to_owned(), request.actor.clone()),
                ("seen".to_owned(), seen.join(",")),
            ],
            None,
            true,
        )
    }

    pub(crate) fn prepare_suggest(
        &self,
        request: &SuggestRequest,
    ) -> Result<Vec<u8>, ServiceError> {
        self.ensure_not_ambiguous()?;
        let discussion_id = parse_discussion_id(&request.discussion_id)?;
        let pd = self.require_parsed_discussion(&request.discussion_id)?;
        let record = self
            .state
            .doc
            .records()
            .and_then(|records| records.iter().find(|record| record.id == discussion_id))
            .ok_or_else(|| ServiceError::InvalidInput("discussion not found".to_owned()))?;
        if !record.is_intact() {
            return Err(ServiceError::Domain(teff_core::DomainError::Refused(
                teff_core::RefusalReason::CorruptTarget {
                    discussion: discussion_id,
                },
            )));
        }
        let body = self.state.doc.body().cloned().unwrap_or_default();
        if !record.is_synced(&body) {
            return Err(ServiceError::Domain(teff_core::DomainError::Refused(
                teff_core::RefusalReason::DesynchronizedTarget {
                    discussion: discussion_id,
                },
            )));
        }
        let version_id = VersionId::new_v7();
        let event_id = EventId::new_v7();
        let version = ProposalVersion {
            id: version_id,
            thread: discussion_id,
            revision: self.state.revision,
            occurrence: record.occurrence,
            anchor: Anchor::new(0, record.anchor.byte_length, record.anchor.expected_sha1),
            effect: Effect::new(request.replacement.as_bytes().to_vec()),
        };
        let mut attrs = vec![
            ("id".to_owned(), event_id.to_string()),
            ("kind".to_owned(), "propose".to_owned()),
            ("version".to_owned(), version_id.to_string()),
            (
                "revision".to_owned(),
                self.state.revision.value().to_string(),
            ),
            ("bytes".to_owned(), record.anchor.byte_length.to_string()),
            ("sha1".to_owned(), record.anchor.expected_sha1.to_hex()),
            ("replacement".to_owned(), request.replacement.clone()),
            ("occurrence".to_owned(), record.occurrence.to_string()),
            ("actor".to_owned(), request.actor.clone()),
        ];
        if !request.reason.is_empty() {
            attrs.push(("reason".to_owned(), request.reason.clone()));
        }
        let event = EventElement::new("teff-event", attrs)?;
        let core_event = SubmittedEvent::propose(
            event_id,
            teff_core::ActorId::new(request.actor.clone()),
            version,
            request.reason.clone(),
        );
        let events = append_event(&pd.events, event.clone());
        let summary = summary_for_events(&events);
        let format_discussion = FormatDiscussion::new(
            pd.id.clone(),
            pd.occurrence.clone(),
            summary,
            record.anchor.clone(),
            events,
        )?;
        let mut new_history = self.history.clone();
        new_history.insert(core_event)?;
        let core_record = record_from_discussion(
            &format_discussion,
            new_history.thread_status(discussion_id) != ThreadStatus::Resolved,
        )?;
        let _ = self.state.edit_record(self.state.revision, core_record)?;
        self.splice_definition(&pd.definition_span, &format_discussion)
    }

    pub(crate) fn prepare_add_suggestion(
        &self,
        request: &AddSuggestionRequest,
    ) -> Result<Vec<u8>, ServiceError> {
        self.ensure_not_ambiguous()?;
        let full_body = self.format.body();
        let prefix_len = body_prefix_len(&self.format, &self.raw);
        let body = &full_body[..prefix_len];
        if request.start > request.end || request.end > body.len() {
            return Err(ServiceError::InvalidInput(
                "suggestion range is outside the body".to_owned(),
            ));
        }
        let body_obj = teff_core::Body::new(body.to_vec());
        if !body_obj.is_utf8_boundary(request.start) || !body_obj.is_utf8_boundary(request.end) {
            return Err(ServiceError::InvalidInput(
                "suggestion range must use UTF-8 boundaries".to_owned(),
            ));
        }
        self.ensure_body_range_not_quarantined(request.start, request.end)?;
        let id = DiscussionId::new_v7();
        let occurrence = OccurrenceId::new_v7();
        let anchor = Anchor::for_fragment(request.end, &body[request.start..request.end]);
        let version_id = VersionId::new_v7();
        let mut events = Vec::new();
        if let Some(comment) = &request.comment {
            events.push(make_event(
                EventId::new_v7(),
                "comment",
                vec![
                    ("actor".to_owned(), request.actor.clone()),
                    ("text".to_owned(), comment.clone()),
                ],
            )?);
        }
        let mut proposal_attrs = vec![
            ("version".to_owned(), version_id.to_string()),
            (
                "revision".to_owned(),
                self.state.revision.value().to_string(),
            ),
            ("bytes".to_owned(), anchor.byte_length.to_string()),
            ("sha1".to_owned(), anchor.expected_sha1.to_hex()),
            ("replacement".to_owned(), request.replacement.clone()),
            ("occurrence".to_owned(), occurrence.to_string()),
            ("actor".to_owned(), request.actor.clone()),
        ];
        if !request.reason.is_empty() {
            proposal_attrs.push(("reason".to_owned(), request.reason.clone()));
        }
        events.push(make_event(EventId::new_v7(), "propose", proposal_attrs)?);
        let summary = summary_for_events(&events);
        let format_discussion = FormatDiscussion::new(
            id.to_string(),
            occurrence.to_string(),
            summary,
            anchor.clone(),
            events,
        )?;
        let core_record = record_from_discussion(&format_discussion, true)?;
        let _ = self.state.add_record(self.state.revision, core_record)?;

        let mut markers = self
            .format
            .markers()
            .iter()
            .map(|marker| (marker.id.clone(), marker.body_offset))
            .collect::<Vec<_>>();
        markers.push((id.to_string(), request.end));
        let mut new_raw = self.rebuild_body_with_markers(body, &markers)?;
        self.ensure_raw_point_not_quarantined(marker_raw_offset(body, &markers, request.end))?;
        let block = definition_block(&format_discussion)?;
        new_raw = self.insert_definition(&new_raw, &id.to_string(), &block)?;
        self.validate_transition(&new_raw)?;
        Ok(new_raw)
    }

    pub(crate) fn prepare_reattach(
        &self,
        request: &ReattachRequest,
    ) -> Result<Vec<u8>, ServiceError> {
        self.ensure_not_ambiguous()?;
        if request.actor.trim().is_empty() || request.reason.trim().is_empty() {
            return Err(ServiceError::InvalidInput(
                "reattach requires an explicit actor and reason".to_owned(),
            ));
        }
        let id = parse_discussion_id(&request.discussion_id)?;
        let pd = self.require_parsed_discussion(&request.discussion_id)?;
        let record = self
            .state
            .doc
            .records()
            .and_then(|records| records.iter().find(|record| record.id == id))
            .ok_or_else(|| ServiceError::InvalidInput("discussion not found".to_owned()))?;
        if !record.is_intact() {
            return Err(ServiceError::Domain(teff_core::DomainError::Refused(
                teff_core::RefusalReason::CorruptTarget { discussion: id },
            )));
        }
        let prefix_len = body_prefix_len(&self.format, &self.raw);
        let full_body = self.format.body();
        let body = &full_body[..prefix_len];
        if request.start > request.end || request.end > body.len() {
            return Err(ServiceError::InvalidInput(
                "reattach range is outside the body".to_owned(),
            ));
        }
        let body_obj = teff_core::Body::new(body.to_vec());
        if !body_obj.is_utf8_boundary(request.start) || !body_obj.is_utf8_boundary(request.end) {
            return Err(ServiceError::InvalidInput(
                "reattach range must use UTF-8 boundaries".to_owned(),
            ));
        }
        self.ensure_body_range_not_quarantined(request.start, request.end)?;
        self.ensure_span_not_quarantined(&pd.definition_span)?;
        if let Some(marker) = self
            .format
            .markers()
            .iter()
            .find(|marker| marker.id == request.discussion_id)
        {
            self.ensure_span_not_quarantined(&marker.span)?;
        }
        let new_anchor = Anchor::for_fragment(request.end, &body[request.start..request.end]);
        let new_occurrence = OccurrenceId::new_v7();
        let reattach_event = make_event(
            EventId::new_v7(),
            "reattach",
            vec![
                ("actor".to_owned(), request.actor.clone()),
                ("reason".to_owned(), request.reason.clone()),
            ],
        )?;
        let events = append_event(&pd.events, reattach_event);
        let summary = summary_for_events(&events);
        let format_discussion = FormatDiscussion::new(
            pd.id.clone(),
            new_occurrence.to_string(),
            summary,
            new_anchor.clone(),
            events,
        )?;
        let core_record = record_from_discussion(
            &format_discussion,
            self.history.thread_status(id) != ThreadStatus::Resolved,
        )?;
        let _ = self.state.edit_record(self.state.revision, core_record)?;

        let mut markers = self
            .format
            .markers()
            .iter()
            .filter(|marker| marker.id != request.discussion_id)
            .map(|marker| (marker.id.clone(), marker.body_offset))
            .collect::<Vec<_>>();
        markers.push((id.to_string(), request.end));
        markers.sort_by_key(|(_, offset)| *offset);
        let new_body_raw = reconstruct_raw_body(body, &markers)?;
        let footer_start = find_footer_start(&self.raw);
        let defs = &self.raw[footer_start..];
        let target_start = pd.definition_span.start - footer_start;
        let target_end = pd.definition_span.end - footer_start;
        let old_target = &defs[target_start..target_end];
        let mut block = definition_block(&format_discussion)?;
        block.push_str(trailing_line_ending(old_target));
        let mut new_defs = Vec::with_capacity(defs.len() + block.len());
        new_defs.extend_from_slice(&defs[..target_start]);
        new_defs.extend_from_slice(block.as_bytes());
        new_defs.extend_from_slice(&defs[target_end..]);
        let mut new_raw = new_body_raw;
        new_raw.extend_from_slice(&new_defs);
        self.validate_transition(&new_raw)?;
        Ok(new_raw)
    }

    pub(crate) fn prepare_decide(&self, request: &DecideRequest) -> Result<Vec<u8>, ServiceError> {
        self.ensure_not_ambiguous()?;
        let discussion_id = parse_discussion_id(&request.discussion_id)?;
        let version_id = VersionId::parse(&request.version_id)
            .map_err(|_| ServiceError::InvalidInput("invalid proposal version id".to_owned()))?;
        let version = self
            .history
            .proposed_versions()
            .into_iter()
            .find(|version| version.id == version_id)
            .ok_or_else(|| {
                ServiceError::InvalidInput("proposal version is not present in history".to_owned())
            })?;
        if version.thread != discussion_id {
            return Err(ServiceError::InvalidInput(
                "proposal version belongs to another discussion".to_owned(),
            ));
        }
        let decision = match request.decision {
            crate::types::DecisionChoice::Accept => DecisionKind::Accept,
            crate::types::DecisionChoice::Reject => DecisionKind::Reject,
            crate::types::DecisionChoice::Withdraw => DecisionKind::Withdraw,
        };
        let mut seen_set = BTreeSet::new();
        for seen_id in &request.seen_versions {
            let id = VersionId::parse(seen_id).map_err(|_| {
                ServiceError::InvalidInput("invalid seen proposal version id".to_owned())
            })?;
            let seen = self
                .history
                .proposed_versions()
                .into_iter()
                .find(|candidate| candidate.id == id)
                .ok_or_else(|| {
                    ServiceError::InvalidInput("seen proposal version is not present".to_owned())
                })?;
            seen_set.insert(seen);
        }
        let event_id = EventId::new_v7();
        let mut attrs = vec![
            ("id".to_owned(), event_id.to_string()),
            ("kind".to_owned(), "decide".to_owned()),
            ("actor".to_owned(), request.actor.clone()),
            ("target_version".to_owned(), version_id.to_string()),
            ("decision".to_owned(), request.decision.as_str().to_owned()),
        ];
        if !request.seen_versions.is_empty() {
            attrs.push(("seen_versions".to_owned(), request.seen_versions.join(",")));
        }
        let event = EventElement::new("teff-event", attrs)?;
        let core_event = SubmittedEvent::decide(
            event_id,
            teff_core::ActorId::new(request.actor.clone()),
            version,
            decision,
            seen_set,
        );
        let pd = self.require_parsed_discussion(&request.discussion_id)?;
        let record = self
            .state
            .doc
            .records()
            .and_then(|records| records.iter().find(|record| record.id == discussion_id))
            .ok_or_else(|| ServiceError::InvalidInput("discussion not found".to_owned()))?;
        let events = append_event(&pd.events, event);
        let summary = summary_for_events(&events);
        let format_discussion = FormatDiscussion::new(
            pd.id.clone(),
            pd.occurrence.clone(),
            summary,
            record.anchor.clone(),
            events,
        )?;
        let mut new_history = self.history.clone();
        new_history.insert(core_event)?;
        let core_record = record_from_discussion(
            &format_discussion,
            new_history.thread_status(discussion_id) != ThreadStatus::Resolved,
        )?;
        let _ = self.state.edit_record(self.state.revision, core_record)?;
        self.splice_definition(&pd.definition_span, &format_discussion)
    }

    fn prepare_event_mutation(
        &self,
        discussion_id: &str,
        kind: &str,
        attrs: Vec<(String, String)>,
        _replacement: Option<String>,
        allow_stale: bool,
    ) -> Result<Vec<u8>, ServiceError> {
        self.ensure_not_ambiguous()?;
        let id = parse_discussion_id(discussion_id)?;
        let pd = self.require_parsed_discussion(discussion_id)?;
        let record = self
            .state
            .doc
            .records()
            .and_then(|records| records.iter().find(|record| record.id == id))
            .ok_or_else(|| ServiceError::InvalidInput("discussion not found".to_owned()))?;
        if !record.is_intact() {
            return Err(ServiceError::Domain(teff_core::DomainError::Refused(
                teff_core::RefusalReason::CorruptTarget { discussion: id },
            )));
        }
        let body = self.state.doc.body().cloned().unwrap_or_default();
        if !allow_stale && !record.is_synced(&body) {
            return Err(ServiceError::Domain(teff_core::DomainError::Refused(
                teff_core::RefusalReason::DesynchronizedTarget { discussion: id },
            )));
        }
        self.ensure_span_not_quarantined(&pd.definition_span)?;
        let event_id = EventId::new_v7();
        let event = make_event_with_id(event_id, kind, attrs)?;
        let versions = self
            .history
            .proposed_versions()
            .into_iter()
            .map(|version| (version.id, version))
            .collect::<BTreeMap<VersionId, ProposalVersion>>();
        let core_event =
            decode_event_with_global_versions(&event, id, pd, &versions).ok_or_else(|| {
                ServiceError::InvalidInput("event could not map to core history".to_owned())
            })?;
        let events = append_event(&pd.events, event);
        let summary = summary_for_events(&events);
        let format_discussion = FormatDiscussion::new(
            pd.id.clone(),
            pd.occurrence.clone(),
            summary,
            record.anchor.clone(),
            events,
        )?;
        let mut new_history = self.history.clone();
        new_history.insert(core_event)?;
        let core_record = record_from_discussion(
            &format_discussion,
            new_history.thread_status(id) != ThreadStatus::Resolved,
        )?;
        let _ = self.state.edit_record(self.state.revision, core_record)?;
        self.splice_definition(&pd.definition_span, &format_discussion)
    }

    pub(crate) fn prepare_apply_accepted(
        &self,
        request: &ApplyAcceptedRequest,
    ) -> Result<Vec<u8>, ServiceError> {
        if self.is_ambiguous() {
            return Err(ServiceError::Domain(teff_core::DomainError::Refused(
                teff_core::RefusalReason::AmbiguousDocument,
            )));
        }
        let id = parse_discussion_id(&request.discussion_id)?;
        let pd = self.require_parsed_discussion(&request.discussion_id)?;
        let body = self
            .state
            .doc
            .body()
            .ok_or_else(|| ServiceError::InvalidInput("document has no body".to_owned()))?;
        let record = self
            .state
            .doc
            .records()
            .and_then(|records| records.iter().find(|record| record.id == id))
            .ok_or_else(|| ServiceError::InvalidInput("discussion not found".to_owned()))?;
        let range = record.anchor.selected_range(body).map_err(|_| {
            ServiceError::Domain(teff_core::DomainError::Refused(
                teff_core::RefusalReason::DesynchronizedTarget { discussion: id },
            ))
        })?;
        self.ensure_body_range_not_quarantined(range.start, range.end)?;
        let target_offset = range.end;
        if self.format.markers().iter().any(|marker| {
            marker.id != request.discussion_id
                && marker.body_offset > range.start
                && marker.body_offset < range.end
        }) {
            return Err(ServiceError::InvalidInput(
                "apply target contains another discussion marker".to_owned(),
            ));
        }
        let next_state =
            self.state
                .apply_accepted_effect(self.state.revision, &self.history, id)?;
        let next_record = next_state
            .doc
            .records()
            .and_then(|records| records.iter().find(|record| record.id == id))
            .cloned()
            .ok_or_else(|| ServiceError::InvalidInput("updated discussion missing".to_owned()))?;
        let new_format = FormatDiscussion::new(
            pd.id.clone(),
            pd.occurrence.clone(),
            pd.summary.clone(),
            next_record.anchor.clone(),
            pd.events.clone(),
        )?;
        if new_format.root != next_record.root {
            return Err(ServiceError::Validation(
                "format and core roots diverged after apply".to_owned(),
            ));
        }
        self.ensure_span_not_quarantined(&pd.definition_span)?;
        let new_body = next_state
            .doc
            .body()
            .ok_or_else(|| ServiceError::Validation("updated document lost its body".to_owned()))?;
        let old_prefix_len = body_prefix_len(&self.format, &self.raw);
        if range.end > old_prefix_len {
            return Err(ServiceError::InvalidInput(
                "apply target is outside the document body prefix".to_owned(),
            ));
        }
        let delta = new_body.len() as isize - body.len() as isize;
        let new_prefix_len = (old_prefix_len as isize + delta).max(0) as usize;
        if new_prefix_len > new_body.len() {
            return Err(ServiceError::Validation(
                "updated body prefix is out of range".to_owned(),
            ));
        }
        let mut markers = self
            .format
            .markers()
            .iter()
            .map(|marker| {
                let offset = if marker.id == request.discussion_id {
                    next_record.anchor.marker_endpoint
                } else if marker.body_offset >= target_offset {
                    (marker.body_offset as isize + delta).max(0) as usize
                } else {
                    marker.body_offset
                };
                (marker.id.clone(), offset)
            })
            .collect::<Vec<_>>();
        markers.sort_by_key(|(_, offset)| *offset);
        let new_body_raw = reconstruct_raw_body(&new_body.as_bytes()[..new_prefix_len], &markers)?;
        let footer_start = find_footer_start(&self.raw);
        let defs = &self.raw[footer_start..];
        let target_start = pd.definition_span.start - footer_start;
        let target_end = pd.definition_span.end - footer_start;
        let old_target = &defs[target_start..target_end];
        let trailing = trailing_line_ending(old_target);
        let mut block = definition_block(&new_format)?;
        block.push_str(trailing);
        let mut new_defs = Vec::with_capacity(defs.len() + block.len());
        new_defs.extend_from_slice(&defs[..target_start]);
        new_defs.extend_from_slice(block.as_bytes());
        new_defs.extend_from_slice(&defs[target_end..]);
        let mut new_raw = new_body_raw;
        new_raw.extend_from_slice(&new_defs);
        self.validate_transition(&new_raw)?;
        Ok(new_raw)
    }

    pub(crate) fn prepare_review(&self, request: &ReviewRequest) -> Result<Vec<u8>, ServiceError> {
        if request.actor.trim().is_empty() {
            return Err(ServiceError::InvalidInput(
                "review requires a non-empty actor".to_owned(),
            ));
        }
        let Some(first) = request.steps.first() else {
            return Err(ServiceError::InvalidInput(
                "at least one review step is required".to_owned(),
            ));
        };
        let actor = request.actor.as_str();
        let mut bytes = self.apply_review_step_with_followup(actor, first)?;
        for step in &request.steps[1..] {
            let loaded = LoadedDocument::load(bytes)?;
            bytes = loaded.apply_review_step_with_followup(actor, step)?;
        }
        Ok(bytes)
    }

    fn apply_review_step_with_followup(
        &self,
        actor: &str,
        step: &ReviewStep,
    ) -> Result<Vec<u8>, ServiceError> {
        let (bytes, resolve_thread) = self.apply_review_step(actor, step)?;
        let Some(discussion_id) = resolve_thread else {
            return Ok(bytes);
        };
        let loaded = LoadedDocument::load(bytes)?;
        if loaded.should_auto_resolve(discussion_id) {
            let request = ResolveRequest {
                actor: actor.to_owned(),
                discussion_id: discussion_id.to_string(),
            };
            return loaded.prepare_resolve(&request);
        }
        Ok(loaded.raw)
    }

    fn apply_review_step(
        &self,
        actor: &str,
        step: &ReviewStep,
    ) -> Result<(Vec<u8>, Option<DiscussionId>), ServiceError> {
        self.ensure_not_ambiguous()?;
        match step {
            ReviewStep::Accept {
                discussion_id,
                version_id,
            } => {
                let (id, version, record) =
                    self.review_proposal_target(discussion_id, version_id)?;
                self.ensure_pending_proposal_current(&version, &record, false)?;
                let seen_versions = self
                    .history
                    .proposed_versions()
                    .into_iter()
                    .filter(|other| other.thread == id && other.id != version.id)
                    .map(|other| other.id.to_string())
                    .collect::<Vec<_>>();
                let accepted = self.prepare_decide(&DecideRequest {
                    actor: actor.to_owned(),
                    discussion_id: discussion_id.clone(),
                    version_id: version_id.clone(),
                    decision: DecisionChoice::Accept,
                    seen_versions,
                })?;
                let after_accept = LoadedDocument::load(accepted)?;
                let applied =
                    after_accept.apply_review_approved_proposal(discussion_id, version_id)?;
                Ok((applied, Some(id)))
            }
            ReviewStep::Reject {
                discussion_id,
                version_id,
            } => {
                let (id, version, record) =
                    self.review_proposal_target(discussion_id, version_id)?;
                self.ensure_pending_proposal_current(&version, &record, true)?;
                let bytes = self.prepare_decide(&DecideRequest {
                    actor: actor.to_owned(),
                    discussion_id: discussion_id.clone(),
                    version_id: version_id.clone(),
                    decision: DecisionChoice::Reject,
                    seen_versions: Vec::new(),
                })?;
                Ok((bytes, Some(id)))
            }
            ReviewStep::Withdraw {
                discussion_id,
                version_id,
            } => {
                let (id, version, record) =
                    self.review_proposal_target(discussion_id, version_id)?;
                self.ensure_pending_proposal_current(&version, &record, true)?;
                let bytes = self.prepare_decide(&DecideRequest {
                    actor: actor.to_owned(),
                    discussion_id: discussion_id.clone(),
                    version_id: version_id.clone(),
                    decision: DecisionChoice::Withdraw,
                    seen_versions: Vec::new(),
                })?;
                Ok((bytes, Some(id)))
            }
            ReviewStep::Apply {
                discussion_id,
                version_id,
            } => {
                let (id, _, _) = self.review_proposal_target(discussion_id, version_id)?;
                let bytes = self.apply_review_approved_proposal(discussion_id, version_id)?;
                Ok((bytes, Some(id)))
            }
            ReviewStep::Revise {
                discussion_id,
                version_id,
                replacement,
            } => {
                let bytes =
                    self.prepare_review_revise(discussion_id, version_id, replacement, actor)?;
                Ok((bytes, None))
            }
            ReviewStep::Edit {
                discussion_id,
                event_id,
                value,
            } => {
                let bytes =
                    self.prepare_message_action(actor, discussion_id, event_id, "edit", value)?;
                Ok((bytes, None))
            }
            ReviewStep::Delete {
                discussion_id,
                event_id,
                ..
            } => {
                let bytes =
                    self.prepare_message_action(actor, discussion_id, event_id, "delete", "")?;
                Ok((bytes, None))
            }
            ReviewStep::React {
                discussion_id,
                event_id,
                value,
            } => {
                let bytes =
                    self.prepare_message_action(actor, discussion_id, event_id, "react", value)?;
                Ok((bytes, None))
            }
            ReviewStep::Assign {
                discussion_id,
                event_id,
                value,
            } => {
                let bytes =
                    self.prepare_message_action(actor, discussion_id, event_id, "assign", value)?;
                Ok((bytes, None))
            }
        }
    }

    fn review_proposal_target(
        &self,
        discussion_id: &str,
        version_id: &str,
    ) -> Result<(DiscussionId, ProposalVersion, DiscussionRecord), ServiceError> {
        self.ensure_not_ambiguous()?;
        let id = parse_discussion_id(discussion_id)?;
        let _ = self.require_parsed_discussion(discussion_id)?;
        let record = self
            .state
            .doc
            .records()
            .and_then(|records| records.iter().find(|record| record.id == id))
            .cloned()
            .ok_or_else(|| ServiceError::InvalidInput("discussion not found".to_owned()))?;
        if !record.is_intact() {
            return Err(ServiceError::Domain(teff_core::DomainError::Refused(
                teff_core::RefusalReason::CorruptTarget { discussion: id },
            )));
        }
        let version_id = VersionId::parse(version_id)
            .map_err(|_| ServiceError::InvalidInput("invalid proposal version id".to_owned()))?;
        let version = self
            .history
            .proposed_versions()
            .into_iter()
            .find(|version| version.id == version_id)
            .ok_or_else(|| {
                ServiceError::InvalidInput("proposal version is not present in history".to_owned())
            })?;
        if version.thread != id {
            return Err(ServiceError::InvalidInput(
                "proposal version belongs to another discussion".to_owned(),
            ));
        }
        Ok((id, version, record))
    }

    fn ensure_proposal_current(
        &self,
        version: &ProposalVersion,
        record: &DiscussionRecord,
    ) -> Result<(), ServiceError> {
        if version.occurrence != record.occurrence
            || version.anchor.byte_length != record.anchor.byte_length
            || version.anchor.expected_sha1 != record.anchor.expected_sha1
        {
            return Err(ServiceError::InvalidInput(
                "proposal version target is stale for the current selection".to_owned(),
            ));
        }
        Ok(())
    }

    fn ensure_pending_proposal_current(
        &self,
        version: &ProposalVersion,
        record: &DiscussionRecord,
        allow_superseded: bool,
    ) -> Result<(), ServiceError> {
        if self.history.proposal_verdict(version) != ProposalVerdict::Pending {
            return Err(ServiceError::InvalidInput(
                "proposal version is not pending".to_owned(),
            ));
        }
        if !allow_superseded && self.history.is_superseded(version) {
            return Err(ServiceError::InvalidInput(
                "proposal version is superseded".to_owned(),
            ));
        }
        self.ensure_proposal_current(version, record)
    }

    fn proposal_effect_applied(
        &self,
        record: &DiscussionRecord,
        version: &ProposalVersion,
    ) -> bool {
        let Some(body) = self.state.doc.body() else {
            return false;
        };
        if !record.is_synced(body) || record.anchor.byte_length != version.effect.as_bytes().len() {
            return false;
        }
        record
            .anchor
            .selected(body)
            .map(|selected| selected == version.effect.as_bytes())
            .unwrap_or(false)
    }

    fn apply_review_approved_proposal(
        &self,
        discussion_id: &str,
        version_id: &str,
    ) -> Result<Vec<u8>, ServiceError> {
        self.ensure_not_ambiguous()?;
        let (id, version, record) = self.review_proposal_target(discussion_id, version_id)?;
        if self.history.proposal_verdict(&version) != ProposalVerdict::Decided(DecisionKind::Accept)
        {
            return Err(ServiceError::InvalidInput(
                "proposal version is not accepted".to_owned(),
            ));
        }
        if version.occurrence != record.occurrence {
            return Err(ServiceError::InvalidInput(
                "proposal version target is stale for the current selection".to_owned(),
            ));
        }
        if self.proposal_effect_applied(&record, &version) {
            return Ok(self.raw.clone());
        }
        self.ensure_proposal_current(&version, &record)?;
        self.prepare_apply_accepted(&ApplyAcceptedRequest {
            discussion_id: id.to_string(),
        })
    }

    fn should_auto_resolve(&self, discussion_id: DiscussionId) -> bool {
        let Some(record) = self
            .state
            .doc
            .records()
            .and_then(|records| records.iter().find(|record| record.id == discussion_id))
        else {
            return false;
        };
        if !record.is_intact()
            || self.history.thread_status(discussion_id) == ThreadStatus::Resolved
        {
            return false;
        }
        if self.history.conflict(record.occurrence).is_some()
            || self
                .history
                .find_opposed_verdict_in_occurrence(record.occurrence)
                .is_some()
        {
            return false;
        }
        for version in self.history.proposed_versions() {
            if version.thread != discussion_id {
                continue;
            }
            match self.history.proposal_verdict(&version) {
                ProposalVerdict::Pending => {
                    if version.occurrence == record.occurrence
                        && !self.history.is_superseded(&version)
                    {
                        return false;
                    }
                }
                ProposalVerdict::Decided(DecisionKind::Accept) => {
                    if !self.proposal_effect_applied(record, &version) {
                        return false;
                    }
                }
                ProposalVerdict::Decided(DecisionKind::Reject | DecisionKind::Withdraw) => {}
                ProposalVerdict::Opposed(_) => return false,
            }
        }
        true
    }

    fn prepare_review_revise(
        &self,
        discussion_id: &str,
        version_id: &str,
        replacement: &str,
        actor: &str,
    ) -> Result<Vec<u8>, ServiceError> {
        self.ensure_not_ambiguous()?;
        let (id, version, record) = self.review_proposal_target(discussion_id, version_id)?;
        self.ensure_pending_proposal_current(&version, &record, false)?;
        if self.history.thread_status(id) == ThreadStatus::Resolved {
            return Err(ServiceError::InvalidInput(
                "cannot revise a resolved discussion".to_owned(),
            ));
        }
        let pd = self.require_parsed_discussion(discussion_id)?.clone();
        let body = self.state.doc.body().cloned().unwrap_or_default();
        if !record.is_synced(&body) {
            return Err(ServiceError::Domain(teff_core::DomainError::Refused(
                teff_core::RefusalReason::DesynchronizedTarget { discussion: id },
            )));
        }
        let proposer = pd
            .events
            .iter()
            .find(|event| {
                attr(event, "kind") == Some("propose")
                    && event
                        .proposal_fields()
                        .ok()
                        .flatten()
                        .map(|fields| fields.version == version.id.to_string())
                        .unwrap_or(false)
            })
            .and_then(|event| attr(event, "actor"));
        if proposer != Some(actor) {
            return Err(ServiceError::InvalidInput(
                "only the proposal author can revise this proposal".to_owned(),
            ));
        }
        let new_version_id = VersionId::new_v7();
        let withdraw_event_id = EventId::new_v7();
        let propose_event_id = EventId::new_v7();
        let withdraw_event = make_event_with_id(
            withdraw_event_id,
            "decide",
            vec![
                ("actor".to_owned(), actor.to_owned()),
                ("target_version".to_owned(), version.id.to_string()),
                ("decision".to_owned(), "withdraw".to_owned()),
            ],
        )?;
        let new_version = ProposalVersion {
            id: new_version_id,
            thread: id,
            revision: self.state.revision,
            occurrence: record.occurrence,
            anchor: Anchor::new(0, record.anchor.byte_length, record.anchor.expected_sha1),
            effect: Effect::new(replacement.as_bytes().to_vec()),
        };
        let propose_event = make_event_with_id(
            propose_event_id,
            "propose",
            vec![
                ("version".to_owned(), new_version_id.to_string()),
                (
                    "revision".to_owned(),
                    self.state.revision.value().to_string(),
                ),
                ("bytes".to_owned(), record.anchor.byte_length.to_string()),
                ("sha1".to_owned(), record.anchor.expected_sha1.to_hex()),
                ("replacement".to_owned(), replacement.to_owned()),
                ("occurrence".to_owned(), record.occurrence.to_string()),
                ("actor".to_owned(), actor.to_owned()),
            ],
        )?;
        let mut events = append_event(&pd.events, withdraw_event);
        events = append_event(&events, propose_event);
        let summary = summary_for_events(&events);
        let format_discussion = FormatDiscussion::new(
            pd.id.clone(),
            pd.occurrence.clone(),
            summary,
            record.anchor.clone(),
            events,
        )?;
        let mut new_history = self.history.clone();
        new_history.insert(SubmittedEvent::decide(
            withdraw_event_id,
            teff_core::ActorId::new(actor.to_owned()),
            version,
            DecisionKind::Withdraw,
            BTreeSet::new(),
        ))?;
        new_history.insert(SubmittedEvent::propose(
            propose_event_id,
            teff_core::ActorId::new(actor.to_owned()),
            new_version,
            "",
        ))?;
        let core_record = record_from_discussion(
            &format_discussion,
            new_history.thread_status(id) != ThreadStatus::Resolved,
        )?;
        let _ = self.state.edit_record(self.state.revision, core_record)?;
        self.splice_definition(&pd.definition_span, &format_discussion)
    }

    fn prepare_message_action(
        &self,
        actor: &str,
        discussion_id: &str,
        event_id: &str,
        action: &str,
        value: &str,
    ) -> Result<Vec<u8>, ServiceError> {
        self.ensure_not_ambiguous()?;
        let id = parse_discussion_id(discussion_id)?;
        let pd = self.require_parsed_discussion(discussion_id)?.clone();
        let record = self
            .state
            .doc
            .records()
            .and_then(|records| records.iter().find(|record| record.id == id))
            .cloned()
            .ok_or_else(|| ServiceError::InvalidInput("discussion not found".to_owned()))?;
        if !record.is_intact() {
            return Err(ServiceError::Domain(teff_core::DomainError::Refused(
                teff_core::RefusalReason::CorruptTarget { discussion: id },
            )));
        }
        let target_id = EventId::parse(event_id)
            .map_err(|_| ServiceError::InvalidInput("invalid message event id".to_owned()))?;
        let target_key = target_id.to_string();
        let target = pd
            .events
            .iter()
            .find(|event| event.id().ok() == Some(target_key.as_str()))
            .ok_or_else(|| {
                ServiceError::InvalidInput(
                    "message event is not part of this discussion".to_owned(),
                )
            })?;
        let target_kind = attr(target, "kind").unwrap_or("");
        if is_message_action_event(target) || (target_kind != "comment" && target_kind != "reply") {
            return Err(ServiceError::InvalidInput(
                "message actions require a base comment or reply event".to_owned(),
            ));
        }
        let deleted = pd.events.iter().any(|event| {
            is_message_action_event(event)
                && attr(event, "action") == Some("delete")
                && attr(event, "message_id") == Some(target_key.as_str())
        });
        if deleted {
            return Err(ServiceError::InvalidInput(
                "the target message is deleted".to_owned(),
            ));
        }
        let stored_value = match action {
            "edit" => {
                if value.trim().is_empty() {
                    return Err(ServiceError::InvalidInput(
                        "edited message text must not be empty".to_owned(),
                    ));
                }
                if attr(target, "actor") != Some(actor) {
                    return Err(ServiceError::InvalidInput(
                        "only the message author can edit this message".to_owned(),
                    ));
                }
                value.to_owned()
            }
            "delete" => {
                if attr(target, "actor") != Some(actor) {
                    return Err(ServiceError::InvalidInput(
                        "only the message author can delete this message".to_owned(),
                    ));
                }
                String::new()
            }
            "react" => {
                if value.trim().is_empty() {
                    return Err(ServiceError::InvalidInput(
                        "reaction name must not be empty".to_owned(),
                    ));
                }
                value.to_owned()
            }
            "assign" => {
                if value.trim().is_empty() {
                    String::new()
                } else {
                    value.to_owned()
                }
            }
            _ => {
                return Err(ServiceError::InvalidInput(
                    "unknown message action".to_owned(),
                ));
            }
        };
        let action_event = make_event_with_id(
            EventId::new_v7(),
            "activity",
            vec![
                ("actor".to_owned(), actor.to_owned()),
                ("action".to_owned(), action.to_owned()),
                ("message_id".to_owned(), target_key),
                ("value".to_owned(), stored_value),
            ],
        )?;
        let events = append_event(&pd.events, action_event);
        let summary = summary_for_events(&events);
        let format_discussion = FormatDiscussion::new(
            pd.id.clone(),
            pd.occurrence.clone(),
            summary,
            record.anchor.clone(),
            events,
        )?;
        let core_record = record_from_discussion(
            &format_discussion,
            self.history.thread_status(id) != ThreadStatus::Resolved,
        )?;
        let _ = self.state.edit_record(self.state.revision, core_record)?;
        self.splice_definition(&pd.definition_span, &format_discussion)
    }

    pub(crate) fn prepare_desktop_direct_edit(
        &self,
        request: &DirectEditRequest,
    ) -> Result<Vec<u8>, ServiceError> {
        if self.is_ambiguous() {
            return Err(ServiceError::Domain(teff_core::DomainError::Refused(
                teff_core::RefusalReason::AmbiguousDocument,
            )));
        }
        if request.edits.is_empty() {
            return Err(ServiceError::InvalidInput(
                "at least one body edit is required".to_owned(),
            ));
        }
        let full_body = self.format.body().to_vec();
        let prefix_len = body_prefix_len(&self.format, &self.raw);
        let body = full_body[..prefix_len].to_vec();
        let mut ordered = request.edits.clone();
        ordered.sort_by_key(|edit| (edit.start, edit.end));
        let mut previous_end = 0usize;
        let body_obj = teff_core::Body::new(body.clone());
        for edit in &ordered {
            if edit.start > edit.end || edit.end > body.len() {
                return Err(ServiceError::InvalidInput(
                    "body edit range is outside the body".to_owned(),
                ));
            }
            if edit.start < previous_end {
                return Err(ServiceError::InvalidInput(
                    "body edit ranges must be ordered and non-overlapping".to_owned(),
                ));
            }
            if !body_obj.is_utf8_boundary(edit.start) || !body_obj.is_utf8_boundary(edit.end) {
                return Err(ServiceError::InvalidInput(
                    "body edit range must use UTF-8 boundaries".to_owned(),
                ));
            }
            self.ensure_body_range_not_quarantined(edit.start, edit.end)?;
            previous_end = edit.end;
        }
        let mut new_body = Vec::with_capacity(body.len());
        let mut cursor = 0usize;
        for edit in &ordered {
            new_body.extend_from_slice(&body[cursor..edit.start]);
            new_body.extend_from_slice(&edit.replacement);
            cursor = edit.end;
        }
        new_body.extend_from_slice(&body[cursor..]);
        if std::str::from_utf8(&new_body).is_err() {
            return Err(ServiceError::InvalidInput(
                "body edit replacement must preserve valid UTF-8".to_owned(),
            ));
        }
        let old_body = teff_core::Body::new(body);
        let new_body_obj = teff_core::Body::new(new_body.clone());
        let proposed_versions = self.history.proposed_versions();
        let records = self.state.doc.records().unwrap_or(&[]).to_vec();
        let mut marker_offsets = BTreeMap::<String, usize>::new();
        let mut definition_updates = Vec::<(Range<usize>, FormatDiscussion)>::new();
        for marker in self.format.markers() {
            let original = marker.body_offset;
            let mut new_offset = map_selection_end(original, &ordered);
            if let Some(record) = records
                .iter()
                .find(|record| record.id.to_string() == marker.id)
                && let Some(pd) = self.format.discussion(&marker.id)
            {
                let blocking_proposals = proposed_versions.iter().any(|version| {
                    version.thread == record.id
                        && matches!(
                            self.history.proposal_verdict(version),
                            ProposalVerdict::Pending
                                | ProposalVerdict::Opposed(_)
                                | ProposalVerdict::Decided(DecisionKind::Accept)
                        )
                });
                let movable =
                    record.is_intact() && record.is_synced(&old_body) && !blocking_proposals;
                if movable && let Ok(old_start) = record.anchor.selection_start(&old_body) {
                    let old_end = record.anchor.marker_endpoint;
                    let (new_start, new_end) = if old_start == old_end {
                        let point = map_point_right(old_start, &ordered);
                        (point, point)
                    } else {
                        (
                            map_selection_start(old_start, &ordered),
                            map_selection_end(old_end, &ordered),
                        )
                    };
                    if new_start <= new_end
                        && new_end <= new_body.len()
                        && new_body_obj.is_utf8_boundary(new_start)
                        && new_body_obj.is_utf8_boundary(new_end)
                    {
                        let new_anchor =
                            Anchor::for_fragment(new_end, &new_body[new_start..new_end]);
                        new_offset = new_end;
                        if new_anchor.byte_length != record.anchor.byte_length
                            || new_anchor.expected_sha1 != record.anchor.expected_sha1
                        {
                            self.ensure_span_not_quarantined(&pd.definition_span)?;
                            let updated = FormatDiscussion::new(
                                pd.id.clone(),
                                pd.occurrence.clone(),
                                pd.summary.clone(),
                                new_anchor,
                                pd.events.clone(),
                            )?;
                            definition_updates.push((pd.definition_span.clone(), updated));
                        }
                    }
                }
            }
            marker_offsets.insert(marker.id.clone(), new_offset);
        }
        let markers = self
            .format
            .markers()
            .iter()
            .map(|marker| {
                (
                    marker.id.clone(),
                    marker_offsets
                        .get(&marker.id)
                        .copied()
                        .unwrap_or(marker.body_offset),
                )
            })
            .collect::<Vec<_>>();
        let mut new_raw = reconstruct_raw_body(&new_body, &markers)?;
        let footer_start = find_footer_start(&self.raw);
        let mut footer = self.raw[footer_start..].to_vec();
        if !definition_updates.is_empty() {
            let mut replacements = Vec::with_capacity(definition_updates.len());
            for (span, updated) in definition_updates {
                if span.start < footer_start || span.end > self.raw.len() || span.start > span.end {
                    return Err(ServiceError::Validation(
                        "definition span is outside the document footer".to_owned(),
                    ));
                }
                let mut block = definition_block(&updated)?;
                block.push_str(trailing_line_ending(&self.raw[span.clone()]));
                replacements.push((
                    span.start - footer_start,
                    span.end - footer_start,
                    block.into_bytes(),
                ));
            }
            replacements.sort_by_key(|left| std::cmp::Reverse(left.0));
            let mut previous_start = usize::MAX;
            for (start, end, block) in replacements {
                if end > footer.len() || start > end || end > previous_start {
                    return Err(ServiceError::Validation(
                        "definition update spans overlap".to_owned(),
                    ));
                }
                footer.splice(start..end, block);
                previous_start = start;
            }
        }
        new_raw.extend_from_slice(&footer);
        self.validate_transition(&new_raw)?;
        Ok(new_raw)
    }

    pub(crate) fn prepare_direct_edit(
        &self,
        request: &DirectEditRequest,
    ) -> Result<Vec<u8>, ServiceError> {
        if self.is_ambiguous() {
            return Err(ServiceError::Domain(teff_core::DomainError::Refused(
                teff_core::RefusalReason::AmbiguousDocument,
            )));
        }
        if request.edits.is_empty() {
            return Err(ServiceError::InvalidInput(
                "at least one body edit is required".to_owned(),
            ));
        }
        let full_body = self.format.body().to_vec();
        let prefix_len = body_prefix_len(&self.format, &self.raw);
        let body = full_body[..prefix_len].to_vec();
        let mut ordered = request.edits.clone();
        ordered.sort_by_key(|edit| (edit.start, edit.end));
        let mut previous_end = 0usize;
        for edit in &ordered {
            if edit.start > edit.end || edit.end > body.len() {
                return Err(ServiceError::InvalidInput(
                    "body edit range is outside the body".to_owned(),
                ));
            }
            if edit.start < previous_end {
                return Err(ServiceError::InvalidInput(
                    "body edit ranges must be ordered and non-overlapping".to_owned(),
                ));
            }
            let body_obj = teff_core::Body::new(body.clone());
            if !body_obj.is_utf8_boundary(edit.start) || !body_obj.is_utf8_boundary(edit.end) {
                return Err(ServiceError::InvalidInput(
                    "body edit range must use UTF-8 boundaries".to_owned(),
                ));
            }
            self.ensure_body_range_not_quarantined(edit.start, edit.end)?;
            previous_end = edit.end;
        }
        let mut markers = self
            .format
            .markers()
            .iter()
            .map(|marker| {
                let original = marker.body_offset;
                let mut delta_before = 0isize;
                let mut mapped = None;
                for edit in &ordered {
                    let delta = edit.replacement.len() as isize - (edit.end - edit.start) as isize;
                    if edit.end <= original {
                        delta_before += delta;
                    } else if edit.start < original && original < edit.end {
                        mapped = Some(
                            (edit.start as isize + delta_before + edit.replacement.len() as isize)
                                .max(0) as usize,
                        );
                        break;
                    } else if edit.start >= original {
                        break;
                    }
                }
                let offset =
                    mapped.unwrap_or_else(|| (original as isize + delta_before).max(0) as usize);
                (marker.id.clone(), offset)
            })
            .collect::<Vec<_>>();
        markers.sort_by_key(|(_, offset)| *offset);

        let mut new_body = Vec::with_capacity(body.len());
        let mut cursor = 0usize;
        for edit in &ordered {
            new_body.extend_from_slice(&body[cursor..edit.start]);
            new_body.extend_from_slice(&edit.replacement);
            cursor = edit.end;
        }
        new_body.extend_from_slice(&body[cursor..]);
        if std::str::from_utf8(&new_body).is_err() {
            return Err(ServiceError::InvalidInput(
                "body edit replacement must preserve valid UTF-8".to_owned(),
            ));
        }
        let new_body_raw = reconstruct_raw_body(&new_body, &markers)?;
        let footer_start = find_footer_start(&self.raw);
        let mut new_raw = new_body_raw;
        new_raw.extend_from_slice(&self.raw[footer_start..]);
        self.validate_transition(&new_raw)?;
        Ok(new_raw)
    }

    fn ensure_not_ambiguous(&self) -> Result<(), ServiceError> {
        if self.is_ambiguous() {
            Err(ServiceError::Domain(teff_core::DomainError::Refused(
                teff_core::RefusalReason::AmbiguousDocument,
            )))
        } else {
            Ok(())
        }
    }

    fn require_parsed_discussion(&self, id: &str) -> Result<&ParsedDiscussion, ServiceError> {
        self.format
            .discussion(id)
            .ok_or_else(|| ServiceError::InvalidInput("discussion not found".to_owned()))
    }

    fn splice_definition(
        &self,
        span: &Range<usize>,
        discussion: &FormatDiscussion,
    ) -> Result<Vec<u8>, ServiceError> {
        self.ensure_span_not_quarantined(span)?;
        let mut block = definition_block(discussion)?;
        if span.end > self.raw.len() || span.start > span.end {
            return Err(ServiceError::Validation(
                "definition span is outside raw input".to_owned(),
            ));
        }
        block.push_str(trailing_line_ending(&self.raw[span.clone()]));
        let mut new_raw = Vec::with_capacity(self.raw.len() + block.len());
        new_raw.extend_from_slice(&self.raw[..span.start]);
        new_raw.extend_from_slice(block.as_bytes());
        new_raw.extend_from_slice(&self.raw[span.end..]);
        self.validate_transition(&new_raw)?;
        Ok(new_raw)
    }

    fn insert_definition(
        &self,
        raw: &[u8],
        new_id: &str,
        block: &str,
    ) -> Result<Vec<u8>, ServiceError> {
        let fd = FormatDocument::parse(raw);
        let footer_start = find_footer_start(raw);
        let mut discussions = fd.discussions().to_vec();
        discussions.sort_by(|left, right| left.id.cmp(&right.id));
        if let Some(next) = discussions.iter().find(|disc| disc.id.as_str() > new_id) {
            let at = next.definition_span.start;
            self.ensure_raw_point_not_quarantined(at)?;
            let mut out = Vec::with_capacity(raw.len() + block.len() + 2);
            out.extend_from_slice(&raw[..at]);
            out.extend_from_slice(block.as_bytes());
            out.extend_from_slice(b"\n\n");
            out.extend_from_slice(&raw[at..]);
            return Ok(out);
        }
        if let Some(last) = discussions
            .iter()
            .map(|disc| disc.definition_span.end)
            .max()
        {
            self.ensure_raw_point_not_quarantined(last)?;
            let mut out = Vec::with_capacity(raw.len() + block.len() + 2);
            out.extend_from_slice(&raw[..last]);
            if raw[..last].ends_with(b"\n") {
                out.push(b'\n');
                out.extend_from_slice(block.as_bytes());
                out.push(b'\n');
            } else {
                out.extend_from_slice(b"\n\n");
                out.extend_from_slice(block.as_bytes());
            }
            out.extend_from_slice(&raw[last..]);
            return Ok(out);
        }
        if footer_start < raw.len() {
            return Err(ServiceError::Validation(
                "cannot locate sorted definition insertion point".to_owned(),
            ));
        }
        let mut out = Vec::with_capacity(raw.len() + block.len() + 2);
        out.extend_from_slice(raw);
        if !out.ends_with(b"\n\n") {
            if out.ends_with(b"\n") {
                out.push(b'\n');
            } else {
                out.extend_from_slice(b"\n\n");
            }
        }
        out.extend_from_slice(block.as_bytes());
        out.push(b'\n');
        Ok(out)
    }

    fn rebuild_body_with_markers(
        &self,
        body_prefix: &[u8],
        markers: &[(String, usize)],
    ) -> Result<Vec<u8>, ServiceError> {
        let body_raw = reconstruct_raw_body(body_prefix, markers)?;
        let footer_start = find_footer_start(&self.raw);
        let mut out = body_raw;
        out.extend_from_slice(&self.raw[footer_start..]);
        Ok(out)
    }

    fn ensure_span_not_quarantined(&self, span: &Range<usize>) -> Result<(), ServiceError> {
        for region in self.format.quarantine() {
            if span.start < region.span.end && region.span.start < span.end {
                return Err(ServiceError::QuarantineOverlap {
                    start: span.start,
                    end: span.end,
                    kind: format!("{:?}", region.kind),
                });
            }
        }
        Ok(())
    }

    fn ensure_raw_point_not_quarantined(&self, point: usize) -> Result<(), ServiceError> {
        for region in self.format.quarantine() {
            if region.span.start < point && point < region.span.end {
                return Err(ServiceError::QuarantineOverlap {
                    start: point,
                    end: point,
                    kind: format!("{:?}", region.kind),
                });
            }
        }
        Ok(())
    }

    fn ensure_body_range_not_quarantined(
        &self,
        start: usize,
        end: usize,
    ) -> Result<(), ServiceError> {
        if self.format.quarantine().is_empty() {
            return Ok(());
        }
        let footer_start = find_footer_start(&self.raw);
        let markers = self
            .format
            .markers()
            .iter()
            .map(|marker| marker.span.clone())
            .collect::<Vec<_>>();
        for region in self.format.quarantine() {
            if region.span.start >= footer_start {
                continue;
            }
            if region.span.end > footer_start {
                return Err(ServiceError::QuarantineOverlap {
                    start,
                    end,
                    kind: format!("{:?}", region.kind),
                });
            }
            if markers
                .iter()
                .any(|marker| region.span.start < marker.end && marker.start < region.span.end)
            {
                return Err(ServiceError::QuarantineOverlap {
                    start,
                    end,
                    kind: format!("{:?}", region.kind),
                });
            }
            let body_start = raw_body_offset(&self.raw, footer_start, &markers, region.span.start);
            let body_end = raw_body_offset(&self.raw, footer_start, &markers, region.span.end);
            if start < body_end && body_start < end {
                return Err(ServiceError::QuarantineOverlap {
                    start,
                    end,
                    kind: format!("{:?}", region.kind),
                });
            }
            if start == end && body_start < start && start < body_end {
                return Err(ServiceError::QuarantineOverlap {
                    start,
                    end,
                    kind: format!("{:?}", region.kind),
                });
            }
        }
        Ok(())
    }

    fn validate_transition(&self, new_raw: &[u8]) -> Result<(), ServiceError> {
        let next = FormatDocument::parse(new_raw);
        let old_diags = diagnostic_signature(&self.format);
        let new_diags = diagnostic_signature(&next);
        if old_diags.is_empty() {
            if !new_diags.is_empty() || !next.is_valid() {
                return Err(ServiceError::Validation(format!(
                    "mutation introduced invalid Teff metadata: diagnostics={new_diags:?}, valid={}, quarantine={:?}",
                    next.is_valid(),
                    next.quarantine()
                )));
            }
        } else {
            if old_diags != new_diags {
                return Err(ServiceError::Validation(
                    "mutation changed existing diagnostic set".to_owned(),
                ));
            }
            if self.format.quarantine().len() != next.quarantine().len() {
                return Err(ServiceError::Validation(
                    "mutation changed quarantine region count".to_owned(),
                ));
            }
            for region in self.format.quarantine() {
                let slice = self.raw.get(region.span.clone()).ok_or_else(|| {
                    ServiceError::Validation("invalid quarantine span".to_owned())
                })?;
                if !slice.is_empty() && !contains_subslice(new_raw, slice) {
                    return Err(ServiceError::Validation(
                        "mutation altered quarantined bytes".to_owned(),
                    ));
                }
            }
        }
        Ok(())
    }
}

fn diagnostic_signature(doc: &FormatDocument) -> Vec<(String, String, Option<String>)> {
    let mut signature = doc
        .diagnostics()
        .iter()
        .map(|diagnostic| {
            (
                format!("{:?}", diagnostic.kind),
                diagnostic.message.clone(),
                diagnostic.discussion_id.clone(),
            )
        })
        .collect::<Vec<_>>();
    signature.sort();
    signature
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn map_history(format: &FormatDocument) -> History {
    let mut versions = BTreeMap::<VersionId, ProposalVersion>::new();
    for pd in format.discussions() {
        let Ok(thread) = DiscussionId::parse(&pd.id) else {
            continue;
        };
        let Ok(occurrence) = OccurrenceId::parse(&pd.occurrence) else {
            continue;
        };
        for event in &pd.events {
            if attr(event, "kind") == Some("propose")
                && let Ok(Some(fields)) = event.proposal_fields()
                && let Ok(version_id) = VersionId::parse(&fields.version)
            {
                let stored_occurrence = attr(event, "occurrence")
                    .and_then(|value| OccurrenceId::parse(value).ok())
                    .unwrap_or(occurrence);
                let anchor = Anchor::new(0, fields.bytes, fields.sha1);
                versions.insert(
                    version_id,
                    ProposalVersion {
                        id: version_id,
                        thread,
                        revision: Revision::new(fields.revision),
                        occurrence: stored_occurrence,
                        anchor,
                        effect: Effect::new(fields.replacement.as_bytes().to_vec()),
                    },
                );
            }
        }
    }
    let mut history = History::new();
    for pd in format.discussions() {
        let Ok(thread) = DiscussionId::parse(&pd.id) else {
            continue;
        };
        for event in &pd.events {
            if let Some(submitted) = decode_event_with_global_versions(event, thread, pd, &versions)
            {
                let _ = history.insert(submitted);
            }
        }
    }
    history
}

fn decode_event_with_global_versions(
    event: &EventElement,
    thread: DiscussionId,
    pd: &ParsedDiscussion,
    versions: &BTreeMap<VersionId, ProposalVersion>,
) -> Option<SubmittedEvent> {
    let event_id = EventId::parse(event.id().ok()?).ok()?;
    let kind = attr(event, "kind")?;
    if is_message_action_event(event) {
        return None;
    }
    let actor = teff_core::ActorId::new(attr(event, "actor").unwrap_or(UNKNOWN_ACTOR));
    match kind {
        "comment" | "reply" => {
            let body = attr(event, "text")
                .or_else(|| attr(event, "body"))
                .unwrap_or("");
            Some(SubmittedEvent::reply(event_id, actor, thread, body))
        }
        "propose" => {
            let fields = event.proposal_fields().ok().flatten()?;
            let version = versions.get(&VersionId::parse(&fields.version).ok()?)?;
            let reason = attr(event, "reason").unwrap_or("");
            Some(SubmittedEvent::propose(
                event_id,
                actor,
                version.clone(),
                reason,
            ))
        }
        "resolve" => {
            let seen = attr(event, "seen")
                .map(split_csv)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|value| EventId::parse(&value).ok())
                .collect();
            Some(SubmittedEvent::resolve(
                event_id,
                actor,
                Resolution::new(thread, seen),
            ))
        }
        "decide" | "decision" => {
            let version_id = VersionId::parse(attr(event, "target_version")?).ok()?;
            let version = versions.get(&version_id)?.clone();
            let decision = match attr(event, "decision")? {
                "accept" => DecisionKind::Accept,
                "reject" => DecisionKind::Reject,
                "withdraw" => DecisionKind::Withdraw,
                _ => return None,
            };
            let seen_versions = attr(event, "seen_versions")
                .map(split_csv)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|value| VersionId::parse(&value).ok())
                .filter_map(|id| versions.get(&id).cloned())
                .collect();
            Some(SubmittedEvent::decide(
                event_id,
                actor,
                version,
                decision,
                seen_versions,
            ))
        }
        _ => {
            let _ = pd;
            None
        }
    }
}

fn build_state(raw: &[u8], format: &FormatDocument, history: &History) -> CoreState {
    let ambiguous = format.diagnostics().iter().any(|diagnostic| {
        matches!(
            diagnostic.kind,
            DiagnosticKind::AmbiguousBoundary | DiagnosticKind::InvalidUtf8
        )
    });
    if ambiguous {
        return CoreState::new(
            Revision::ZERO,
            CoreDocument::Ambiguous { raw: raw.to_vec() },
        );
    }
    let mut structure_ok = true;
    let mut invalid_ids = BTreeSet::new();
    for diagnostic in format.diagnostics() {
        if diagnostic.kind == DiagnosticKind::RootMismatch {
            continue;
        }
        match diagnostic
            .discussion_id
            .as_deref()
            .and_then(|id| DiscussionId::parse(id).ok())
        {
            Some(id) => {
                invalid_ids.insert(id);
            }
            None => structure_ok = false,
        }
    }
    if !format.structure_valid() && format.diagnostics().is_empty() {
        structure_ok = false;
    }
    let mut records = Vec::new();
    let mut seen = BTreeSet::new();
    for pd in format.discussions() {
        let Ok(id) = DiscussionId::parse(&pd.id) else {
            structure_ok = false;
            continue;
        };
        let Ok(occurrence) = OccurrenceId::parse(&pd.occurrence) else {
            structure_ok = false;
            continue;
        };
        if !seen.insert(id) {
            structure_ok = false;
            continue;
        }
        let corrupt = !pd.root_valid || invalid_ids.contains(&id);
        records.push(DiscussionRecord {
            id,
            occurrence,
            anchor: pd.anchor.clone(),
            leaves: pd.protected_leaves.clone(),
            root: pd.stored_root,
            well_formed: !corrupt,
            marker_ok: !invalid_ids.contains(&id),
            unresolved: history.thread_status(id) != ThreadStatus::Resolved,
        });
    }
    for id in &invalid_ids {
        if seen.contains(id) {
            continue;
        }
        let marker_offset = format
            .markers()
            .iter()
            .find(|marker| marker.id == id.to_string())
            .map(|marker| marker.body_offset)
            .unwrap_or(0);
        let occurrence = OccurrenceId::parse(FALLBACK_OCCURRENCE)
            .expect("fallback occurrence is canonical UUIDv7");
        records.push(DiscussionRecord {
            id: *id,
            occurrence,
            anchor: Anchor::new(marker_offset, 0, Sha1Digest::default()),
            leaves: Vec::new(),
            root: Sha1Digest::default(),
            well_formed: false,
            marker_ok: false,
            unresolved: true,
        });
    }
    let body = format.body().to_vec();
    CoreState::new(
        Revision::ZERO,
        CoreDocument::Parsed {
            body: teff_core::Body::new(body),
            records,
            structure_ok,
        },
    )
}

fn record_from_discussion(
    discussion: &FormatDiscussion,
    unresolved: bool,
) -> Result<DiscussionRecord, ServiceError> {
    let id = DiscussionId::parse(&discussion.id)
        .map_err(|_| ServiceError::InvalidInput("invalid discussion id".to_owned()))?;
    let occurrence = OccurrenceId::parse(&discussion.occurrence)
        .map_err(|_| ServiceError::InvalidInput("invalid occurrence id".to_owned()))?;
    let leaves = discussion.leaf_bytes()?;
    Ok(DiscussionRecord {
        id,
        occurrence,
        anchor: discussion.anchor.clone(),
        leaves,
        root: discussion.root,
        well_formed: true,
        marker_ok: true,
        unresolved,
    })
}

fn definition_block(discussion: &FormatDiscussion) -> Result<String, ServiceError> {
    let xml = discussion.stored_xml()?;
    Ok(format!(
        "{}\n\n{}\n{}\n    {}\n{}",
        definition_header(&discussion.id, &discussion.summary),
        METADATA_OPEN,
        METADATA_SUMMARY_LINE,
        xml,
        METADATA_CLOSE
    ))
}

fn trailing_line_ending(bytes: &[u8]) -> &'static str {
    if bytes.ends_with(b"\r\n") {
        "\r\n"
    } else if bytes.ends_with(b"\n") {
        "\n"
    } else {
        ""
    }
}

fn body_prefix_len(format: &FormatDocument, raw: &[u8]) -> usize {
    let footer_start = find_footer_start(raw);
    let removed = format
        .markers()
        .iter()
        .filter(|marker| marker.span.end <= footer_start)
        .map(|marker| marker.span.end - marker.span.start)
        .sum::<usize>();
    footer_start.saturating_sub(removed)
}

fn find_footer_start(raw: &[u8]) -> usize {
    let Ok(text) = std::str::from_utf8(raw) else {
        return raw.len();
    };
    let mut offset = 0usize;
    let mut previous_blank: Option<(usize, usize)> = None;
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\r', '\n']);
        if content.starts_with("[^teff-") && content.contains("]: ") {
            if let Some((start, end)) = previous_blank
                && end == offset
            {
                return start;
            }
            return offset;
        }
        let end = offset + line.len();
        previous_blank = content.trim().is_empty().then_some((offset, end));
        offset = end;
    }
    raw.len()
}

fn raw_body_offset(
    raw: &[u8],
    footer_start: usize,
    markers: &[Range<usize>],
    raw_offset: usize,
) -> usize {
    let mut removed = 0usize;
    for marker in markers {
        if marker.end <= raw_offset && marker.end <= footer_start && marker.start < raw.len() {
            removed += marker.end - marker.start;
        } else if marker.start <= raw_offset && raw_offset < marker.end {
            removed += raw_offset.saturating_sub(marker.start);
            break;
        }
    }
    raw_offset.min(raw.len()).saturating_sub(removed)
}

fn marker_raw_offset(body: &[u8], markers: &[(String, usize)], target_offset: usize) -> usize {
    let mut sorted = markers.to_vec();
    sorted.sort_by_key(|(_, offset)| *offset);
    let mut raw = 0usize;
    let mut cursor = 0usize;
    for (id, offset) in sorted {
        if offset > target_offset {
            break;
        }
        let clamped = offset.min(body.len());
        raw += clamped.saturating_sub(cursor);
        cursor = clamped;
        raw += marker_token(&id).len();
    }
    raw + target_offset.min(body.len()).saturating_sub(cursor)
}

fn reconstruct_raw_body(body: &[u8], markers: &[(String, usize)]) -> Result<Vec<u8>, ServiceError> {
    let mut sorted = markers.to_vec();
    sorted.sort_by_key(|(_, offset)| *offset);
    let mut output = Vec::with_capacity(body.len() + markers.len() * 48);
    let mut cursor = 0usize;
    for (id, offset) in sorted {
        if offset > body.len() || offset < cursor {
            return Err(ServiceError::Validation(
                "marker offset is outside body".to_owned(),
            ));
        }
        output.extend_from_slice(&body[cursor..offset]);
        output.extend_from_slice(marker_token(&id).as_bytes());
        cursor = offset;
    }
    output.extend_from_slice(&body[cursor..]);
    Ok(output)
}

fn map_selection_start(original: usize, edits: &[BodyEdit]) -> usize {
    let mut delta_before = 0isize;
    for edit in edits {
        let delta = edit.replacement.len() as isize - (edit.end - edit.start) as isize;
        if edit.end <= original {
            delta_before += delta;
        } else if edit.start < original && original < edit.end {
            return (edit.start as isize + delta_before).max(0) as usize;
        } else if edit.start >= original {
            break;
        }
    }
    (original as isize + delta_before).max(0) as usize
}

fn map_selection_end(original: usize, edits: &[BodyEdit]) -> usize {
    let mut delta_before = 0isize;
    for edit in edits {
        let delta = edit.replacement.len() as isize - (edit.end - edit.start) as isize;
        if edit.end <= original {
            if edit.start == edit.end && edit.start == original {
                break;
            }
            delta_before += delta;
            if edit.end == original {
                break;
            }
        } else if edit.start < original {
            return (edit.start as isize + delta_before + edit.replacement.len() as isize).max(0)
                as usize;
        } else {
            break;
        }
    }
    (original as isize + delta_before).max(0) as usize
}

fn map_point_right(original: usize, edits: &[BodyEdit]) -> usize {
    let mut delta_before = 0isize;
    for edit in edits {
        let delta = edit.replacement.len() as isize - (edit.end - edit.start) as isize;
        if edit.end <= original {
            delta_before += delta;
        } else if edit.start < original && original < edit.end {
            return (edit.start as isize + delta_before + edit.replacement.len() as isize).max(0)
                as usize;
        } else if edit.start >= original {
            break;
        }
    }
    (original as isize + delta_before).max(0) as usize
}

fn make_event(
    id: EventId,
    kind: &str,
    attrs: Vec<(String, String)>,
) -> Result<EventElement, ServiceError> {
    make_event_with_id(id, kind, attrs)
}

fn make_event_with_id(
    id: EventId,
    kind: &str,
    attrs: Vec<(String, String)>,
) -> Result<EventElement, ServiceError> {
    let mut all = Vec::with_capacity(attrs.len() + 2);
    all.push(("id".to_owned(), id.to_string()));
    all.push(("kind".to_owned(), kind.to_owned()));
    all.extend(attrs);
    EventElement::new("teff-event", all).map_err(ServiceError::from)
}

fn append_event(events: &[EventElement], event: EventElement) -> Vec<EventElement> {
    let mut next = events.to_vec();
    next.push(event);
    next.sort_by(|left, right| left.id().unwrap_or("").cmp(right.id().unwrap_or("")));
    next
}

fn attr<'a>(event: &'a EventElement, name: &str) -> Option<&'a str> {
    event
        .attributes
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn split_csv(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(crate) fn render_summary_for_merge(
    _discussion_id: &str,
    _occurrence: &str,
    _anchor: &Anchor,
    events: &[EventElement],
) -> Result<String, teff_merge::MergeError> {
    Ok(summary_for_events(events))
}

fn is_message_action_event(event: &EventElement) -> bool {
    attr(event, "action").is_some() && attr(event, "message_id").is_some()
}

struct SummaryMessage {
    kind: String,
    actor: String,
    text: String,
    deleted: bool,
}

fn summary_for_events(events: &[EventElement]) -> String {
    if events.iter().any(is_message_action_event) {
        return summary_for_events_with_actions(events);
    }
    let Some(event) = events
        .iter()
        .max_by(|left, right| left.id().unwrap_or("").cmp(right.id().unwrap_or("")))
    else {
        return "Discussion".to_owned();
    };
    summarize_event(event)
}

fn summarize_event(event: &EventElement) -> String {
    let kind = attr(event, "kind").unwrap_or("event");
    let actor = attr(event, "actor").unwrap_or(UNKNOWN_ACTOR);
    let text = match kind {
        "comment" => format!(
            "Comment by {actor}: {}",
            sanitize_snippet(
                attr(event, "text")
                    .or_else(|| attr(event, "body"))
                    .unwrap_or("")
            )
        ),
        "reply" => format!(
            "Reply by {actor}: {}",
            sanitize_snippet(
                attr(event, "text")
                    .or_else(|| attr(event, "body"))
                    .unwrap_or("")
            )
        ),
        "propose" => {
            let reason = attr(event, "reason")
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| attr(event, "replacement").unwrap_or("suggestion"));
            format!("Suggestion by {actor}: {}", sanitize_snippet(reason))
        }
        "decide" | "decision" => {
            let decision = match attr(event, "decision").unwrap_or("decision") {
                "accept" => "Accepted",
                "reject" => "Rejected",
                "withdraw" => "Withdrawn",
                other => other,
            };
            format!("{decision} by {actor}")
        }
        "resolve" => format!("Resolved by {actor}"),
        "reattach" => format!(
            "Reattached by {actor}: {}",
            sanitize_snippet(attr(event, "reason").unwrap_or(""))
        ),
        "recover" => format!(
            "Recovered by {actor}: {}",
            sanitize_snippet(attr(event, "reason").unwrap_or(""))
        ),
        other => format!("{other} by {actor}"),
    };
    sanitize_summary(&text)
}

fn summary_for_events_with_actions(events: &[EventElement]) -> String {
    let mut messages = BTreeMap::<String, SummaryMessage>::new();
    let mut actions = Vec::new();
    for event in events {
        if is_message_action_event(event) {
            actions.push(event);
            continue;
        }
        let kind = attr(event, "kind").unwrap_or("event");
        if (kind == "comment" || kind == "reply")
            && let Ok(id) = event.id()
        {
            messages.insert(
                id.to_owned(),
                SummaryMessage {
                    kind: kind.to_owned(),
                    actor: attr(event, "actor").unwrap_or(UNKNOWN_ACTOR).to_owned(),
                    text: attr(event, "text")
                        .or_else(|| attr(event, "body"))
                        .unwrap_or("")
                        .to_owned(),
                    deleted: false,
                },
            );
        }
    }
    actions.sort_by(|left, right| left.id().unwrap_or("").cmp(right.id().unwrap_or("")));
    for action in &actions {
        let Some(target) = attr(action, "message_id") else {
            continue;
        };
        let Some(message) = messages.get_mut(target) else {
            continue;
        };
        match attr(action, "action").unwrap_or("") {
            "edit" => {
                if !message.deleted {
                    message.text = attr(action, "value").unwrap_or("").to_owned();
                }
            }
            "delete" => {
                message.deleted = true;
            }
            _ => {}
        }
    }

    let mut others = events
        .iter()
        .filter(|event| !is_message_action_event(event))
        .collect::<Vec<_>>();
    others.sort_by(|left, right| right.id().unwrap_or("").cmp(left.id().unwrap_or("")));
    for event in others {
        let kind = attr(event, "kind").unwrap_or("event");
        if kind == "comment" || kind == "reply" {
            let Some(message) = event.id().ok().and_then(|id| messages.get(id)) else {
                continue;
            };
            if message.deleted {
                continue;
            }
            let label = if message.kind == "reply" {
                "Reply"
            } else {
                "Comment"
            };
            let text = format!(
                "{label} by {}: {}",
                message.actor,
                sanitize_snippet(&message.text)
            );
            return sanitize_summary(&text);
        }
        return summarize_event(event);
    }

    if let Some(delete) = actions
        .iter()
        .rev()
        .find(|action| attr(action, "action") == Some("delete"))
    {
        let actor = attr(delete, "actor").unwrap_or(UNKNOWN_ACTOR);
        let kind = attr(delete, "message_id")
            .and_then(|target| messages.get(target))
            .map(|message| message.kind.as_str())
            .unwrap_or("comment");
        let label = if kind == "reply" { "Reply" } else { "Comment" };
        return sanitize_summary(&format!("{label} deleted by {actor}"));
    }
    if let Some(action) = actions.last() {
        let actor = attr(action, "actor").unwrap_or(UNKNOWN_ACTOR);
        let name = attr(action, "action").unwrap_or("action");
        return sanitize_summary(&format!("{name} by {actor}"));
    }
    "Discussion".to_owned()
}

fn sanitize_snippet(text: &str) -> String {
    let cleaned = sanitize_summary(text);
    if cleaned == "Discussion" {
        String::new()
    } else {
        cleaned
    }
}

fn sanitize_summary(text: &str) -> String {
    let mut output = String::new();
    let mut last_space = false;
    for ch in text.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !last_space && !output.is_empty() {
                output.push(' ');
            }
            last_space = true;
        } else {
            output.push(ch);
            last_space = false;
        }
    }
    let trimmed = output.trim().trim_end_matches(':').trim().to_owned();
    if trimmed.is_empty() {
        return "Discussion".to_owned();
    }
    let mut chars = trimmed.chars();
    let shortened = chars.by_ref().take(100).collect::<String>();
    if chars.next().is_some() {
        format!("{shortened}...")
    } else {
        shortened
    }
}

fn format_anchor_view(anchor: &Anchor) -> AnchorView {
    AnchorView {
        marker_endpoint: anchor.marker_endpoint,
        byte_length: anchor.byte_length,
        expected_sha1: anchor.expected_sha1.to_hex(),
    }
}

fn format_proposal_version_view(version: &ProposalVersion) -> ProposalVersionView {
    ProposalVersionView {
        id: version.id.to_string(),
        thread: version.thread.to_string(),
        revision: version.revision.value(),
        occurrence: version.occurrence.to_string(),
        anchor: format_anchor_view(&version.anchor),
        effect: String::from_utf8_lossy(version.effect.as_bytes()).into_owned(),
    }
}

fn conflict_view(conflict: teff_core::Conflict) -> ConflictView {
    ConflictView {
        occurrence: conflict.occurrence.to_string(),
        effects: conflict
            .effects
            .iter()
            .map(|effect| ConflictEffectView {
                effect: String::from_utf8_lossy(effect.as_bytes()).into_owned(),
                contributors: conflict
                    .contributors
                    .get(effect)
                    .map(|set| set.iter().map(ToString::to_string).collect())
                    .unwrap_or_default(),
            })
            .collect(),
    }
}

fn thread_status_str(status: ThreadStatus) -> &'static str {
    match status {
        ThreadStatus::Open => "open",
        ThreadStatus::Resolved => "resolved",
        ThreadStatus::Reopened => "reopened",
    }
}

fn parse_discussion_id(value: &str) -> Result<DiscussionId, ServiceError> {
    DiscussionId::parse(value)
        .map_err(|_| ServiceError::InvalidInput("invalid discussion id".to_owned()))
}
