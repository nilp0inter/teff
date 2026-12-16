mod common;

use std::fs;

use common::*;
use teff_core::{DomainError, RefusalReason};
use teff_service::{
    AddSuggestionRequest, ApplyAcceptedRequest, BodyEdit, DecideRequest, DecisionChoice,
    DirectEditRequest, DiscussionView, ReattachRequest, ReplyRequest, ResolveRequest, ServiceError,
    TeffService,
};
use tempfile::tempdir;

fn find_discussion<'a>(view: &'a teff_service::DocumentView, id: &str) -> &'a DiscussionView {
    view.discussions
        .iter()
        .find(|discussion| discussion.id == id)
        .expect("discussion present")
}

#[test]
fn a01_add_comment_thread_preserves_body_and_accepts_checks() {
    let dir = tempdir().expect("tempdir");
    let (path, initial) = write_doc(&dir, "doc.md", b"The quick brown fox\n");
    let view = comment(&path, &initial.content_token, 4, 9, "brown");
    let discussion = &view.discussions[0];
    assert_eq!(view.discussions.len(), 1);
    assert_eq!(view.body.trim_end_matches('\n'), "The quick brown fox");
    assert_eq!(discussion.thread_status, "open");
    assert_eq!(discussion.events[0].kind, "comment");
    assert_eq!(discussion.events[0].text.as_deref(), Some("brown"));
    assert_ne!(view.content_token, initial.content_token);
    let marker = format!("[^teff-{}]", discussion.id);
    assert!(view.public_markdown.contains(&marker));
    assert!(view.public_markdown.contains("brown"));
    assert!(!view.public_markdown.contains("<teff-review"));
    for strict in [false, true] {
        assert_eq!(TeffService::check_paths(&[&path], strict).unwrap().code, 0);
    }
}

#[test]
fn a02_reply_updates_only_thread_root_and_public_text() {
    let dir = tempdir().expect("tempdir");
    let (path, view) = write_doc(&dir, "doc.md", b"aa bb cc\n");
    let view = comment(&path, &view.content_token, 0, 2, "first");
    let first_id = view.discussions[0].id.clone();
    let first_root = view.discussions[0].root.clone().unwrap();
    let view = comment(&path, &view.content_token, 6, 8, "second");
    let second_id = view
        .discussions
        .iter()
        .find(|discussion| discussion.id != first_id)
        .unwrap()
        .id
        .clone();
    let second = find_discussion(&view, &second_id).clone();
    let raw_before = fs::read(&path).unwrap();
    let second_segment_before = definition_segment(&raw_before, &second_id);

    let view = TeffService::reply(
        &path,
        &view.content_token,
        &ReplyRequest {
            actor: "bob".to_owned(),
            discussion_id: first_id.clone(),
            body: "reply text".to_owned(),
        },
    )
    .expect("reply");

    let first = find_discussion(&view, &first_id);
    let second_after = find_discussion(&view, &second_id);
    assert!(first.events.iter().any(|event| event.kind == "reply"
        && event.actor.as_deref() == Some("bob")
        && event.text.as_deref() == Some("reply text")));
    assert_ne!(first.root, Some(first_root));
    assert_eq!(second_after.root, second.root);
    assert_eq!(second_after.events, second.events);
    assert_eq!(view.body.trim_end_matches('\n'), "aa bb cc");
    let raw_after = fs::read(&path).unwrap();
    assert_eq!(
        definition_segment(&raw_after, &second_id),
        second_segment_before
    );
    assert!(view.public_markdown.contains("reply text"));
    assert!(
        view.public_markdown
            .contains(&format!("[^teff-{first_id}]"))
    );
    assert!(!view.public_markdown.contains("<teff-review"));
    assert_eq!(TeffService::check_paths(&[&path], true).unwrap().code, 0);
}

#[test]
fn a03_resolve_thread_keeps_history_and_accepts_commit_and_checks() {
    let dir = tempdir().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    let (path, view) = write_repo_doc(&repo, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let id = view.discussions[0].id.clone();
    let view = TeffService::reply(
        &path,
        &view.content_token,
        &ReplyRequest {
            actor: "bob".to_owned(),
            discussion_id: id.clone(),
            body: "Reply".to_owned(),
        },
    )
    .unwrap();
    let view = TeffService::resolve(
        &path,
        &view.content_token,
        &ResolveRequest {
            actor: "alice".to_owned(),
            discussion_id: id.clone(),
        },
    )
    .unwrap();
    let discussion = find_discussion(&view, &id);
    assert_eq!(discussion.thread_status, "resolved");
    assert!(discussion.marker_span.is_some());
    assert!(discussion.definition_span.is_some());
    assert!(
        discussion
            .events
            .iter()
            .any(|event| event.kind == "resolve")
    );
    assert!(
        discussion
            .events
            .iter()
            .any(|event| event.kind == "reply" && event.text.as_deref() == Some("Reply"))
    );
    for strict in [false, true] {
        assert_eq!(TeffService::check_paths(&[&path], strict).unwrap().code, 0);
    }
    let commit = commit_document(&repo, "doc.md", &view.content_token, None, "resolved");
    assert_commit_signed(&repo, &commit);
    assert!(TeffService::git_status(&repo).unwrap().clean);
}

#[test]
fn a04_unseen_same_thread_reply_reopens_after_resolution() {
    let dir = tempdir().expect("tempdir");
    let (path, view) = write_doc(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let id = view.discussions[0].id.clone();
    let view = TeffService::reply(
        &path,
        &view.content_token,
        &ReplyRequest {
            actor: "bob".to_owned(),
            discussion_id: id.clone(),
            body: "first reply".to_owned(),
        },
    )
    .unwrap();
    let view = TeffService::resolve(
        &path,
        &view.content_token,
        &ResolveRequest {
            actor: "alice".to_owned(),
            discussion_id: id.clone(),
        },
    )
    .unwrap();
    assert_eq!(find_discussion(&view, &id).thread_status, "resolved");

    let view = TeffService::reply(
        &path,
        &view.content_token,
        &ReplyRequest {
            actor: "carol".to_owned(),
            discussion_id: id.clone(),
            body: "unseen follow-up".to_owned(),
        },
    )
    .unwrap();
    let discussion = find_discussion(&view, &id);
    assert_eq!(discussion.thread_status, "reopened");
    assert!(
        discussion
            .events
            .iter()
            .any(|event| event.kind == "resolve")
    );
    assert!(
        discussion
            .events
            .iter()
            .any(|event| event.text.as_deref() == Some("unseen follow-up"))
    );
    assert_eq!(TeffService::check_paths(&[&path], true).unwrap().code, 0);
}

#[test]
fn a05_other_thread_reply_preserves_resolved_shared_occurrence() {
    let dir = tempdir().expect("tempdir");
    let (path, view) = write_doc(&dir, "shared.md", SHARED_OCCURRENCE);
    assert_eq!(view.discussions.len(), 2);
    assert_eq!(
        view.discussions[0].occurrence,
        view.discussions[1].occurrence
    );
    let first_id = view.discussions[0].id.clone();
    let second_id = view.discussions[1].id.clone();
    let view = TeffService::resolve(
        &path,
        &view.content_token,
        &ResolveRequest {
            actor: "alice".to_owned(),
            discussion_id: first_id.clone(),
        },
    )
    .unwrap();
    let first_root = find_discussion(&view, &first_id).root.clone().unwrap();
    let raw_before = fs::read(&path).unwrap();
    let first_segment = definition_segment(&raw_before, &first_id);

    let view = TeffService::reply(
        &path,
        &view.content_token,
        &ReplyRequest {
            actor: "bob".to_owned(),
            discussion_id: second_id.clone(),
            body: "reply to second".to_owned(),
        },
    )
    .unwrap();
    let first = find_discussion(&view, &first_id);
    let second = find_discussion(&view, &second_id);
    assert_eq!(first.thread_status, "resolved");
    assert_eq!(first.root, Some(first_root));
    assert_eq!(second.thread_status, "open");
    assert!(
        second
            .events
            .iter()
            .any(|event| event.text.as_deref() == Some("reply to second"))
    );
    let raw_after = fs::read(&path).unwrap();
    assert_eq!(definition_segment(&raw_after, &first_id), first_segment);
    assert_eq!(TeffService::check_paths(&[&path], true).unwrap().code, 0);
}

#[test]
fn a06_create_pending_suggestion_without_body_change() {
    let dir = tempdir().expect("tempdir");
    let (path, view) = write_doc(&dir, "doc.md", b"Hello world\n");
    let view = TeffService::add_suggestion(
        &path,
        &view.content_token,
        &AddSuggestionRequest {
            actor: "alice".to_owned(),
            start: 0,
            end: 5,
            replacement: "Hi".to_owned(),
            reason: "shorter".to_owned(),
            comment: Some("Please review".to_owned()),
        },
    )
    .expect("add suggestion");
    assert_eq!(view.body.trim_end_matches('\n'), "Hello world");
    assert!(view.valid);
    assert_eq!(view.discussions.len(), 1);
    let discussion = &view.discussions[0];
    assert_eq!(discussion.thread_status, "open");
    assert!(
        discussion
            .events
            .iter()
            .any(|event| event.kind == "comment")
    );
    assert!(
        discussion
            .events
            .iter()
            .any(|event| event.kind == "propose")
    );
    assert_eq!(discussion.proposals.len(), 1);
    assert_eq!(discussion.proposals[0].verdict, "pending");
    for strict in [false, true] {
        assert_eq!(TeffService::check_paths(&[&path], strict).unwrap().code, 0);
    }
}

#[test]
fn a07_revised_suggestion_does_not_inherit_decision_state() {
    let dir = tempdir().expect("tempdir");
    let (path, view) = write_doc(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let id = view.discussions[0].id.clone();
    let view = suggest(&path, &view.content_token, &id, "Hi", "short");
    let v1 = view.discussions[0].proposals[0].version.id.clone();
    let view = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "alice".to_owned(),
            discussion_id: id.clone(),
            version_id: v1.clone(),
            decision: DecisionChoice::Reject,
            seen_versions: Vec::new(),
        },
    )
    .expect("reject v1");
    let view = suggest(&path, &view.content_token, &id, "Hey", "alternate");
    let discussion = find_discussion(&view, &id);
    assert_eq!(discussion.proposals.len(), 2);
    let first = discussion
        .proposals
        .iter()
        .find(|proposal| proposal.version.id == v1)
        .unwrap();
    let second = discussion
        .proposals
        .iter()
        .find(|proposal| proposal.version.id != v1)
        .unwrap();
    assert_ne!(first.version.id, second.version.id);
    assert_eq!(first.verdict, "rejected");
    assert!(first.rejected);
    assert_eq!(second.verdict, "pending");
    assert!(!second.rejected);
    assert_eq!(view.body.trim_end_matches('\n'), "Hello world");
    assert_eq!(TeffService::check_paths(&[&path], true).unwrap().code, 0);
}

#[test]
fn a08_accept_supersedes_alternatives_and_applies_once() {
    let dir = tempdir().expect("tempdir");
    let (path, view) = write_doc(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let first_id = view.discussions[0].id.clone();
    let view = comment(&path, &view.content_token, 6, 11, "World");
    let second_id = view
        .discussions
        .iter()
        .find(|discussion| discussion.id != first_id)
        .unwrap()
        .id
        .clone();
    let second_before = find_discussion(&view, &second_id).clone();
    let view = suggest(&path, &view.content_token, &first_id, "Hi", "short");
    let v1 = find_discussion(&view, &first_id).proposals[0]
        .version
        .id
        .clone();
    let view = suggest(&path, &view.content_token, &first_id, "Hey", "alternate");
    let v2 = find_discussion(&view, &first_id)
        .proposals
        .iter()
        .find(|proposal| proposal.version.id != v1)
        .unwrap()
        .version
        .id
        .clone();
    let view = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "alice".to_owned(),
            discussion_id: first_id.clone(),
            version_id: v1.clone(),
            decision: DecisionChoice::Accept,
            seen_versions: vec![v2.clone()],
        },
    )
    .expect("accept v1");
    let discussion = find_discussion(&view, &first_id);
    let accepted = discussion
        .proposals
        .iter()
        .find(|proposal| proposal.version.id == v1)
        .unwrap();
    let superseded = discussion
        .proposals
        .iter()
        .find(|proposal| proposal.version.id == v2)
        .unwrap();
    assert_eq!(accepted.verdict, "accepted");
    assert!(superseded.superseded);
    assert_eq!(superseded.verdict, "pending");
    assert!(!superseded.rejected);

    let view = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest {
            discussion_id: first_id.clone(),
        },
    )
    .expect("apply once");
    assert!(view.body.starts_with("Hi world\n"));
    let first = find_discussion(&view, &first_id);
    let second = find_discussion(&view, &second_id);
    assert_eq!(first.anchor.marker_endpoint, 2);
    assert_eq!(second.anchor.marker_endpoint, 8);
    assert_eq!(second.root, second_before.root);
    assert_eq!(second.events, second_before.events);
    assert!(first.synced && second.synced && view.valid);
    let after_first = fs::read(&path).unwrap();
    let view = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest {
            discussion_id: first_id,
        },
    )
    .expect("idempotent second apply");
    assert!(view.body.starts_with("Hi world\n"));
    assert_eq!(fs::read(&path).unwrap(), after_first);
    assert_eq!(TeffService::check_paths(&[&path], true).unwrap().code, 0);
}

#[test]
fn a09_reject_records_decision_without_body_effect() {
    let dir = tempdir().expect("tempdir");
    let (path, view) = write_doc(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let id = view.discussions[0].id.clone();
    let view = suggest(&path, &view.content_token, &id, "Hi", "short");
    let version = view.discussions[0].proposals[0].version.id.clone();
    let view = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "alice".to_owned(),
            discussion_id: id.clone(),
            version_id: version,
            decision: DecisionChoice::Reject,
            seen_versions: Vec::new(),
        },
    )
    .expect("reject");
    let discussion = find_discussion(&view, &id);
    assert_eq!(discussion.proposals[0].verdict, "rejected");
    assert!(discussion.proposals[0].rejected);
    assert!(
        discussion
            .events
            .iter()
            .any(|event| { event.kind == "decide" && event.decision.as_deref() == Some("reject") })
    );
    assert_eq!(view.body.trim_end_matches('\n'), "Hello world");
    let before = fs::read(&path).unwrap();
    let error = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest { discussion_id: id },
    )
    .expect_err("rejected proposal cannot apply");
    assert!(matches!(
        error,
        ServiceError::Domain(DomainError::Refused(RefusalReason::NoAcceptedEffect { .. }))
    ));
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(TeffService::check_paths(&[&path], true).unwrap().code, 0);
}

#[test]
fn a10_withdraw_records_decision_without_erasing_history() {
    let dir = tempdir().expect("tempdir");
    let (path, view) = write_doc(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let id = view.discussions[0].id.clone();
    let view = suggest(&path, &view.content_token, &id, "Hi", "short");
    let version = view.discussions[0].proposals[0].version.id.clone();
    let view = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "alice".to_owned(),
            discussion_id: id.clone(),
            version_id: version,
            decision: DecisionChoice::Withdraw,
            seen_versions: Vec::new(),
        },
    )
    .expect("withdraw");
    let discussion = find_discussion(&view, &id);
    assert!(
        discussion.events.iter().any(|event| {
            event.kind == "decide" && event.decision.as_deref() == Some("withdraw")
        })
    );
    assert!(
        discussion
            .events
            .iter()
            .any(|event| event.kind == "propose")
    );
    assert_eq!(discussion.proposals[0].verdict, "withdrawn");
    assert_eq!(view.body.trim_end_matches('\n'), "Hello world");
    let before = fs::read(&path).unwrap();
    let error = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest { discussion_id: id },
    )
    .expect_err("withdrawn proposal cannot apply");
    assert!(matches!(
        error,
        ServiceError::Domain(DomainError::Refused(RefusalReason::NoAcceptedEffect { .. }))
    ));
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(TeffService::check_paths(&[&path], true).unwrap().code, 0);
}

#[test]
fn a11_acceptance_is_confined_to_its_exact_version() {
    let dir = tempdir().expect("tempdir");
    let (path, view) = write_doc(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let id = view.discussions[0].id.clone();
    let view = suggest(&path, &view.content_token, &id, "Hi", "short");
    let version = view.discussions[0].proposals[0].version.id.clone();
    let view = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "alice".to_owned(),
            discussion_id: id.clone(),
            version_id: version,
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .expect("accept v1");
    let old_token = view.content_token.clone();
    let view = TeffService::direct_edit(
        &path,
        &old_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 5,
                replacement: b"Howdy".to_vec(),
            }],
        },
    )
    .expect("target changed");
    let before = fs::read(&path).unwrap();

    let stale = TeffService::apply_accepted(
        &path,
        &old_token,
        &ApplyAcceptedRequest {
            discussion_id: id.clone(),
        },
    )
    .expect_err("stale token refused");
    assert!(matches!(stale, ServiceError::StaleContentToken { .. }));
    assert_eq!(fs::read(&path).unwrap(), before);

    let desync = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest {
            discussion_id: id.clone(),
        },
    )
    .expect_err("desync refused");
    assert!(matches!(
        desync,
        ServiceError::Domain(DomainError::Refused(
            RefusalReason::DesynchronizedTarget { .. }
        ))
    ));
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(TeffService::check_paths(&[&path], false).unwrap().code, 0);
    assert_eq!(TeffService::check_paths(&[&path], true).unwrap().code, 1);

    let view = TeffService::reattach(
        &path,
        &view.content_token,
        &ReattachRequest {
            actor: "alice".to_owned(),
            discussion_id: id.clone(),
            start: 0,
            end: 5,
            reason: "reattach to new target".to_owned(),
        },
    )
    .expect("reattach");
    let before_apply = fs::read(&path).unwrap();
    let error = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest {
            discussion_id: id.clone(),
        },
    )
    .expect_err("old acceptance does not carry over");
    assert!(matches!(
        error,
        ServiceError::Domain(DomainError::Refused(RefusalReason::NoAcceptedEffect { .. }))
    ));
    assert_eq!(fs::read(&path).unwrap(), before_apply);
    let view = suggest(&path, &view.content_token, &id, "Hey", "fresh decision");
    let discussion = find_discussion(&view, &id);
    assert_eq!(discussion.proposals.len(), 2);
    assert!(
        discussion
            .proposals
            .iter()
            .any(|proposal| proposal.verdict == "pending")
    );
    assert_eq!(view.body.trim_end_matches('\n'), "Howdy world");
}

#[test]
fn a12_overlapping_discussions_remain_independent() {
    let dir = tempdir().expect("tempdir");
    let (path, view) = write_doc(&dir, "doc.md", b"aa bb cc\n");
    let view = comment(&path, &view.content_token, 0, 5, "first");
    let first_id = view.discussions[0].id.clone();
    let first_root = view.discussions[0].root.clone().unwrap();
    let view = comment(&path, &view.content_token, 3, 8, "second");
    let second_id = view
        .discussions
        .iter()
        .find(|discussion| discussion.id != first_id)
        .unwrap()
        .id
        .clone();
    let second_before = find_discussion(&view, &second_id).clone();
    let raw_before = fs::read(&path).unwrap();
    let second_segment = definition_segment(&raw_before, &second_id);

    let view = TeffService::reply(
        &path,
        &view.content_token,
        &ReplyRequest {
            actor: "bob".to_owned(),
            discussion_id: first_id.clone(),
            body: "overlap reply".to_owned(),
        },
    )
    .expect("reply first");
    let first = find_discussion(&view, &first_id);
    let second = find_discussion(&view, &second_id);
    assert_ne!(first.root, Some(first_root));
    assert_eq!(second.root, second_before.root);
    assert_eq!(second.events, second_before.events);
    assert_eq!(view.body.trim_end_matches('\n'), "aa bb cc");
    let raw_after = fs::read(&path).unwrap();
    assert_eq!(definition_segment(&raw_after, &second_id), second_segment);
    assert_eq!(view.discussions.len(), 2);
    assert!(view.valid);
    assert_eq!(TeffService::check_paths(&[&path], true).unwrap().code, 0);
}

#[test]
fn a26_raw_preservation_and_public_markdown_view() {
    let dir = tempdir().expect("tempdir");
    let original = "Intro[^note] with selected text.\n\n[^note]: Ordinary note.\n";
    let (path, view) = write_doc(&dir, "doc.md", original.as_bytes());
    let start = original.find("selected").unwrap();
    let end = start + "selected".len();
    let view = comment(&path, &view.content_token, start, end, "Keep this");
    let discussion = &view.discussions[0];
    let root = discussion.root.clone().unwrap();
    let expected_sha1 = discussion.anchor.expected_sha1.clone();
    assert_eq!(
        view.body.trim_end_matches('\n'),
        original.trim_end_matches('\n')
    );
    assert_eq!(view.discussions.len(), 1);
    assert!(
        view.public_markdown
            .contains(&format!("[^teff-{}]", discussion.id))
    );
    assert!(view.public_markdown.contains("Keep this"));
    assert!(view.public_markdown.contains("[^note]: Ordinary note."));
    assert!(!view.public_markdown.contains("<teff-review"));
    assert!(!view.public_markdown.contains("<details>"));
    assert!(!view.public_markdown.contains("Teff metadata"));

    let raw_before = fs::read(&path).unwrap();
    let reopened = TeffService::open_document(&path).unwrap();
    assert_eq!(reopened.public_markdown, view.public_markdown);
    assert_eq!(reopened.body, view.body);
    assert_eq!(fs::read(&path).unwrap(), raw_before);

    let raw_text = String::from_utf8(raw_before.clone()).unwrap();
    let edited = raw_text.replacen("Intro", "Preamble", 1);
    fs::write(&path, edited.as_bytes()).unwrap();
    let viewed = TeffService::open_document(&path).unwrap();
    assert!(viewed.valid);
    let after = &viewed.discussions[0];
    assert_eq!(after.root, Some(root));
    assert_eq!(after.anchor.expected_sha1, expected_sha1);
    assert!(after.synced);
    assert_eq!(after.health, "clean");
    assert!(
        viewed
            .body
            .starts_with("Preamble[^note] with selected text.")
    );
    assert!(viewed.body.contains("[^note]: Ordinary note."));
    assert_eq!(
        definition_segment(edited.as_bytes(), &after.id),
        definition_segment(&raw_before, &after.id)
    );
    assert!(!viewed.public_markdown.contains("<teff-review"));
    assert_eq!(TeffService::check_paths(&[&path], true).unwrap().code, 0);
}
