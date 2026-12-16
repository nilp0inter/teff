//! External-editor mutation checks through the teff-service open/check boundary.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use tempfile::TempDir;
use teff_service::{CheckReport, ContentToken, DocumentView, TeffService};

static SERVICE_TEMP: LazyLock<TempDir> = LazyLock::new(|| {
    tempfile::Builder::new()
        .prefix("teff-fuzz-service-")
        .tempdir()
        .expect("create service fuzz tempdir")
});

fn directory_entries(directory: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<PathBuf> = fs::read_dir(directory)
        .expect("read test directory")
        .map(|entry| entry.expect("directory entry").path())
        .collect();
    entries.sort();
    entries
}

fn check_status_name(code: u8) -> &'static str {
    match code {
        0 => "ok",
        1 => "invalid",
        2 => "unreadable",
        other => panic!("unexpected check status rank {other}"),
    }
}

fn assert_check_report(
    report: &CheckReport,
    strict: bool,
    readable: bool,
    expected_status: &str,
    expected_code: u8,
    token: Option<&ContentToken>,
    view: Option<&DocumentView>,
) {
    assert_eq!(report.strict, strict, "report strict flag disagrees");
    assert_eq!(
        report.status, expected_status,
        "check status `{}` is outside expected classification",
        report.status
    );
    assert!(
        matches!(report.status.as_str(), "ok" | "invalid" | "unreadable"),
        "unexpected report status `{}`",
        report.status
    );
    assert_eq!(report.code, expected_code);
    assert!(report.code <= 2, "unexpected status rank {}", report.code);
    assert_eq!(report.files.len(), 1, "single path must yield one file view");
    let file = &report.files[0];
    assert_eq!(file.readable, readable, "file readability disagrees");
    assert!(
        matches!(file.status.as_str(), "ok" | "invalid" | "unreadable"),
        "unexpected file status `{}`",
        file.status
    );
    assert_eq!(
        file.status, report.status,
        "single-file status differs from aggregate status"
    );
    assert_eq!(file.code, report.code);
    assert_eq!(file.content_token.as_ref(), token);
    if let Some(view) = view {
        assert!(file.readable);
        assert_eq!(file.valid, view.valid);
        assert_eq!(file.has_stale, view.has_stale);
    } else {
        assert!(!file.readable);
        assert!(!file.valid);
        assert!(file.diagnostics.iter().any(|item| item.kind == "ReadError"));
    }
}

/// Writes `data` at `path` as an externally edited document, then verifies
/// open/check total classification and that the document or directory is untouched.
pub fn check_service_external(data: &[u8], path: &Path) {
    let directory = path.parent().expect("fixture path must have a parent");
    fs::write(path, data).expect("write external fixture");
    let before_bytes = fs::read(path).expect("read external fixture");
    assert_eq!(before_bytes, data);
    let before_entries = directory_entries(directory);
    let before_metadata = fs::metadata(path).expect("fixture metadata");
    let before_len = before_metadata.len();
    #[cfg(unix)]
    let before_inode = std::os::unix::fs::MetadataExt::ino(&before_metadata);

    let token = ContentToken::from_bytes(data);
    let view = TeffService::open_document(path)
        .unwrap_or_else(|error| panic!("readable external document must open: {error:?}"));
    assert_eq!(view.path, path.display().to_string());
    assert_eq!(view.content_token, token, "content token disagrees");
    assert_eq!(view.raw_bytes, data.len(), "raw byte count disagrees");
    assert!(
        matches!(
            view.outcome.as_str(),
            "clean" | "desynchronized" | "invalid"
        ),
        "unexpected open outcome `{}`",
        view.outcome
    );
    match view.outcome.as_str() {
        "clean" => {
            assert!(view.valid, "clean document marked invalid");
            assert!(!view.has_stale, "clean document marked stale");
            assert!(!view.ambiguous, "clean document marked ambiguous");
        }
        "desynchronized" => {
            assert!(view.valid, "desynchronized document marked invalid");
            assert!(view.has_stale, "desynchronized document lacks stale target");
            assert!(!view.ambiguous, "desynchronized document marked ambiguous");
        }
        "invalid" => {
            assert!(!view.valid, "invalid document marked valid");
        }
        _ => unreachable!(),
    }
    if view.ambiguous {
        assert!(!view.valid, "ambiguous document marked valid");
    }
    if !view.valid {
        assert!(
            view.quarantine.commit_blocked,
            "invalid document does not block commits"
        );
    } else {
        assert!(
            !view.quarantine.commit_blocked,
            "valid document unexpectedly blocks commits"
        );
    }
    for discussion in &view.discussions {
        assert!(
            matches!(discussion.health.as_str(), "clean" | "desync" | "bad"),
            "unexpected discussion health `{}`",
            discussion.health
        );
        match discussion.health.as_str() {
            "clean" => assert!(discussion.synced, "clean discussion marked unsynced"),
            "desync" => assert!(!discussion.synced, "desync discussion marked synced"),
            _ => {}
        }
    }

    let default_report =
        TeffService::check_paths(&[path], false).expect("check_paths default must not fail");
    let strict_report =
        TeffService::check_paths(&[path], true).expect("check_paths strict must not fail");
    let expected_default_code = if view.valid { 0 } else { 1 };
    let expected_strict_code = if view.valid && !view.has_stale { 0 } else { 1 };
    assert_check_report(
        &default_report,
        false,
        true,
        check_status_name(expected_default_code),
        expected_default_code,
        Some(&token),
        Some(&view),
    );
    assert_check_report(
        &strict_report,
        true,
        true,
        check_status_name(expected_strict_code),
        expected_strict_code,
        Some(&token),
        Some(&view),
    );

    let missing = directory.join("missing-document.md");
    assert!(!missing.exists(), "missing path fixture unexpectedly exists");
    let unreadable_report =
        TeffService::check_paths(&[&missing], false).expect("check_paths missing must not fail");
    assert_check_report(
        &unreadable_report,
        false,
        false,
        "unreadable",
        2,
        None,
        None,
    );
    assert!(
        TeffService::open_document(&missing).is_err(),
        "unreadable document must not open"
    );

    assert_eq!(
        fs::read(path).expect("re-read external fixture after open/check"),
        data,
        "open/check modified the document bytes"
    );
    let after_metadata = fs::metadata(path).expect("fixture metadata after open/check");
    assert_eq!(
        after_metadata.len(),
        before_len,
        "open/check changed the document size"
    );
    #[cfg(unix)]
    assert_eq!(
        std::os::unix::fs::MetadataExt::ino(&after_metadata),
        before_inode,
        "open/check replaced the document inode"
    );
    assert_eq!(
        directory_entries(directory),
        before_entries,
        "open/check created, removed, or renamed files in the document directory"
    );
}

/// Fuzz target entry point using one reusable directory per worker process.
pub fn run_service_external(data: &[u8]) {
    let path = SERVICE_TEMP.path().join("document.md");
    check_service_external(data, &path);
}
