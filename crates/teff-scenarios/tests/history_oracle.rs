mod common;

use std::fs;
use std::path::Path;

use common::*;
use teff_format::{Document, RecordHealth, TargetStatus, encode, marker_token};
use teff_git::Git;
use teff_service::TeffService;
use tempfile::tempdir;

const RELATIVE: &str = "docs/document.md";

fn commit_current(repo: &Path, message: &str) -> String {
    git_ok(repo, &["add", "--", RELATIVE]);
    git_ok(repo, &["commit", "-q", "-S", "-m", message]);
    head(repo)
}

fn blob(repo: &Path, revision: &str) -> Vec<u8> {
    Git::open(repo)
        .expect("open repository")
        .read_document_bytes(revision, RELATIVE)
        .expect("read historical document blob")
}

fn write_current(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).expect("write current document");
}

fn only_record(document: &Document) -> &teff_format::ParsedDiscussion {
    assert_eq!(document.discussions().len(), 1);
    &document.discussions()[0]
}

fn marker_offset(document: &Document, id: &str) -> usize {
    document
        .markers()
        .iter()
        .find(|marker| marker.id.as_str() == id)
        .expect("marker remains present")
        .body_offset
}

fn assert_clean_checks(path: &Path, expected: &[u8]) {
    for strict in [false, true] {
        let report = TeffService::check_paths(&[path], strict).expect("check current document");
        assert_eq!(report.code, 0, "strict={strict}");
        assert!(report.files[0].valid);
        assert!(!report.files[0].has_stale);
    }
    assert_eq!(
        fs::read(path).expect("read current document").as_slice(),
        expected
    );
}

#[test]
fn history_oracle_records_whole_pair_deletion() {
    let dir = tempdir().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    let (path, _view) = write_repo_doc(&repo, RELATIVE, MARKER_MOVE);
    let base_commit = commit_current(&repo, "trusted base");
    let base = blob(&repo, &base_commit);
    let historical = Document::parse(&base);
    assert!(historical.is_valid());
    let id = only_record(&historical).id.clone();
    assert!(
        historical
            .markers()
            .iter()
            .any(|marker| marker.id.as_str() == id.as_str())
    );
    assert!(contains_subslice(&base, marker_token(&id).as_bytes()));
    assert!(contains_subslice(
        &base,
        format!("[^teff-{id}]:").as_bytes()
    ));

    let current = b"allow or allow.\n".to_vec();
    write_current(&path, &current);
    let current_document = Document::parse(&current);
    assert!(current_document.is_valid());
    assert!(current_document.discussions().is_empty());
    assert!(current_document.markers().is_empty());
    assert!(historical.discussion(&id).is_some());
    assert!(current_document.discussion(&id).is_none());

    let current_commit = commit_current(&repo, "delete whole marker and footnote");
    assert_eq!(blob(&repo, &current_commit), current);
    let view = TeffService::open_document(&path).expect("open deleted document");
    assert!(view.valid);
    assert!(!view.has_stale);
    assert!(view.discussions.is_empty());
    assert_clean_checks(&path, &current);
}

#[test]
fn history_oracle_records_identical_fragment_marker_movement() {
    let dir = tempdir().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    let (path, _view) = write_repo_doc(&repo, RELATIVE, MARKER_MOVE);
    let base_commit = commit_current(&repo, "trusted base");
    let base = blob(&repo, &base_commit);
    let historical = Document::parse(&base);
    assert!(historical.is_valid());
    let id = only_record(&historical).id.clone();
    let marker = marker_token(&id);
    let base_text = std::str::from_utf8(&base).expect("UTF-8 base");
    let without_marker = base_text.replacen(&marker, "", 1);
    let moved_text =
        without_marker.replacen("allow or allow.", &format!("allow or allow{marker}."), 1);
    assert_ne!(moved_text, without_marker);
    let current = moved_text.into_bytes();
    write_current(&path, &current);

    let current_document = Document::parse(&current);
    assert!(current_document.is_valid());
    let before = only_record(&historical);
    let after = only_record(&current_document);
    assert_eq!(before.id.as_str(), after.id.as_str());
    assert_eq!(before.stored_root, after.stored_root);
    assert_eq!(before.anchor.expected_sha1, after.anchor.expected_sha1);
    assert_eq!(before.anchor.byte_length, after.anchor.byte_length);
    assert_eq!(before.target_status, TargetStatus::Synced);
    assert_eq!(after.target_status, TargetStatus::Synced);
    assert_eq!(after.health(), RecordHealth::Clean);
    assert_ne!(before.anchor.marker_endpoint, after.anchor.marker_endpoint);
    assert_ne!(
        marker_offset(&historical, &id),
        marker_offset(&current_document, &id)
    );

    let current_commit = commit_current(&repo, "move marker to identical fragment");
    assert_eq!(blob(&repo, &current_commit), current);
    let view = TeffService::open_document(&path).expect("open moved document");
    assert!(view.valid);
    assert!(!view.has_stale);
    assert!(view.discussions[0].synced);
    assert_eq!(view.discussions[0].health, "clean");
    assert!(
        !view
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.kind == "DesynchronizedTarget")
    );
    assert_clean_checks(&path, &current);
}

#[test]
fn history_oracle_distinguishes_unsigned_root_recomputation_from_authenticity() {
    let dir = tempdir().expect("tempdir");
    let (repo, _key, _allowed) = init_signed_repo(&dir, "repo");
    let (path, _view) = write_repo_doc(&repo, RELATIVE, MARKER_MOVE);
    let base_commit = commit_current(&repo, "trusted base");
    assert_commit_signed(&repo, &base_commit);
    let base = blob(&repo, &base_commit);
    let historical = Document::parse(&base);
    assert!(historical.is_valid());
    let before = only_record(&historical);
    let old_root = before.stored_root;
    let old_summary = before.summary.clone();
    let body_end = before.definition_span.start;

    let mut rewritten = before.to_discussion();
    rewritten.summary = "Consistent unsigned summary rewrite".to_owned();
    rewritten.recompute_root().expect("recompute unsigned root");
    assert_ne!(rewritten.root, old_root);
    let current = encode(&base[..body_end], &[rewritten]).expect("encode consistent rewrite");
    write_current(&path, &current);

    let current_document = Document::parse(&current);
    assert!(current_document.is_valid());
    let after = only_record(&current_document);
    assert_ne!(after.summary, old_summary);
    assert_ne!(after.protected_leaves, before.protected_leaves);
    assert_ne!(after.stored_root, old_root);
    assert!(after.root_valid);
    assert_eq!(after.anchor.expected_sha1, before.anchor.expected_sha1);
    assert_eq!(after.target_status, TargetStatus::Synced);

    let current_commit = commit_current(&repo, "externally signed unsigned rewrite");
    assert_commit_signed(&repo, &current_commit);
    assert_eq!(blob(&repo, &current_commit), current);
    let view = TeffService::open_document(&path).expect("open rewritten document");
    assert!(view.valid);
    assert!(!view.has_stale);
    assert_eq!(view.discussions[0].root, Some(after.stored_root.to_hex()));
    assert_clean_checks(&path, &current);
}
