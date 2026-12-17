use std::fs;
use std::path::{Path, PathBuf};

use teff_service::{
    AddCommentRequest, AddSuggestionRequest, BodyEdit, ContentToken, DecideRequest, DecisionChoice,
    DirectEditRequest, DocumentView, ReplyRequest, ResolveRequest, ReviewRequest, ReviewStep,
    SuggestRequest, TeffService,
};
use tempfile::TempDir;

fn write_file(dir: &TempDir, name: &str, bytes: &[u8]) -> (PathBuf, DocumentView) {
    let path = dir.path().join(name);
    fs::write(&path, bytes).expect("write document");
    let view = TeffService::open_document(&path).expect("open document");
    (path, view)
}

fn comment(
    path: &Path,
    token: &ContentToken,
    start: usize,
    end: usize,
    text: &str,
) -> DocumentView {
    TeffService::add_comment(
        path,
        token,
        &AddCommentRequest {
            actor: "alice".to_owned(),
            start,
            end,
            text: text.to_owned(),
        },
    )
    .expect("add comment")
}

fn suggestion(
    path: &Path,
    token: &ContentToken,
    actor: &str,
    start: usize,
    end: usize,
    replacement: &str,
) -> (DocumentView, String, String) {
    let view = TeffService::add_suggestion(
        path,
        token,
        &AddSuggestionRequest {
            actor: actor.to_owned(),
            start,
            end,
            replacement: replacement.to_owned(),
            reason: String::new(),
            comment: None,
        },
    )
    .expect("add suggestion");
    let thread = view
        .discussions
        .iter()
        .find(|discussion| {
            discussion
                .proposals
                .iter()
                .any(|proposal| proposal.version.effect == replacement)
        })
        .expect("suggestion discussion");
    let version = thread.proposals[0].version.id.clone();
    let discussion_id = thread.id.clone();
    (view, discussion_id, version)
}

fn review(
    path: &Path,
    token: &ContentToken,
    actor: &str,
    steps: Vec<ReviewStep>,
    preview: bool,
) -> Result<DocumentView, teff_service::ServiceError> {
    TeffService::review(
        path,
        token,
        &ReviewRequest {
            actor: actor.to_owned(),
            steps,
            preview,
        },
    )
}

#[test]
fn review_request_deserializes_contract_json() {
    let json = r#"{
        "actor": "alice",
        "preview": true,
        "steps": [
            {"kind":"accept","discussion_id":"d","version_id":"v"},
            {"kind":"reject","discussion_id":"d","version_id":"v"},
            {"kind":"apply","discussion_id":"d","version_id":"v"},
            {"kind":"withdraw","discussion_id":"d","version_id":"v"},
            {"kind":"revise","discussion_id":"d","version_id":"v","replacement":"Hi\nthere"},
            {"kind":"edit","discussion_id":"d","event_id":"e","value":"new\ntext"},
            {"kind":"delete","discussion_id":"d","event_id":"e","value":""},
            {"kind":"react","discussion_id":"d","event_id":"e","value":"👍"},
            {"kind":"assign","discussion_id":"d","event_id":"e","value":"Bob"}
        ]
    }"#;
    let request: ReviewRequest = serde_json::from_str(json).expect("parse review request");
    assert_eq!(request.actor, "alice");
    assert!(request.preview);
    assert_eq!(
        request.steps,
        vec![
            ReviewStep::Accept {
                discussion_id: "d".to_owned(),
                version_id: "v".to_owned(),
            },
            ReviewStep::Reject {
                discussion_id: "d".to_owned(),
                version_id: "v".to_owned(),
            },
            ReviewStep::Apply {
                discussion_id: "d".to_owned(),
                version_id: "v".to_owned(),
            },
            ReviewStep::Withdraw {
                discussion_id: "d".to_owned(),
                version_id: "v".to_owned(),
            },
            ReviewStep::Revise {
                discussion_id: "d".to_owned(),
                version_id: "v".to_owned(),
                replacement: "Hi\nthere".to_owned(),
            },
            ReviewStep::Edit {
                discussion_id: "d".to_owned(),
                event_id: "e".to_owned(),
                value: "new\ntext".to_owned(),
            },
            ReviewStep::Delete {
                discussion_id: "d".to_owned(),
                event_id: "e".to_owned(),
                value: String::new(),
            },
            ReviewStep::React {
                discussion_id: "d".to_owned(),
                event_id: "e".to_owned(),
                value: "👍".to_owned(),
            },
            ReviewStep::Assign {
                discussion_id: "d".to_owned(),
                event_id: "e".to_owned(),
                value: "Bob".to_owned(),
            },
        ]
    );
}

#[test]
fn footer_separator_is_not_projected_into_body() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let (first, _, _) = suggestion(&path, &view.content_token, "alice", 0, 5, "Hi");
    assert_eq!(first.body, "Hello world\n");
    let raw_after_first = fs::read_to_string(&path).expect("raw after first");
    assert!(raw_after_first.contains(" world\n\n[^teff-"));
    let (second, _, _) = suggestion(&path, &first.content_token, "bob", 6, 11, "there");
    assert_eq!(second.body, "Hello world\n");
    let raw_after_second = fs::read_to_string(&path).expect("raw after second");
    assert_eq!(
        raw_after_second.matches("\n\n[^teff-").count(),
        raw_after_first.matches("\n\n[^teff-").count() + 1
    );
    let reloaded = TeffService::reload_document(&path).expect("reload");
    assert_eq!(reloaded.body, "Hello world\n");
    assert_eq!(
        fs::read_to_string(&path).expect("raw after reload"),
        raw_after_second
    );

    let (path_without_newline, no_newline_view) = write_file(&dir, "no-newline.md", b"Hello world");
    let (with_generated_footer, _, _) = suggestion(
        &path_without_newline,
        &no_newline_view.content_token,
        "alice",
        0,
        5,
        "Hi",
    );
    // Canonical encoding cannot distinguish body "Hello world" + "\n\n" footer
    // padding from body "Hello world\n" + "\n"; the canonical body keeps one
    // trailing newline and raw roundtrip remains exact.
    assert_eq!(with_generated_footer.body, "Hello world\n");
    let raw = fs::read(&path_without_newline).expect("raw");
    let reparsed = teff_format::Document::parse(&raw);
    assert_eq!(reparsed.body(), b"Hello world\n");
    assert_eq!(reparsed.to_bytes(), raw);
}

#[test]
fn review_accept_applies_resolves_and_preview_does_not_write() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let (view, discussion_id, version_id) =
        suggestion(&path, &view.content_token, "alice", 0, 5, "Hi");
    let before = fs::read(&path).expect("read before preview");

    let preview = review(
        &path,
        &view.content_token,
        "bob",
        vec![ReviewStep::Accept {
            discussion_id: discussion_id.clone(),
            version_id: version_id.clone(),
        }],
        true,
    )
    .expect("preview accept");
    assert_eq!(preview.body.trim_end_matches('\n'), "Hi world");
    assert_eq!(preview.discussions[0].thread_status, "resolved");
    assert_eq!(fs::read(&path).expect("read after preview"), before);
    let reloaded = TeffService::reload_document(&path).expect("reload after preview");
    assert_eq!(reloaded.body.trim_end_matches('\n'), "Hello world");
    assert_eq!(reloaded.discussions[0].proposals[0].verdict, "pending");

    let accepted = review(
        &path,
        &view.content_token,
        "bob",
        vec![ReviewStep::Accept {
            discussion_id: discussion_id.clone(),
            version_id,
        }],
        false,
    )
    .expect("accept");
    assert_eq!(accepted.body.trim_end_matches('\n'), "Hi world");
    assert_eq!(accepted.discussions[0].thread_status, "resolved");
    assert!(
        accepted.discussions[0]
            .events
            .iter()
            .any(|event| event.kind == "resolve")
    );
}

#[test]
fn review_reject_keeps_alternatives_then_accept_resolves() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let (view, discussion_id, version_one) =
        suggestion(&path, &view.content_token, "alice", 0, 5, "Hi");
    let view = TeffService::suggest(
        &path,
        &view.content_token,
        &SuggestRequest {
            actor: "dave".to_owned(),
            discussion_id: discussion_id.clone(),
            replacement: "Hello!".to_owned(),
            reason: String::new(),
        },
    )
    .expect("second version");
    let thread = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .expect("thread");
    let version_two = thread
        .proposals
        .iter()
        .find(|proposal| proposal.version.id != version_one)
        .expect("second version id")
        .version
        .id
        .clone();
    let version_one = thread
        .proposals
        .iter()
        .find(|proposal| proposal.version.id == version_one)
        .expect("first version id")
        .version
        .id
        .clone();

    let rejected = review(
        &path,
        &view.content_token,
        "eve",
        vec![ReviewStep::Reject {
            discussion_id: discussion_id.clone(),
            version_id: version_one,
        }],
        false,
    )
    .expect("reject first");
    let thread = rejected
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .unwrap();
    assert_eq!(thread.thread_status, "open");
    assert_eq!(rejected.body.trim_end_matches('\n'), "Hello world");

    let accepted = review(
        &path,
        &rejected.content_token,
        "eve",
        vec![ReviewStep::Accept {
            discussion_id: discussion_id.clone(),
            version_id: version_two,
        }],
        false,
    )
    .expect("accept second");
    assert_eq!(accepted.body.trim_end_matches('\n'), "Hello! world");
    let thread = accepted
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .unwrap();
    assert_eq!(thread.thread_status, "resolved");
}

#[test]
fn review_accept_failure_is_atomic_and_leaves_approval_unwritten() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 1, 3, "Nested");
    let (view, discussion_id, version_id) =
        suggestion(&path, &view.content_token, "alice", 0, 5, "Hi");
    let before = fs::read(&path).expect("read before");
    let error = review(
        &path,
        &view.content_token,
        "bob",
        vec![ReviewStep::Accept {
            discussion_id: discussion_id.clone(),
            version_id: version_id.clone(),
        }],
        false,
    )
    .expect_err("nested anchor blocks apply");
    assert!(matches!(
        error,
        teff_service::ServiceError::Domain(_) | teff_service::ServiceError::InvalidInput(_)
    ));
    assert_eq!(fs::read(&path).expect("read after"), before);
    let reloaded = TeffService::reload_document(&path).expect("reload");
    let thread = reloaded
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .unwrap();
    assert_eq!(thread.proposals[0].verdict, "pending");
    assert_eq!(reloaded.body.trim_end_matches('\n'), "Hello world");
}

#[test]
fn review_revise_withdraws_previous_version_and_guards_author() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let (view, discussion_id, version_id) =
        suggestion(&path, &view.content_token, "alice", 0, 5, "Hi");
    let before = fs::read(&path).expect("read before");
    let error = review(
        &path,
        &view.content_token,
        "bob",
        vec![ReviewStep::Revise {
            discussion_id: discussion_id.clone(),
            version_id: version_id.clone(),
            replacement: "Hey".to_owned(),
        }],
        false,
    )
    .expect_err("non-author revise must fail");
    assert!(matches!(error, teff_service::ServiceError::InvalidInput(_)));
    assert_eq!(fs::read(&path).expect("read after"), before);

    let revised = review(
        &path,
        &view.content_token,
        "alice",
        vec![ReviewStep::Revise {
            discussion_id: discussion_id.clone(),
            version_id: version_id.clone(),
            replacement: "Howdy".to_owned(),
        }],
        false,
    )
    .expect("revise");
    assert_eq!(revised.body.trim_end_matches('\n'), "Hello world");
    let thread = revised
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .unwrap();
    assert_eq!(thread.thread_status, "open");
    assert_eq!(thread.proposals.len(), 2);
    let old = thread
        .proposals
        .iter()
        .find(|proposal| proposal.version.id == version_id)
        .unwrap();
    assert_eq!(old.verdict, "withdrawn");
    let new = thread
        .proposals
        .iter()
        .find(|proposal| proposal.version.id != version_id)
        .unwrap();
    assert_eq!(new.verdict, "pending");
    assert_eq!(new.version.effect, "Howdy");
    assert!(!thread.events.iter().any(|event| event.kind == "resolve"));

    let resolved = review(
        &path,
        &revised.content_token,
        "bob",
        vec![ReviewStep::Withdraw {
            discussion_id: discussion_id.clone(),
            version_id: new.version.id.clone(),
        }],
        false,
    )
    .expect("withdraw remaining proposal");
    let thread = resolved
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .unwrap();
    assert_eq!(thread.thread_status, "resolved");
}

#[test]
fn review_apply_handles_legacy_approved_exact_proposal() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let (view, discussion_id, version_id) =
        suggestion(&path, &view.content_token, "alice", 0, 5, "Hi");
    let approved = TeffService::decide(
        &path,
        &view.content_token,
        &DecideRequest {
            actor: "bob".to_owned(),
            discussion_id: discussion_id.clone(),
            version_id: version_id.clone(),
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .expect("legacy approve");
    assert_eq!(approved.body.trim_end_matches('\n'), "Hello world");
    assert_eq!(approved.discussions[0].thread_status, "open");

    let applied = review(
        &path,
        &approved.content_token,
        "bob",
        vec![ReviewStep::Apply {
            discussion_id: discussion_id.clone(),
            version_id: version_id.clone(),
        }],
        false,
    )
    .expect("apply legacy approval");
    assert_eq!(applied.body.trim_end_matches('\n'), "Hi world");
    assert_eq!(applied.discussions[0].thread_status, "resolved");

    let again = review(
        &path,
        &applied.content_token,
        "bob",
        vec![ReviewStep::Apply {
            discussion_id: discussion_id.clone(),
            version_id: version_id.clone(),
        }],
        false,
    )
    .expect("idempotent apply");
    assert_eq!(again.body.trim_end_matches('\n'), "Hi world");
    assert_eq!(again.content_token, applied.content_token);
}

#[test]
fn review_message_actions_store_metadata_and_sync_summaries() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Helo");
    let discussion_id = view.discussions[0].id.clone();
    let message_id = view.discussions[0].events[0].id.clone();

    let before = fs::read(&path).expect("read before message edit");
    let error = review(
        &path,
        &view.content_token,
        "bob",
        vec![ReviewStep::Edit {
            discussion_id: discussion_id.clone(),
            event_id: message_id.clone(),
            value: "Hijacked".to_owned(),
        }],
        false,
    )
    .expect_err("non-author edit must fail");
    assert!(matches!(error, teff_service::ServiceError::InvalidInput(_)));
    assert_eq!(fs::read(&path).expect("read after failed edit"), before);

    let edited = review(
        &path,
        &view.content_token,
        "alice",
        vec![
            ReviewStep::Edit {
                discussion_id: discussion_id.clone(),
                event_id: message_id.clone(),
                value: "First line\nSecond line".to_owned(),
            },
            ReviewStep::React {
                discussion_id: discussion_id.clone(),
                event_id: message_id.clone(),
                value: "👍".to_owned(),
            },
            ReviewStep::Assign {
                discussion_id: discussion_id.clone(),
                event_id: message_id.clone(),
                value: "Bob".to_owned(),
            },
            ReviewStep::Assign {
                discussion_id: discussion_id.clone(),
                event_id: message_id.clone(),
                value: String::new(),
            },
        ],
        false,
    )
    .expect("edit react assign");
    let thread = &edited.discussions[0];
    assert_eq!(thread.thread_status, "open");
    assert!(thread.summary.contains("First line Second line"));
    assert!(!thread.summary.contains('\n'));
    assert!(!edited.public_markdown.contains("First line\nSecond line"));
    assert!(edited.public_markdown.contains("First line Second line"));
    let actions = thread
        .events
        .iter()
        .filter(|event| {
            event
                .attributes
                .iter()
                .any(|attribute| attribute.name == "action")
        })
        .collect::<Vec<_>>();
    assert_eq!(actions.len(), 4);
    assert_eq!(actions[0].kind, "activity");
    assert_eq!(actions[0].text, None);
    assert_eq!(actions[0].actor.as_deref(), Some("alice"));
    fn attr<'a>(event: &'a teff_service::EventView, name: &str) -> Option<&'a str> {
        event
            .attributes
            .iter()
            .find(|attribute| attribute.name == name)
            .map(|attribute| attribute.value.as_str())
    }
    assert_eq!(attr(actions[0], "action"), Some("edit"));
    assert_eq!(attr(actions[0], "message_id"), Some(message_id.as_str()));
    assert_eq!(attr(actions[0], "value"), Some("First line\nSecond line"));
    assert_eq!(attr(actions[1], "action"), Some("react"));
    assert_eq!(attr(actions[1], "value"), Some("👍"));
    assert_eq!(attr(actions[2], "action"), Some("assign"));
    assert_eq!(attr(actions[2], "value"), Some("Bob"));
    assert_eq!(attr(actions[3], "value"), Some(""));

    let resolved = TeffService::resolve(
        &path,
        &edited.content_token,
        &ResolveRequest {
            actor: "bob".to_owned(),
            discussion_id: discussion_id.clone(),
        },
    )
    .expect("resolve");
    let after_resolve = review(
        &path,
        &resolved.content_token,
        "bob",
        vec![
            ReviewStep::Edit {
                discussion_id: discussion_id.clone(),
                event_id: message_id.clone(),
                value: "Edited after resolve".to_owned(),
            },
            ReviewStep::React {
                discussion_id: discussion_id.clone(),
                event_id: message_id.clone(),
                value: "✅".to_owned(),
            },
            ReviewStep::Assign {
                discussion_id: discussion_id.clone(),
                event_id: message_id.clone(),
                value: "Charlie".to_owned(),
            },
        ],
        false,
    )
    .expect_err("only author can edit after resolve");
    assert!(matches!(
        after_resolve,
        teff_service::ServiceError::InvalidInput(_)
    ));
    let after_resolve = review(
        &path,
        &resolved.content_token,
        "alice",
        vec![
            ReviewStep::Edit {
                discussion_id: discussion_id.clone(),
                event_id: message_id.clone(),
                value: "Edited after resolve".to_owned(),
            },
            ReviewStep::React {
                discussion_id: discussion_id.clone(),
                event_id: message_id.clone(),
                value: "✅".to_owned(),
            },
            ReviewStep::Assign {
                discussion_id: discussion_id.clone(),
                event_id: message_id.clone(),
                value: "Charlie".to_owned(),
            },
        ],
        false,
    )
    .expect("message actions after resolve");
    let reloaded_resolved = TeffService::reload_document(&path).expect("reload resolved");
    assert_eq!(reloaded_resolved.discussions[0].thread_status, "resolved");
    assert_eq!(after_resolve.discussions[0].thread_status, "resolved");

    let deleted = review(
        &path,
        &after_resolve.content_token,
        "alice",
        vec![ReviewStep::Delete {
            discussion_id: discussion_id.clone(),
            event_id: message_id.clone(),
            value: String::new(),
        }],
        false,
    )
    .expect("delete own message");
    let thread = &deleted.discussions[0];
    let last = thread.events.last().expect("delete event");
    assert_eq!(last.kind, "activity");
    assert_eq!(last.text, None);
    assert_eq!(attr(last, "action"), Some("delete"));
    assert_eq!(attr(last, "value"), Some(""));
    assert!(!thread.summary.contains("Edited after resolve"));
    assert!(!thread.summary.contains("Helo"));

    let second_delete = review(
        &path,
        &deleted.content_token,
        "alice",
        vec![ReviewStep::Delete {
            discussion_id,
            event_id: message_id,
            value: String::new(),
        }],
        false,
    )
    .expect_err("deleting an already deleted message must fail");
    assert!(matches!(
        second_delete,
        teff_service::ServiceError::InvalidInput(_)
    ));
}

#[test]
fn multiline_comment_reply_and_suggestion_roundtrip_without_final_newline() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world");
    assert_eq!(view.body, "Hello world");
    let view = comment(&path, &view.content_token, 0, 5, "Line one\nLine two");
    assert_eq!(view.body.trim_end_matches('\n'), "Hello world");
    let discussion_id = view.discussions[0].id.clone();
    let base_message_id = view.discussions[0].events[0].id.clone();
    assert_eq!(
        view.discussions[0].events[0].text.as_deref(),
        Some("Line one\nLine two")
    );
    assert!(!view.discussions[0].summary.contains('\n'));
    assert_eq!(view.body.trim_end_matches('\n'), "Hello world");

    let edited = review(
        &path,
        &view.content_token,
        "alice",
        vec![ReviewStep::Edit {
            discussion_id: discussion_id.clone(),
            event_id: base_message_id,
            value: "Edit A\nEdit B".to_owned(),
        }],
        false,
    )
    .expect("multiline edit");
    assert_eq!(edited.body.trim_end_matches('\n'), "Hello world");
    assert_eq!(
        edited.discussions[0]
            .events
            .iter()
            .find(|event| {
                event
                    .attributes
                    .iter()
                    .any(|attribute| attribute.name == "action" && attribute.value == "edit")
            })
            .and_then(|event| {
                event
                    .attributes
                    .iter()
                    .find(|attribute| attribute.name == "value")
                    .map(|attribute| attribute.value.as_str())
            }),
        Some("Edit A\nEdit B")
    );

    let reply = TeffService::reply(
        &path,
        &edited.content_token,
        &ReplyRequest {
            actor: "bob".to_owned(),
            discussion_id: discussion_id.clone(),
            body: "Reply A\nReply B".to_owned(),
        },
    )
    .expect("multiline reply");
    assert_eq!(reply.body.trim_end_matches('\n'), "Hello world");
    assert_eq!(
        reply.discussions[0]
            .events
            .iter()
            .find(|event| event.kind == "reply")
            .and_then(|event| event.text.as_deref()),
        Some("Reply A\nReply B")
    );
    let reloaded = TeffService::reload_document(&path).expect("reload");
    assert!(
        reloaded
            .public_markdown
            .contains("Reply by bob: Reply A Reply B")
    );

    let (suggested, suggestion_id, version_id) =
        suggestion(&path, &reply.content_token, "alice", 6, 11, "Hi\nthere");
    assert_eq!(suggested.body.trim_end_matches('\n'), "Hello world");
    let thread = suggested
        .discussions
        .iter()
        .find(|discussion| discussion.id == suggestion_id)
        .unwrap();
    assert_eq!(thread.proposals[0].version.effect, "Hi\nthere");
    assert!(!thread.summary.contains('\n'));
    let raw = fs::read_to_string(&path).expect("raw document");
    assert!(!raw.contains("Hi\nthere"));
    assert!(raw.contains("&#10;"));
    let preview = review(
        &path,
        &suggested.content_token,
        "bob",
        vec![ReviewStep::Accept {
            discussion_id: suggestion_id.clone(),
            version_id: version_id.clone(),
        }],
        true,
    )
    .expect("preview multiline suggestion");
    assert_eq!(preview.body.trim_end_matches('\n'), "Hello Hi\nthere");
    let applied = review(
        &path,
        &suggested.content_token,
        "bob",
        vec![ReviewStep::Accept {
            discussion_id: suggestion_id,
            version_id,
        }],
        false,
    )
    .expect("apply multiline suggestion");
    assert_eq!(applied.body.trim_end_matches('\n'), "Hello Hi\nthere");
}

#[test]
fn review_multi_step_request_is_atomic_and_preview_writes_nothing() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 6, 11, "Helo");
    let comment_discussion = view.discussions[0].id.clone();
    let message_id = view.discussions[0].events[0].id.clone();
    let (view, suggestion_discussion, version_id) =
        suggestion(&path, &view.content_token, "alice", 0, 5, "Hi");
    let before = fs::read(&path).expect("read before");

    let preview = review(
        &path,
        &view.content_token,
        "alice",
        vec![
            ReviewStep::Edit {
                discussion_id: comment_discussion.clone(),
                event_id: message_id.clone(),
                value: "Hello there".to_owned(),
            },
            ReviewStep::Accept {
                discussion_id: suggestion_discussion.clone(),
                version_id: version_id.clone(),
            },
        ],
        true,
    )
    .expect("preview multi-step");
    assert_eq!(preview.body.trim_end_matches('\n'), "Hi world");
    assert_eq!(fs::read(&path).expect("read after preview"), before);

    let error = review(
        &path,
        &view.content_token,
        "alice",
        vec![
            ReviewStep::Edit {
                discussion_id: comment_discussion.clone(),
                event_id: message_id.clone(),
                value: "Hello there".to_owned(),
            },
            ReviewStep::Accept {
                discussion_id: suggestion_discussion.clone(),
                version_id: "0190a5e0-0000-7000-8000-000000000000".to_owned(),
            },
        ],
        false,
    )
    .expect_err("bad second step must roll back first");
    assert!(matches!(error, teff_service::ServiceError::InvalidInput(_)));
    assert_eq!(fs::read(&path).expect("read after failure"), before);

    let applied = review(
        &path,
        &view.content_token,
        "alice",
        vec![
            ReviewStep::Edit {
                discussion_id: comment_discussion.clone(),
                event_id: message_id.clone(),
                value: "Hello there".to_owned(),
            },
            ReviewStep::Accept {
                discussion_id: suggestion_discussion,
                version_id,
            },
        ],
        false,
    )
    .expect("apply multi-step");
    assert_eq!(applied.body.trim_end_matches('\n'), "Hi world");
    let comment = applied
        .discussions
        .iter()
        .find(|discussion| discussion.id == comment_discussion)
        .unwrap();
    assert!(comment.summary.contains("Hello there"));
}

#[test]
fn desktop_direct_edit_keeps_comment_anchors_attached() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let discussion_id = view.discussions[0].id.clone();
    let original_sha = view.discussions[0].anchor.expected_sha1.clone();

    let at_end = TeffService::desktop_direct_edit(
        &path,
        &view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 5,
                end: 5,
                replacement: b"!".to_vec(),
            }],
        },
    )
    .expect("desktop insert at end");
    assert_eq!(at_end.body.trim_end_matches('\n'), "Hello! world");
    let thread = at_end
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .unwrap();
    assert!(thread.synced);
    assert_eq!(thread.health, "clean");
    assert_eq!(thread.anchor.marker_endpoint, 5);
    assert_eq!(thread.anchor.byte_length, 5);
    assert_eq!(thread.anchor.expected_sha1, original_sha);

    let inside = TeffService::desktop_direct_edit(
        &path,
        &at_end.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 2,
                end: 3,
                replacement: b"LL".to_vec(),
            }],
        },
    )
    .expect("desktop edit inside comment");
    assert_eq!(inside.body.trim_end_matches('\n'), "HeLLlo! world");
    let thread = inside
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .unwrap();
    assert!(thread.synced);
    assert_eq!(thread.health, "clean");
    assert_eq!(thread.anchor.marker_endpoint, 6);
    assert_eq!(thread.anchor.byte_length, 6);
    assert_eq!(
        &inside.body[thread.anchor.marker_endpoint - thread.anchor.byte_length
            ..thread.anchor.marker_endpoint],
        "HeLLlo"
    );
}

#[test]
fn desktop_direct_edit_anchor_at_quote_start_end_and_marker_boundary() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = TeffService::add_comment(
        &path,
        &view.content_token,
        &AddCommentRequest {
            actor: "alice".to_owned(),
            start: 6,
            end: 11,
            text: "Quote".to_owned(),
        },
    )
    .expect("comment on world");
    assert_eq!(view.body, "Hello world\n");
    let discussion_id = view.discussions[0].id.clone();
    let original_sha = view.discussions[0].anchor.expected_sha1.clone();

    let at_start = TeffService::desktop_direct_edit(
        &path,
        &view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 6,
                end: 6,
                replacement: b"X".to_vec(),
            }],
        },
    )
    .expect("insert at quote start");
    assert_eq!(at_start.body, "Hello Xworld\n");
    let thread = at_start
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .unwrap();
    assert!(thread.synced);
    assert_eq!(thread.anchor.marker_endpoint, 12);
    assert_eq!(thread.anchor.byte_length, 5);
    assert_eq!(thread.anchor.expected_sha1, original_sha);

    let at_end = TeffService::desktop_direct_edit(
        &path,
        &at_start.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 12,
                end: 12,
                replacement: b"!".to_vec(),
            }],
        },
    )
    .expect("insert at quote end");
    assert_eq!(at_end.body, "Hello Xworld!\n");
    let thread = at_end
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .unwrap();
    assert!(thread.synced);
    assert_eq!(thread.anchor.marker_endpoint, 12);
    assert_eq!(thread.anchor.byte_length, 5);
    assert_eq!(thread.anchor.expected_sha1, original_sha);

    let edit_ending_at_marker = TeffService::desktop_direct_edit(
        &path,
        &at_end.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 7,
                end: 12,
                replacement: b"planet".to_vec(),
            }],
        },
    )
    .expect("edit ending exactly at marker");
    assert_eq!(edit_ending_at_marker.body, "Hello Xplanet!\n");
    let thread = edit_ending_at_marker
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .unwrap();
    assert!(thread.synced);
    assert_eq!(thread.anchor.marker_endpoint, 13);
    assert_eq!(thread.anchor.byte_length, 6);
    assert_eq!(
        &edit_ending_at_marker.body[thread.anchor.marker_endpoint - thread.anchor.byte_length
            ..thread.anchor.marker_endpoint],
        "planet"
    );
}

#[test]
fn desktop_direct_edit_leaves_stale_and_pending_targets_unmoved() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Stale");
    let stale_id = view.discussions[0].id.clone();
    let stale_before = view.discussions[0].anchor.clone();
    let stale_view = TeffService::direct_edit(
        &path,
        &view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 5,
                replacement: b"Howdy".to_vec(),
            }],
        },
    )
    .expect("legacy edit desyncs comment");
    assert!(!stale_view.discussions[0].synced);

    let (with_suggestion, suggestion_discussion, version_id) =
        suggestion(&path, &stale_view.content_token, "alice", 0, 5, "Hi");
    let suggestion_before = with_suggestion
        .discussions
        .iter()
        .find(|discussion| discussion.id == suggestion_discussion)
        .unwrap()
        .anchor
        .clone();
    let proposal_before = with_suggestion
        .discussions
        .iter()
        .find(|discussion| discussion.id == suggestion_discussion)
        .unwrap()
        .proposals[0]
        .version
        .anchor
        .clone();

    let edited = TeffService::desktop_direct_edit(
        &path,
        &with_suggestion.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 2,
                end: 3,
                replacement: b"X".to_vec(),
            }],
        },
    )
    .expect("desktop edit inside targets");
    let stale = edited
        .discussions
        .iter()
        .find(|discussion| discussion.id == stale_id)
        .unwrap();
    assert!(!stale.synced);
    assert_eq!(stale.anchor.byte_length, stale_before.byte_length);
    assert_eq!(stale.anchor.expected_sha1, stale_before.expected_sha1);
    let suggestion_thread = edited
        .discussions
        .iter()
        .find(|discussion| discussion.id == suggestion_discussion)
        .unwrap();
    assert!(!suggestion_thread.synced);
    assert_eq!(
        suggestion_thread.anchor.byte_length,
        suggestion_before.byte_length
    );
    assert_eq!(
        suggestion_thread.anchor.expected_sha1,
        suggestion_before.expected_sha1
    );
    let proposal = &suggestion_thread.proposals[0];
    assert_eq!(proposal.version.id, version_id);
    assert_eq!(proposal.version.anchor, proposal_before);
    assert_eq!(proposal.version.effect, "Hi");
}

#[test]
fn legacy_direct_edit_semantics_are_unchanged() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let legacy = TeffService::direct_edit(
        &path,
        &view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 5,
                end: 5,
                replacement: b"!".to_vec(),
            }],
        },
    )
    .expect("legacy direct edit");
    let thread = &legacy.discussions[0];
    assert_eq!(thread.anchor.marker_endpoint, 6);
    assert!(!thread.synced);
    assert!(legacy.has_stale);
}

#[test]
fn review_validation_refuses_stale_versions_and_bad_message_targets() {
    let dir = TempDir::new().expect("tempdir");
    let (path, view) = write_file(&dir, "doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "First");
    let discussion_id = view.discussions[0].id.clone();
    let (view, suggestion_discussion, version_id) =
        suggestion(&path, &view.content_token, "alice", 0, 5, "Hi");

    let error = review(
        &path,
        &view.content_token,
        "bob",
        vec![ReviewStep::Accept {
            discussion_id: discussion_id.clone(),
            version_id: version_id.clone(),
        }],
        false,
    )
    .expect_err("version belongs to another discussion");
    assert!(matches!(error, teff_service::ServiceError::InvalidInput(_)));

    let edited = TeffService::desktop_direct_edit(
        &path,
        &view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 5,
                replacement: b"Hi".to_vec(),
            }],
        },
    )
    .expect("desktop replace target");
    // Comment anchor updated and target changed; the old suggestion version target is stale.
    let error = review(
        &path,
        &edited.content_token,
        "bob",
        vec![ReviewStep::Accept {
            discussion_id: suggestion_discussion.clone(),
            version_id,
        }],
        false,
    )
    .expect_err("stale target version must be refused");
    assert!(matches!(
        error,
        teff_service::ServiceError::InvalidInput(_) | teff_service::ServiceError::Domain(_)
    ));

    let comment_message_id = edited.discussions[0].events[0].id.clone();
    let error = review(
        &path,
        &edited.content_token,
        "alice",
        vec![ReviewStep::React {
            discussion_id,
            event_id: comment_message_id.clone(),
            value: String::new(),
        }],
        false,
    )
    .expect_err("empty reaction refused");
    assert!(matches!(error, teff_service::ServiceError::InvalidInput(_)));
    let error = review(
        &path,
        &edited.content_token,
        "alice",
        vec![ReviewStep::React {
            discussion_id: edited.discussions[0].id.clone(),
            event_id: "0190a5e0-0000-7000-8000-000000000000".to_owned(),
            value: "👍".to_owned(),
        }],
        false,
    )
    .expect_err("unknown message refused");
    assert!(matches!(error, teff_service::ServiceError::InvalidInput(_)));
    let _ = comment_message_id;
}
