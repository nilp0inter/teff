mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use common::*;
use teff_service::TeffService;
use tempfile::tempdir;

fn snapshot(paths: &[PathBuf]) -> BTreeMap<PathBuf, Vec<u8>> {
    paths
        .iter()
        .map(|path| (path.clone(), fs::read(path).expect("read input")))
        .collect()
}

#[test]
fn a19_ci_accepts_clean_open_pending_and_plain_markdown() {
    let dir = tempdir().expect("tempdir");
    let (clean, _) = write_doc(&dir, "clean.md", VALID);
    let (plain, _) = write_doc(&dir, "plain.md", b"# Ordinary Markdown\n\nNo Teff data.\n");
    let paths = vec![clean.clone(), plain.clone()];
    let before = snapshot(&paths);
    for strict in [false, true] {
        let report = TeffService::check_paths(&paths, strict).unwrap();
        assert_eq!(report.code, 0);
        assert_eq!(report.files.len(), 2);
        assert!(report.files.iter().all(|file| file.readable));
        assert!(report.files.iter().all(|file| file.status == "ok"));
        assert!(
            report.files[0]
                .discussions
                .iter()
                .any(|discussion| discussion.thread_status == "open")
        );
    }
    let plain_report = TeffService::check_paths(&[&plain], true).unwrap();
    assert_eq!(plain_report.code, 0);
    assert!(plain_report.files[0].discussions.is_empty());
    assert_eq!(before, snapshot(&paths));
}

#[test]
fn a20_ci_stale_target_warns_by_default_and_fails_strict() {
    let dir = tempdir().expect("tempdir");
    let (stale, _) = write_doc(&dir, "stale.md", STALE_TARGET);
    let before = fs::read(&stale).unwrap();
    let default = TeffService::check_paths(&[&stale], false).unwrap();
    assert_eq!(default.code, 0);
    assert!(default.files[0].has_stale);
    assert!(default.files[0].valid);
    assert!(default.files[0].diagnostics.iter().any(|diagnostic| {
        diagnostic.kind == "DesynchronizedTarget" && diagnostic.severity == "warning"
    }));
    let strict = TeffService::check_paths(&[&stale], true).unwrap();
    assert_eq!(strict.code, 1);
    assert!(strict.files[0].has_stale);
    assert_eq!(strict.files[0].status, "invalid");
    assert_eq!(fs::read(&stale).unwrap(), before);
}

#[test]
fn a21_ci_multi_file_highest_status_is_order_independent() {
    let dir = tempdir().expect("tempdir");
    let (clean, _) = write_doc(&dir, "clean.md", VALID);
    let (stale, _) = write_doc(&dir, "stale.md", STALE_TARGET);
    let (invalid, _) = write_doc(&dir, "invalid.md", ROOT_MISMATCH);

    assert_eq!(TeffService::check_paths(&[&stale], false).unwrap().code, 0);
    assert_eq!(TeffService::check_paths(&[&stale], true).unwrap().code, 1);
    assert_eq!(
        TeffService::check_paths(&[&invalid], false).unwrap().code,
        1
    );

    let orders = vec![
        vec![clean.clone(), stale.clone(), invalid.clone()],
        vec![invalid.clone(), clean.clone(), stale.clone()],
        vec![stale.clone(), invalid.clone(), clean.clone()],
    ];
    for strict in [false, true] {
        let mut baseline: Option<BTreeMap<String, String>> = None;
        for order in &orders {
            let report = TeffService::check_paths(order, strict).unwrap();
            assert_eq!(report.code, 1);
            assert_eq!(report.files.len(), 3);
            let statuses: BTreeMap<String, String> = report
                .files
                .iter()
                .map(|file| (file.path.clone(), file.status.clone()))
                .collect();
            assert_eq!(statuses.len(), 3);
            if let Some(expected) = &baseline {
                assert_eq!(expected, &statuses);
            } else {
                assert_eq!(statuses[&clean.display().to_string()], "ok");
                assert_eq!(
                    statuses[&stale.display().to_string()],
                    if strict { "invalid" } else { "ok" }
                );
                assert_eq!(statuses[&invalid.display().to_string()], "invalid");
                baseline = Some(statuses);
            }
        }
    }
}

#[test]
fn a22_ci_rejects_all_invalid_metadata_categories() {
    let dir = tempdir().expect("tempdir");
    let files = [
        ("malformed.md", MALFORMED_XML, "MalformedXml"),
        ("root.md", ROOT_MISMATCH, "RootMismatch"),
        ("orphan.md", ORPHAN_MARKER, "OrphanMarker"),
        ("duplicate.md", DUPLICATE_MARKER, "DuplicateMarker"),
        ("ambiguous.md", AMBIGUOUS, "AmbiguousBoundary"),
    ];
    let mut paths = Vec::new();
    for (name, bytes, _) in files {
        let (path, _) = write_doc(&dir, name, bytes);
        paths.push(path);
    }
    let before = snapshot(&paths);
    let reversed: Vec<PathBuf> = paths.iter().rev().cloned().collect();
    for strict in [false, true] {
        for order in [&paths, &reversed] {
            let report = TeffService::check_paths(order, strict).unwrap();
            assert_eq!(report.code, 1);
            assert_eq!(report.files.len(), files.len());
            for file in &report.files {
                assert_eq!(file.status, "invalid", "{}", file.path);
                assert!(!file.diagnostics.is_empty(), "{}", file.path);
                assert!(
                    file.diagnostics
                        .iter()
                        .all(|diagnostic| !diagnostic.message.is_empty()
                            && diagnostic.span.is_some())
                );
                assert!(
                    file.diagnostics
                        .iter()
                        .any(|diagnostic| diagnostic.discussion_id.is_some()),
                    "{}",
                    file.path
                );
                assert!(
                    file.diagnostics.iter().any(|diagnostic| {
                        files.iter().any(|(_, _, kind)| *kind == diagnostic.kind)
                    }),
                    "{}",
                    file.path
                );
            }
        }
    }
    assert_eq!(before, snapshot(&paths));
}

#[test]
fn a23_ci_unreadable_and_no_input_errors_dominate() {
    let dir = tempdir().expect("tempdir");
    let (invalid, _) = write_doc(&dir, "invalid.md", ROOT_MISMATCH);
    let missing = dir.path().join("missing.md");
    let invalid_before = fs::read(&invalid).unwrap();

    for strict in [false, true] {
        let empty: Vec<PathBuf> = Vec::new();
        let report = TeffService::check_paths(&empty, strict).unwrap();
        assert_eq!(report.code, 2);
        assert!(report.files.is_empty());

        let missing_report = TeffService::check_paths(&[&missing], strict).unwrap();
        assert_eq!(missing_report.code, 2);
        assert_eq!(missing_report.files.len(), 1);
        assert!(!missing_report.files[0].readable);
        assert_eq!(missing_report.files[0].status, "unreadable");
        assert!(
            missing_report.files[0]
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.kind == "ReadError")
        );

        for order in [
            vec![missing.clone(), invalid.clone()],
            vec![invalid.clone(), missing.clone()],
        ] {
            let report = TeffService::check_paths(&order, strict).unwrap();
            assert_eq!(report.code, 2);
            assert_eq!(report.files.len(), 2);
            assert!(report.files.iter().any(|file| !file.readable));
            assert!(report.files.iter().any(|file| file.status == "invalid"));
            assert!(report.files.iter().all(|file| !file.diagnostics.is_empty()));
        }
    }
    assert_eq!(fs::read(&invalid).unwrap(), invalid_before);
}

#[test]
fn a24_ci_is_read_only_and_reports_every_input() {
    let dir = tempdir().expect("tempdir");
    let (valid, _) = write_doc(&dir, "valid.md", VALID);
    let (stale, _) = write_doc(&dir, "stale.md", STALE_TARGET);
    let (corrupt, _) = write_doc(&dir, "corrupt.md", ROOT_MISMATCH);
    let (orphan, _) = write_doc(&dir, "orphan.md", ORPHAN_MARKER);
    let paths = vec![valid, stale, corrupt, orphan];
    let before = snapshot(&paths);
    let entries_before: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();

    for strict in [false, true] {
        let report = TeffService::check_paths(&paths, strict).unwrap();
        assert_eq!(report.files.len(), paths.len());
        for (path, file) in paths.iter().zip(&report.files) {
            assert_eq!(file.path, path.display().to_string());
            if file.path.ends_with("valid.md") {
                assert_eq!(file.status, "ok");
                assert!(file.diagnostics.is_empty());
            } else {
                assert!(!file.diagnostics.is_empty(), "{}", file.path);
                assert!(file.diagnostics.iter().all(|diagnostic| {
                    !diagnostic.message.is_empty() && diagnostic.span.is_some()
                }));
            }
            if file.path.ends_with("stale.md") {
                assert_eq!(file.diagnostics.len(), 1);
                assert_eq!(file.diagnostics[0].kind, "DesynchronizedTarget");
                assert!(file.diagnostics[0].discussion_id.is_some());
                assert_eq!(file.status, if strict { "invalid" } else { "ok" });
            }
            if file.path.ends_with("corrupt.md") || file.path.ends_with("orphan.md") {
                assert_eq!(file.status, "invalid");
                assert!(
                    file.diagnostics
                        .iter()
                        .any(|diagnostic| diagnostic.discussion_id.is_some())
                );
            }
        }
    }
    assert_eq!(before, snapshot(&paths));
    let entries_after: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries_before.len(), entries_after.len());
}
