use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::SystemTime;

use proptest::prelude::*;
use teff_format::{
    Anchor, Discussion, Document, EventElement, encode, is_canonical_uuid_v7, marker_token,
};
use teff_merge::{DiscussionConflictKind, MergeError, MergeOutcome, merge_with};
use teff_service::{
    AddCommentRequest, BodyEdit, ContentToken, DirectEditRequest, DocumentView, ReviewRequest,
    ReviewStep, TeffService,
};
use tempfile::TempDir;

const D1: &str = "0190a5e0-0000-7000-8000-0000000000a1";
const D2: &str = "0190a5e0-0000-7000-8000-0000000000b2";
const O1: &str = "0190a5e0-0000-7000-8000-0000000000c1";
const O2: &str = "0190a5e0-0000-7000-8000-0000000000c2";
const E1: &str = "0190a5e0-0000-7000-8000-0000000000e1";
const E2: &str = "0190a5e0-0000-7000-8000-0000000000e2";
const E3: &str = "0190a5e0-0000-7000-8000-0000000000e3";

fn text_with_prefix(prefix: &'static str) -> impl Strategy<Value = String> {
    prop::collection::vec(any::<u8>(), 1..=5).prop_map(move |bytes| {
        let mut text = String::from(prefix);
        for byte in bytes {
            text.push(match byte % 4 {
                0 => 'a',
                1 => 'b',
                2 => 'é',
                _ => '🙂',
            });
        }
        text
    })
}

fn event(id: &str, kind: &str, text: &str) -> EventElement {
    EventElement::new(
        "teff-event",
        vec![
            ("id".to_owned(), id.to_owned()),
            ("kind".to_owned(), kind.to_owned()),
            ("actor".to_owned(), "hidden-actor".to_owned()),
            ("text".to_owned(), text.to_owned()),
        ],
    )
    .expect("valid event element")
}

fn discussion(
    id: &str,
    occurrence: &str,
    summary: &str,
    marker_endpoint: usize,
    target: &str,
    events: Vec<EventElement>,
) -> Discussion {
    Discussion::new(
        id,
        occurrence,
        summary,
        Anchor::for_fragment(marker_endpoint, target.as_bytes()),
        events,
    )
    .expect("valid discussion")
}

fn marked_body(plain: &str, markers: &[(usize, &str)]) -> Vec<u8> {
    let mut body = plain.to_owned();
    let mut markers = markers.to_vec();
    markers.sort_by_key(|marker| std::cmp::Reverse(marker.0));
    for (offset, id) in markers {
        body.insert_str(offset, &marker_token(id));
    }
    body.into_bytes()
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

fn render_merge_summary(
    _discussion_id: &str,
    occurrence: &str,
    anchor: &Anchor,
    events: &[EventElement],
) -> Result<String, MergeError> {
    let event_ids = events
        .iter()
        .map(|event| event.id().expect("valid event id"))
        .collect::<Vec<_>>()
        .join(",");
    Ok(format!(
        "merged {occurrence} bytes={} events={event_ids}",
        anchor.byte_length
    ))
}

fn merge_docs(base: &[u8], ours: &[u8], theirs: &[u8]) -> Result<MergeOutcome, MergeError> {
    merge_with(base, ours, theirs, render_merge_summary)
}

fn assert_valid_merge_document(bytes: &[u8]) -> Document {
    let document = Document::parse(bytes);
    assert!(
        document.is_valid(),
        "invalid merged document: {:?}",
        document.diagnostics()
    );
    for record in document.discussions() {
        assert!(record.root_valid);
        assert_eq!(record.stored_root, record.computed_root);
    }
    document
}

fn assert_clean_merge_laws(base: &[u8], ours: &[u8], theirs: &[u8], clean: &[u8]) {
    assert_valid_merge_document(clean);

    // Identical sides coalesce to the canonical side document.
    for side in [ours, theirs] {
        match merge_docs(base, side, side).expect("identical-side merge") {
            MergeOutcome::Clean(bytes) => assert_eq!(bytes.as_slice(), side),
            MergeOutcome::Conflicts(report) => {
                panic!("unexpected identical-side conflict: {report:?}")
            }
        }
    }

    // Re-merging an already clean result is idempotent.
    match merge_docs(clean, clean, clean).expect("idempotent merge") {
        MergeOutcome::Clean(bytes) => assert_eq!(bytes.as_slice(), clean),
        MergeOutcome::Conflicts(report) => panic!("unexpected idempotence conflict: {report:?}"),
    }

    // Clean merges do not depend on which side is supplied first.
    match merge_docs(base, theirs, ours).expect("swapped merge") {
        MergeOutcome::Clean(bytes) => assert_eq!(bytes.as_slice(), clean),
        MergeOutcome::Conflicts(report) => panic!("unexpected swapped conflict: {report:?}"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SideEdit {
    Base,
    Summary(String),
    Reply(String),
}

fn side_edit_strategy() -> impl Strategy<Value = SideEdit> {
    prop_oneof![
        Just(SideEdit::Base),
        any::<u8>().prop_map(|value| SideEdit::Summary(format!("summary-{value}"))),
        any::<u8>().prop_map(|value| SideEdit::Reply(format!("reply-{value}"))),
    ]
}

fn merge_discussion(summary: &str) -> Discussion {
    discussion(
        D1,
        O1,
        summary,
        9,
        "Claim one",
        vec![event(E1, "comment", "base")],
    )
}

fn apply_side_edit(base: &Discussion, edit: &SideEdit, reply_id: &str) -> Discussion {
    match edit {
        SideEdit::Base => base.clone(),
        SideEdit::Summary(summary) => Discussion::new(
            base.id.clone(),
            base.occurrence.clone(),
            summary.clone(),
            base.anchor.clone(),
            base.events.clone(),
        )
        .expect("valid summary edit"),
        SideEdit::Reply(text) => {
            let mut events = base.events.clone();
            events.push(event(reply_id, "reply", text));
            Discussion::new(
                base.id.clone(),
                base.occurrence.clone(),
                format!("stored-{text}"),
                base.anchor.clone(),
                events,
            )
            .expect("valid reply edit")
        }
    }
}

fn discussion_merge_triple()
-> impl Strategy<Value = (Vec<u8>, Vec<u8>, Vec<u8>, SideEdit, SideEdit)> {
    (any::<u8>(), side_edit_strategy(), side_edit_strategy()).prop_map(
        |(base_tag, ours_edit, theirs_edit)| {
            let base_discussion = merge_discussion(&format!("base-{base_tag}"));
            let ours_discussion = apply_side_edit(&base_discussion, &ours_edit, E2);
            let theirs_discussion = apply_side_edit(&base_discussion, &theirs_edit, E3);
            let body = format!("Claim one{}.\n", marker_token(D1));
            let base = encode(body.as_bytes(), std::slice::from_ref(&base_discussion))
                .expect("encode base");
            let ours = encode(body.as_bytes(), std::slice::from_ref(&ours_discussion))
                .expect("encode ours");
            let theirs = encode(body.as_bytes(), std::slice::from_ref(&theirs_discussion))
                .expect("encode theirs");
            (base, ours, theirs, ours_edit, theirs_edit)
        },
    )
}

fn check_order_strategy() -> impl Strategy<Value = Vec<usize>> {
    prop::collection::vec(any::<u8>(), 5).prop_map(|keys| {
        let mut indexed = keys.into_iter().enumerate().collect::<Vec<_>>();
        indexed.sort_by_key(|(_, key)| *key);
        indexed.into_iter().map(|(index, _)| index).collect()
    })
}

#[derive(Debug, PartialEq, Eq)]
struct FileSnapshot {
    bytes: Vec<u8>,
    len: u64,
    modified: SystemTime,
    readonly: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct WorktreeSnapshot {
    entries: Vec<String>,
    files: BTreeMap<String, FileSnapshot>,
}

fn snapshot_worktree(root: &Path) -> WorktreeSnapshot {
    let mut entries = fs::read_dir(root)
        .expect("read directory")
        .map(|entry| {
            entry
                .expect("directory entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect::<Vec<_>>();
    entries.sort();

    let mut files = BTreeMap::new();
    for entry in fs::read_dir(root).expect("read directory") {
        let entry = entry.expect("directory entry");
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" || !entry.file_type().expect("file type").is_file() {
            continue;
        }
        let metadata = entry.metadata().expect("file metadata");
        files.insert(
            name,
            FileSnapshot {
                bytes: fs::read(entry.path()).expect("read file"),
                len: metadata.len(),
                modified: metadata.modified().expect("modification time"),
                readonly: metadata.permissions().readonly(),
            },
        );
    }
    WorktreeSnapshot { entries, files }
}

fn git(cwd: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("run git")
}

fn git_ok(cwd: &Path, args: &[&str]) -> String {
    let output = git(cwd, args);
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("UTF-8 git output")
        .trim()
        .to_owned()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn prop_canonical_codec_round_trip(
        summary1 in text_with_prefix("visible-"),
        summary2 in text_with_prefix("visible-"),
        hidden1 in text_with_prefix("hidden-"),
        hidden2 in text_with_prefix("hidden-"),
    ) {
        let plain = "First Café and second.\n";
        let endpoint1 = plain.find("Café").expect("first target") + "Café".len();
        let endpoint2 = plain.find("second").expect("second target") + "second".len();
        let body = marked_body(plain, &[(endpoint1, D1), (endpoint2, D2)]);
        let discussions = vec![
            discussion(D1, O1, &summary1, endpoint1, "Café", vec![event(E1, "comment", &hidden1)]),
            discussion(D2, O2, &summary2, endpoint2, "second", vec![event(E2, "comment", &hidden2)]),
        ];
        let encoded = encode(&body, &discussions).expect("encode canonical document");
        let parsed = Document::parse(&encoded);

        assert!(parsed.is_valid(), "{:?}", parsed.diagnostics());
        assert!(parsed.to_bytes().as_slice() == encoded.as_slice());
        assert!(parsed.body() == plain.as_bytes());
        assert_eq!(parsed.discussions().len(), 2);
        for id in [D1, D2, O1, O2, E1, E2] {
            assert!(is_canonical_uuid_v7(id), "non-canonical ID {id}");
        }
        for record in parsed.discussions() {
            assert!(record.root_valid);
            assert_eq!(record.stored_root, record.computed_root);
        }

        let records = parsed
            .discussions()
            .iter()
            .map(|record| record.to_discussion())
            .collect::<Vec<_>>();
        let encoded_again = encode(&body, &records).expect("re-encode parsed records");
        assert!(encoded_again.as_slice() == encoded.as_slice());
        let reparsed = Document::parse(&encoded_again);
        assert_eq!(&reparsed, &parsed);
        assert!(reparsed.to_bytes().as_slice() == encoded.as_slice());

        let public = String::from_utf8(parsed.public_markdown()).expect("UTF-8 public markdown");
        for (id, summary) in [(D1, &summary1), (D2, &summary2)] {
            assert!(public.contains(marker_token(id).as_str()));
            assert!(public.contains(summary.as_str()));
        }
        for hidden in [&hidden1, &hidden2] {
            assert!(!public.contains(hidden.as_str()));
        }
        for hidden in [O1, O2, E1, E2] {
            assert!(!public.contains(hidden));
        }
        for fragment in ["<details>", "<teff-review", "occurrence=", "root=", "hidden-actor"] {
            assert!(!public.contains(fragment), "hidden fragment leaked: {fragment}");
        }
        let raw = String::from_utf8(encoded).expect("UTF-8 encoded document");
        assert!(raw.contains("<details>"));
        assert!(raw.contains("<teff-review"));
        assert!(raw.contains(hidden1.as_str()));
        assert!(raw.contains(hidden2.as_str()));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn prop_metadata_review_preserves_public_projection(reaction in text_with_prefix("hidden-reaction-")) {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("doc.md");
        let initial = "Hello world and Café\n";
        fs::write(&path, initial.as_bytes()).expect("write document");
        let view = TeffService::open_document(&path).expect("open document");
        let view = comment(&path, &view.content_token, 0, 5, "First note");
        let first_id = view.discussions[0].id.clone();
        let first_event_id = view.discussions[0].events[0].id.clone();
        let cafe_start = initial.find("Café").expect("second target");
        let view = comment(
            &path,
            &view.content_token,
            cafe_start,
            cafe_start + "Café".len(),
            "Second note",
        );
        let second_id = view
            .discussions
            .iter()
            .find(|discussion| discussion.id != first_id)
            .expect("second discussion")
            .id
            .clone();
        let before_first = view
            .discussions
            .iter()
            .find(|discussion| discussion.id == first_id)
            .expect("first discussion")
            .clone();
        let before_second = view
            .discussions
            .iter()
            .find(|discussion| discussion.id == second_id)
            .expect("second discussion")
            .clone();
        let before_raw = fs::read(&path).expect("read before review");

        let after = TeffService::review(
            &path,
            &view.content_token,
            &ReviewRequest {
                actor: "alice".to_owned(),
                steps: vec![ReviewStep::React {
                    discussion_id: first_id.clone(),
                    event_id: first_event_id.clone(),
                    value: reaction.clone(),
                }],
                preview: false,
            },
        )
        .expect("metadata-only review");
        let after_first = after
            .discussions
            .iter()
            .find(|discussion| discussion.id == first_id)
            .expect("first discussion after review")
            .clone();
        let after_second = after
            .discussions
            .iter()
            .find(|discussion| discussion.id == second_id)
            .expect("second discussion after review")
            .clone();

        assert_eq!(after.body, view.body);
        assert_eq!(after.public_markdown, view.public_markdown);
        assert!(fs::read(&path).expect("read after review") != before_raw);
        assert!(after.valid);
        assert!(!after.has_stale);
        assert!(after_first.root != before_first.root);
        assert_eq!(after_first.computed_root, after_first.root);
        assert_eq!(after_second.root, before_second.root);
        assert_eq!(after_second.computed_root, after_second.root);
        for (before, after) in [(&before_first, &after_first), (&before_second, &after_second)] {
            assert_eq!(after.anchor.marker_endpoint, before.anchor.marker_endpoint);
            assert_eq!(after.anchor.byte_length, before.anchor.byte_length);
            assert_eq!(after.anchor.expected_sha1, before.anchor.expected_sha1);
        }
        assert!(!after.public_markdown.contains(reaction.as_str()));
        assert!(!after.public_markdown.contains(first_event_id.as_str()));
        assert!(!after.public_markdown.contains(before_first.occurrence.as_str()));
        if let Some(root) = &after_first.root {
            assert!(!after.public_markdown.contains(root.as_str()));
        }
        for fragment in ["<details>", "<teff-review", "occurrence=", "root=", "action=\"react\""] {
            assert!(!after.public_markdown.contains(fragment));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn prop_plain_merge_triples(
        base_word in text_with_prefix("w"),
        ours_word in text_with_prefix("w"),
        theirs_word in text_with_prefix("w"),
    ) {
        let base = format!("start\n{base_word}\nend\n").into_bytes();
        let ours = format!("start\n{ours_word}\nend\n").into_bytes();
        let theirs = format!("start\n{theirs_word}\nend\n").into_bytes();
        let should_conflict = ours != base && theirs != base && ours != theirs;
        match merge_docs(&base, &ours, &theirs).expect("valid plain merge inputs") {
            MergeOutcome::Clean(bytes) => {
                assert!(!should_conflict, "missing explicit body conflict");
                assert_clean_merge_laws(&base, &ours, &theirs, &bytes);
                if ours == theirs {
                    assert!(bytes.as_slice() == ours.as_slice());
                } else if ours == base {
                    assert!(bytes.as_slice() == theirs.as_slice());
                } else if theirs == base {
                    assert!(bytes.as_slice() == ours.as_slice());
                }
            }
            MergeOutcome::Conflicts(report) => {
                assert!(should_conflict, "unexpected plain merge conflict: {report:?}");
                assert!(!report.body.is_empty());
                assert!(report.definitions.is_empty());
                match merge_docs(&base, &theirs, &ours).expect("swapped plain merge") {
                    MergeOutcome::Conflicts(swapped) => assert!(!swapped.body.is_empty()),
                    MergeOutcome::Clean(_) => panic!("conflict disappeared when sides were swapped"),
                }
            }
        }
    }

    #[test]
    fn prop_discussion_merge_triples(triple in discussion_merge_triple()) {
        let (base, ours, theirs, ours_edit, theirs_edit) = triple;
        let should_conflict = match (&ours_edit, &theirs_edit) {
            (SideEdit::Summary(left), SideEdit::Summary(right)) => left != right,
            _ => false,
        };
        match merge_docs(&base, &ours, &theirs).expect("valid discussion merge inputs") {
            MergeOutcome::Clean(bytes) => {
                assert!(!should_conflict, "missing explicit summary conflict");
                let document = assert_valid_merge_document(&bytes);
                assert_clean_merge_laws(&base, &ours, &theirs, &bytes);
                if ours == theirs {
                    assert!(bytes.as_slice() == ours.as_slice());
                } else if ours == base {
                    assert!(bytes.as_slice() == theirs.as_slice());
                } else if theirs == base {
                    assert!(bytes.as_slice() == ours.as_slice());
                }
                if matches!((&ours_edit, &theirs_edit), (SideEdit::Reply(_), SideEdit::Reply(_))) {
                    assert_eq!(document.discussion(D1).expect("merged discussion").events.len(), 3);
                }
            }
            MergeOutcome::Conflicts(report) => {
                assert!(should_conflict, "unexpected discussion conflict: {report:?}");
                assert!(report.body.is_empty());
                assert_eq!(report.definitions.len(), 1);
                assert!(matches!(
                    report.definitions[0].kind,
                    DiscussionConflictKind::Summary { .. }
                ));
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn prop_direct_edit_utf8_sequences_and_invalid_atomicity(
        first in text_with_prefix("r"),
        second in text_with_prefix("r"),
        third in text_with_prefix("r"),
    ) {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("doc.md");
        let initial = "Café alpha beta 😀\n";
        fs::write(&path, initial.as_bytes()).expect("write document");
        let view = TeffService::open_document(&path).expect("open document");
        let alpha_start = initial.find("alpha").expect("alpha target");
        let mut view = comment(
            &path,
            &view.content_token,
            alpha_start,
            alpha_start + "alpha".len(),
            "note",
        );
        let discussion_id = view.discussions[0].id.clone();
        let mut expected = initial.to_owned();

        view = TeffService::direct_edit(
            &path,
            &view.content_token,
            &DirectEditRequest {
                edits: vec![BodyEdit {
                    start: 0,
                    end: "Café".len(),
                    replacement: first.as_bytes().to_vec(),
                }],
            },
        )
        .expect("first UTF-8 edit");
        expected.replace_range(0.."Café".len(), &first);
        assert_eq!(view.body, expected);

        let alpha_start = expected.find("alpha").expect("alpha target after first edit");
        let alpha_end = alpha_start + "alpha".len();
        view = TeffService::direct_edit(
            &path,
            &view.content_token,
            &DirectEditRequest {
                edits: vec![BodyEdit {
                    start: alpha_start,
                    end: alpha_end,
                    replacement: second.as_bytes().to_vec(),
                }],
            },
        )
        .expect("selection edit");
        expected.replace_range(alpha_start..alpha_end, &second);
        let mut marker = alpha_start + second.len();
        assert_eq!(view.body, expected);
        assert_eq!(
            view.discussions
                .iter()
                .find(|discussion| discussion.id == discussion_id)
                .expect("remapped discussion")
                .anchor
                .marker_endpoint,
            marker
        );

        view = TeffService::direct_edit(
            &path,
            &view.content_token,
            &DirectEditRequest {
                edits: vec![BodyEdit {
                    start: 0,
                    end: 0,
                    replacement: third.as_bytes().to_vec(),
                }],
            },
        )
        .expect("third UTF-8 edit");
        expected.insert_str(0, &third);
        marker += third.len();
        assert_eq!(view.body, expected);
        let discussion = view
            .discussions
            .iter()
            .find(|discussion| discussion.id == discussion_id)
            .expect("final discussion");
        assert_eq!(discussion.anchor.marker_endpoint, marker);
        assert_eq!(discussion.root, discussion.computed_root);
        assert!(view.valid);
        assert!(view.has_stale);

        let raw = fs::read(&path).expect("read final document");
        let parsed = Document::parse(&raw);
        let marker_record = parsed
            .markers()
            .iter()
            .find(|marker_record| marker_record.id == discussion_id)
            .expect("remapped raw marker");
        assert_eq!(marker_record.body_offset, marker);

        let emoji = expected.find("😀").expect("multibyte invalid-edit target");
        let invalid_requests = vec![
            DirectEditRequest { edits: vec![] },
            DirectEditRequest {
                edits: vec![BodyEdit {
                    start: emoji + 1,
                    end: emoji + 1,
                    replacement: b"x".to_vec(),
                }],
            },
            DirectEditRequest {
                edits: vec![BodyEdit {
                    start: 0,
                    end: 0,
                    replacement: vec![0xff],
                }],
            },
            DirectEditRequest {
                edits: vec![BodyEdit {
                    start: expected.len() + 1,
                    end: expected.len() + 1,
                    replacement: b"x".to_vec(),
                }],
            },
        ];
        let before_raw = fs::read(&path).expect("read before invalid edits");
        let before_view = TeffService::reload_document(&path).expect("reload before invalid edits");
        let before_modified = fs::metadata(&path)
            .expect("metadata before invalid edits")
            .modified()
            .expect("modification time");
        for request in invalid_requests {
            TeffService::direct_edit(&path, &before_view.content_token, &request)
                .expect_err("invalid direct edit must fail");
            assert!(fs::read(&path).expect("read after invalid edit") == before_raw);
            let reloaded = TeffService::reload_document(&path).expect("reload after invalid edit");
            assert_eq!(reloaded.content_token, before_view.content_token);
            assert_eq!(reloaded.body, before_view.body);
            assert_eq!(reloaded.public_markdown, before_view.public_markdown);
            assert_eq!(reloaded.discussions, before_view.discussions);
            assert_eq!(
                fs::metadata(&path)
                    .expect("metadata after invalid edit")
                    .modified()
                    .expect("modification time"),
                before_modified
            );
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn prop_multi_file_checks_are_read_only(
        order in check_order_strategy(),
        plain_text in text_with_prefix("plain-"),
        comment_text in text_with_prefix("note-"),
    ) {
        let dir = TempDir::new().expect("tempdir");
        let repo = dir.path();
        git_ok(repo, &["init", "-q"]);
        let plain_path = repo.join("plain.md");
        let valid_path = repo.join("valid.md");
        let invalid_path = repo.join("invalid.md");
        let stale_path = repo.join("stale.md");
        let missing_path = repo.join("missing.md");

        fs::write(&plain_path, format!("{plain_text}\n")).expect("write plain document");
        fs::write(&valid_path, b"Hello world\n").expect("write valid document");
        let valid_view = TeffService::open_document(&valid_path).expect("open valid document");
        let valid_view = comment(&valid_path, &valid_view.content_token, 0, 5, &comment_text);
        let valid_text = String::from_utf8(fs::read(&valid_path).expect("read valid document"))
            .expect("UTF-8 valid document");
        let stale_text = valid_text.replacen("Hello[^teff-", "Howdy[^teff-", 1);
        assert_ne!(stale_text, valid_text);
        let root = valid_view.discussions[0].root.clone().expect("valid root");
        let invalid_text = valid_text.replacen(root.as_str(), "0000000000000000000000000000000000000000", 1);
        assert_ne!(invalid_text, valid_text);
        fs::write(&stale_path, stale_text).expect("write stale document");
        fs::write(&invalid_path, invalid_text).expect("write invalid document");

        git_ok(repo, &["add", "."]);
        git_ok(
            repo,
            &[
                "-c",
                "user.name=Teff Property Tests",
                "-c",
                "user.email=teff@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                "initial",
            ],
        );
        let head = git_ok(repo, &["rev-parse", "HEAD"]);
        let before = snapshot_worktree(repo);
        let paths = [
            plain_path,
            valid_path,
            invalid_path,
            stale_path,
            missing_path,
        ];
        let ordered = order
            .into_iter()
            .map(|index| paths[index].clone())
            .collect::<Vec<PathBuf>>();
        assert_eq!(ordered.len(), 5);

        for strict in [false, true] {
            let report = TeffService::check_paths(&ordered, strict).expect("multi-file check");
            let rerun = TeffService::check_paths(&ordered, strict).expect("multi-file rerun");
            assert_eq!(report, rerun);
            assert_eq!(report.strict, strict);
            assert_eq!(report.files.len(), 5);
            assert_eq!(report.status, "unreadable");
            assert_eq!(report.code, 2);
            for (file, path) in report.files.iter().zip(&ordered) {
                let name = path.file_name().expect("file name").to_string_lossy();
                let (readable, valid, stale, expected_status) = match name.as_ref() {
                    "plain.md" => (true, true, false, "ok"),
                    "valid.md" => (true, true, false, "ok"),
                    "invalid.md" => (true, false, false, "invalid"),
                    "stale.md" => (true, true, true, if strict { "invalid" } else { "ok" }),
                    "missing.md" => (false, false, false, "unreadable"),
                    other => panic!("unexpected input {other}"),
                };
                assert_eq!(file.readable, readable, "{name}");
                assert_eq!(file.valid, valid, "{name}");
                assert_eq!(file.has_stale, stale, "{name}");
                assert_eq!(file.status, expected_status, "{name}");
                assert_eq!(
                    file.code,
                    match expected_status {
                        "ok" => 0,
                        "invalid" => 1,
                        "unreadable" => 2,
                        _ => unreachable!(),
                    },
                    "{name}"
                );
                assert_eq!(file.content_token.is_some(), readable, "{name}");
                if name == "missing.md" {
                    assert!(file.diagnostics.iter().any(|diagnostic| diagnostic.kind == "ReadError"));
                }
                if name == "invalid.md" {
                    assert!(!file.diagnostics.is_empty());
                }
                if name == "stale.md" {
                    assert!(file.diagnostics.iter().any(|diagnostic| diagnostic.kind == "DesynchronizedTarget"));
                }
            }
        }

        let stale_only = vec![
            repo.join("plain.md"),
            repo.join("valid.md"),
            repo.join("stale.md"),
        ];
        let default_report = TeffService::check_paths(&stale_only, false).expect("default stale check");
        let strict_report = TeffService::check_paths(&stale_only, true).expect("strict stale check");
        assert_eq!(default_report.code, 0);
        assert_eq!(strict_report.code, 1);
        assert_eq!(
            default_report,
            TeffService::check_paths(&stale_only, false).expect("default stale rerun")
        );
        assert_eq!(
            strict_report,
            TeffService::check_paths(&stale_only, true).expect("strict stale rerun")
        );

        assert_eq!(git_ok(repo, &["rev-parse", "HEAD"]), head);
        assert_eq!(snapshot_worktree(repo), before);
    }

    #[test]
    fn sel02_disjoint_edits_preserve_pending_suggestion_and_apply_exact_target(
        pre in text_with_prefix("P"),
        pre_prime in text_with_prefix("Q"),
        target in text_with_prefix("T"),
        suf in text_with_prefix("S"),
        suf_prime in text_with_prefix("U"),
        replacement in text_with_prefix("R"),
    ) {
        prop_assume!(pre != pre_prime);
        prop_assume!(suf != suf_prime);

        // Append trailing newline so document formatting preserves exact body bytes.
        let initial_body = format!("{pre}{target}{suf}\n");
        let doc = teff_service::ByteDocument::from_bytes(initial_body.into_bytes()).expect("load");
        let target_start = pre.len();
        let target_end = pre.len() + target.len();

        let with_suggestion = doc
            .prepare(
                &doc.content_token(),
                teff_service::DocumentOperation::AddSuggestion(&teff_service::AddSuggestionRequest {
                    actor: "alice".to_owned(),
                    start: target_start,
                    end: target_end,
                    replacement: replacement.clone(),
                    reason: "SEL-02".to_owned(),
                    comment: None,
                }),
            )
            .expect("add suggestion")
            .document;
        let view_before = with_suggestion.view("doc.md");
        let disc_id = view_before.discussions[0].id.clone();
        let version_id = view_before.discussions[0].proposals[0].version.id.clone();
        let expected_sha = view_before.discussions[0].anchor.expected_sha1.clone();

        // Disjoint edits: replace `pre -> pre_prime` and `suf -> suf_prime` without touching `target`.
        let edits = vec![
            BodyEdit {
                start: 0,
                end: pre.len(),
                replacement: pre_prime.as_bytes().to_vec(),
            },
            BodyEdit {
                start: target_end,
                end: target_end + suf.len(),
                replacement: suf_prime.as_bytes().to_vec(),
            },
        ];
        let edited = with_suggestion
            .prepare(
                &with_suggestion.content_token(),
                teff_service::DocumentOperation::DesktopDirectEdit(&DirectEditRequest { edits }),
            )
            .expect("disjoint desktop direct edits")
            .document;
        let view_after = edited.view("doc.md");
        let expected_body = format!("{pre_prime}{target}{suf_prime}\n");
        assert_eq!(view_after.body, expected_body);

        let disc = view_after
            .discussions
            .iter()
            .find(|d| d.id == disc_id)
            .expect("discussion survives");
        assert!(disc.synced, "SEL-02: disjoint edits must keep pending suggestion synced");
        assert_eq!(disc.health, "clean");
        assert_eq!(disc.anchor.marker_endpoint, pre_prime.len() + target.len());
        assert_eq!(disc.anchor.expected_sha1, expected_sha);

        // Applying the suggestion replaces strictly `target` and preserves `pre_prime` and `suf_prime`.
        let applied = edited
            .prepare(
                &edited.content_token(),
                teff_service::DocumentOperation::Review(&ReviewRequest {
                    actor: "bob".to_owned(),
                    steps: vec![ReviewStep::Accept {
                        discussion_id: disc_id,
                        version_id,
                    }],
                    preview: false,
                }),
            )
            .expect("accept suggestion after disjoint edits")
            .document;
        assert_eq!(applied.view("doc.md").body, format!("{pre_prime}{replacement}{suf_prime}\n"));

        // Witness for `Selection.coalesced_edit_misplaces_marker`: coalescing the same
        // body transition into one span pushes the marker past `target` and detaches it.
        let coalesced = with_suggestion
            .prepare(
                &with_suggestion.content_token(),
                teff_service::DocumentOperation::DesktopDirectEdit(&DirectEditRequest {
                    edits: vec![BodyEdit {
                        start: 0,
                        end: target_end + suf.len(),
                        replacement: format!("{pre_prime}{target}{suf_prime}").into_bytes(),
                    }],
                }),
            )
            .expect("coalesced desktop direct edit")
            .document;
        let coalesced_disc = &coalesced.view("doc.md").discussions[0];
        assert_eq!(
            coalesced_disc.anchor.marker_endpoint,
            pre_prime.len() + target.len() + suf_prime.len(),
        );
        assert!(!coalesced_disc.synced);
    }
}
