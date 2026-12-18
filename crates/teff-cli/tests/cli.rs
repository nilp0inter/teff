use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use tempfile::tempdir;

fn teff() -> Command {
    Command::new(env!("CARGO_BIN_EXE_teff"))
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn stdout_of(assertion: &assert_cmd::assert::Assert) -> String {
    String::from_utf8_lossy(&assertion.get_output().stdout).into_owned()
}

fn stderr_of(assertion: &assert_cmd::assert::Assert) -> String {
    String::from_utf8_lossy(&assertion.get_output().stderr).into_owned()
}

#[test]
fn single_valid_file_passes() {
    let path = fixture("valid.md");
    let assertion = teff().arg("check").arg(&path).assert().code(0).stderr("");
    let stdout = stdout_of(&assertion);
    assert!(stdout.contains(&format!("{}: ok", path.display())));
    assert!(!stdout.contains("warning"));
    assert!(!stdout.contains("error"));
}

#[test]
fn open_discussions_and_pending_suggestions_pass_in_both_modes() {
    let path = fixture("valid.md");
    for strict in [false, true] {
        let mut command = teff();
        command.arg("check");
        if strict {
            command.arg("--strict");
        }
        let assertion = command.arg(&path).assert().code(0).stderr("");
        let stdout = stdout_of(&assertion);
        assert!(stdout.contains(&format!("{}: ok", path.display())));
        assert!(!stdout.contains("invalid"));
    }
}

#[test]
fn plain_markdown_passes_in_both_modes() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("plain.md");
    fs::write(&path, "# Notes\n\nOrdinary Markdown only.\n").unwrap();

    for strict in [false, true] {
        let mut command = teff();
        command.arg("check");
        if strict {
            command.arg("--strict");
        }
        let assertion = command.arg(&path).assert().code(0).stderr("");
        let stdout = stdout_of(&assertion);
        assert!(stdout.contains(&format!("{}: ok", path.display())));
    }
}

#[test]
fn stale_target_warns_and_exits_zero_by_default() {
    let path = fixture("stale-target.md");
    let assertion = teff().arg("check").arg(&path).assert().code(0).stderr("");
    let stdout = stdout_of(&assertion);
    assert!(stdout.contains(&format!("{}: ok", path.display())));
    assert!(stdout.contains("warning [DesynchronizedTarget]"));
    assert!(stdout.contains("discussion 0190a5e0-0000-7000-8000-000000000031"));
    assert!(stdout.contains("bytes "));
}

#[test]
fn strict_mode_fails_stale_target() {
    let path = fixture("stale-target.md");
    let assertion = teff()
        .args(["check", "--strict"])
        .arg(&path)
        .assert()
        .code(1)
        .stderr("");
    let stdout = stdout_of(&assertion);
    assert!(stdout.contains(&format!("{}: invalid", path.display())));
    assert!(stdout.contains("warning [DesynchronizedTarget]"));
    assert!(stdout.contains("discussion 0190a5e0-0000-7000-8000-000000000031"));
}

#[test]
fn invalid_categories_fail_with_location_discussion_and_reason() {
    let cases = [
        (
            "root-mismatch.md",
            "RootMismatch",
            "0190a5e0-0000-7000-8000-000000000041",
            "stored root does not match",
        ),
        (
            "malformed-xml.md",
            "MalformedXml",
            "0190a5e0-0000-7000-8000-000000000061",
            "malformed metadata XML",
        ),
        (
            "orphan-marker.md",
            "OrphanMarker",
            "0190a5e0-0000-7000-8000-000000000021",
            "no matching document-end footnote definition",
        ),
        (
            "duplicate-marker.md",
            "DuplicateMarker",
            "0190a5e0-0000-7000-8000-000000000051",
            "duplicate Teff marker label",
        ),
        (
            "ambiguous-boundaries.md",
            "AmbiguousBoundary",
            "",
            "missing explicit `</details>` metadata terminator",
        ),
    ];

    for (name, kind, discussion, reason) in cases {
        let path = fixture(name);
        let assertion = teff().arg("check").arg(&path).assert().code(1);
        let stdout = stdout_of(&assertion);
        assert!(
            stdout.contains(&format!("{}: invalid", path.display())),
            "{name}: {stdout}"
        );
        assert!(
            stdout.contains(&format!("error [{kind}]:")),
            "{name}: {stdout}"
        );
        assert!(stdout.contains("bytes "), "{name}: {stdout}");
        assert!(stdout.contains(reason), "{name}: {stdout}");
        if !discussion.is_empty() {
            assert!(
                stdout.contains(&format!("(discussion {discussion})")),
                "{name}: {stdout}"
            );
        }
    }
}

#[test]
fn multiple_files_check_every_input_and_unreadable_dominates() {
    let directory = tempdir().unwrap();
    let missing = directory.path().join("missing.md");
    let valid = fixture("valid.md");
    let invalid = fixture("root-mismatch.md");

    let first = teff()
        .arg("check")
        .arg(&missing)
        .arg(&invalid)
        .arg(&valid)
        .assert()
        .code(2);
    let first_stdout = stdout_of(&first);
    assert!(first_stdout.contains(&format!("{}: unreadable", missing.display())));
    assert!(first_stdout.contains(&format!("{}: invalid", invalid.display())));
    assert!(first_stdout.contains(&format!("{}: ok", valid.display())));
    assert!(first_stdout.contains("error [ReadError]:"));
    assert!(first_stdout.contains("error [RootMismatch]:"));

    let second = teff()
        .arg("check")
        .arg(&invalid)
        .arg(&missing)
        .arg(&valid)
        .assert()
        .code(2);
    let second_stdout = stdout_of(&second);
    assert!(second_stdout.contains(&format!("{}: unreadable", missing.display())));
    assert!(second_stdout.contains(&format!("{}: invalid", invalid.display())));
    assert!(second_stdout.contains(&format!("{}: ok", valid.display())));

    let repeat = teff()
        .arg("check")
        .arg(&missing)
        .arg(&invalid)
        .arg(&valid)
        .assert()
        .code(2);
    assert_eq!(first_stdout, stdout_of(&repeat));
}

#[test]
fn no_arguments_is_an_invocation_error() {
    let assertion = teff().arg("check").assert().code(2);
    let stderr = stderr_of(&assertion);
    assert!(!stderr.is_empty());
    assert!(stderr.contains("Usage") || stderr.contains("PATH") || stderr.contains("required"));
}

#[test]
fn missing_path_is_unreadable_error() {
    let directory = tempdir().unwrap();
    let missing = directory.path().join("absent.md");
    let assertion = teff()
        .arg("check")
        .arg(&missing)
        .assert()
        .code(2)
        .stderr("");
    let stdout = stdout_of(&assertion);
    assert!(stdout.contains(&format!("{}: unreadable", missing.display())));
    assert!(stdout.contains("error [ReadError]:"));
}

#[test]
fn checking_never_changes_input_bytes_or_directory_contents() {
    let directory = tempdir().unwrap();
    let names = [
        "valid.md",
        "stale-target.md",
        "root-mismatch.md",
        "malformed-xml.md",
    ];
    let mut paths = Vec::new();
    for name in names {
        let destination = directory.path().join(name);
        fs::copy(fixture(name), &destination).unwrap();
        paths.push(destination);
    }

    let snapshot = |root: &Path| {
        let mut entries = BTreeMap::new();
        for entry in fs::read_dir(root).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            entries.insert(name, fs::read(entry.path()).unwrap());
        }
        entries
    };
    let before = snapshot(directory.path());

    let assertion = teff().arg("check").args(&paths).assert().code(1).stderr("");
    let stdout = stdout_of(&assertion);
    assert!(stdout.contains("valid.md: ok"));
    assert!(stdout.contains("stale-target.md: ok"));
    assert!(stdout.contains("root-mismatch.md: invalid"));
    assert!(stdout.contains("malformed-xml.md: invalid"));

    teff()
        .args(["check", "--strict"])
        .args(&paths)
        .assert()
        .code(1);

    let after = snapshot(directory.path());
    assert_eq!(before, after);
}

#[test]
fn b08_process_preserves_argument_order_alias_display_and_exit_codes() {
    let directory = tempdir().unwrap();
    let valid = directory.path().join("valid.md");
    let alias = directory.path().join("sub/../valid.md");
    let invalid = directory.path().join("invalid.md");
    let missing = directory.path().join("missing.md");
    fs::create_dir_all(directory.path().join("sub")).unwrap();
    fs::write(&valid, b"plain markdown\n").unwrap();
    fs::copy(fixture("orphan-marker.md"), &invalid).unwrap();
    let missing_error = fs::read(&missing).unwrap_err().to_string();

    let valid_block = |path: &Path| format!("{}: ok\n", path.display());
    let invalid_block = || {
        let path = invalid.display();
        format!(
            "{path}: invalid\n{path}: bytes 15..59: error [OrphanMarker]: Teff marker has no matching document-end footnote definition (discussion 0190a5e0-0000-7000-8000-000000000021)\n"
        )
    };
    let missing_block = || {
        format!(
            "{}: unreadable\n{}: error [ReadError]: {}\n",
            missing.display(),
            missing.display(),
            missing_error
        )
    };

    // The CLI preserves each argument's display path. The alias retains
    // `sub/../valid.md` instead of being canonicalized.
    let expected_forward = format!(
        "{}{}{}{}{}",
        valid_block(&valid),
        valid_block(&alias),
        invalid_block(),
        invalid_block(),
        missing_block()
    );
    let expected_reverse = format!(
        "{}{}{}{}{}",
        missing_block(),
        invalid_block(),
        invalid_block(),
        valid_block(&alias),
        valid_block(&valid)
    );
    let forward = vec![
        valid.clone(),
        alias.clone(),
        invalid.clone(),
        invalid.clone(),
        missing.clone(),
    ];
    let reverse = vec![
        missing.clone(),
        invalid.clone(),
        invalid.clone(),
        alias.clone(),
        valid.clone(),
    ];

    for strict in [false, true] {
        for (paths, expected) in [(&forward, &expected_forward), (&reverse, &expected_reverse)] {
            let mut command = teff();
            command.arg("check");
            if strict {
                command.arg("--strict");
            }
            let assertion = command.args(paths).assert().code(2).stderr("");
            let stdout = stdout_of(&assertion);
            assert_eq!(stdout.as_str(), expected.as_str(), "strict={strict}");
            assert!(stdout.contains(&format!("{}: ok\n", alias.display())));
            assert!(stdout.contains("bytes 15..59"));
            assert_eq!(stderr_of(&assertion).as_str(), "");
        }
    }
}
