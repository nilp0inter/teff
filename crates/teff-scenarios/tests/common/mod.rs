#![allow(dead_code)]

pub mod compare;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use teff_service::{
    AddCommentRequest, ContentToken, DocumentToken, DocumentView, GitCommitRequest, GitPushRequest,
    SuggestRequest, TeffService,
};
use tempfile::TempDir;

pub const VALID: &[u8] = include_bytes!("../fixtures/valid.md");
pub const STALE_TARGET: &[u8] = include_bytes!("../fixtures/stale-target.md");
pub const ROOT_MISMATCH: &[u8] = include_bytes!("../fixtures/root-mismatch.md");
pub const MALFORMED_XML: &[u8] = include_bytes!("../fixtures/malformed-xml.md");
pub const ORPHAN_MARKER: &[u8] = include_bytes!("../fixtures/orphan-marker.md");
pub const DUPLICATE_MARKER: &[u8] = include_bytes!("../fixtures/duplicate-marker.md");
pub const AMBIGUOUS: &[u8] = include_bytes!("../fixtures/ambiguous-boundaries.md");
pub const SHARED_OCCURRENCE: &[u8] = include_bytes!("../fixtures/shared-occurrence.md");
pub const ATTRIBUTE_LEAKAGE: &[u8] = include_bytes!("../fixtures/attribute-only-leakage.md");
pub const PROPOSAL_VERSION: &[u8] = include_bytes!("../fixtures/proposal-version.md");
pub const EXTERNAL_WHITESPACE: &[u8] = include_bytes!("../fixtures/external-whitespace.md");
pub const EXTERNAL_INSERTION: &[u8] =
    include_bytes!("../fixtures/external-insertion-before-selection.md");
pub const MARKER_MOVE: &[u8] = include_bytes!("../fixtures/marker-move.md");

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

pub fn write_doc(dir: &TempDir, name: &str, bytes: &[u8]) -> (PathBuf, DocumentView) {
    let path = dir.path().join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create document parent");
    }
    fs::write(&path, bytes).expect("write document");
    let view = TeffService::open_document(&path).expect("open document");
    (path, view)
}

pub fn write_repo_doc(repo: &Path, relative: &str, bytes: &[u8]) -> (PathBuf, DocumentView) {
    let path = repo.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create document parent");
    }
    fs::write(&path, bytes).expect("write document");
    let view = TeffService::open_document(&path).expect("open document");
    (path, view)
}

pub fn comment(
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

pub fn suggest(
    path: &Path,
    token: &ContentToken,
    discussion_id: &str,
    replacement: &str,
    reason: &str,
) -> DocumentView {
    TeffService::suggest(
        path,
        token,
        &SuggestRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.to_owned(),
            replacement: replacement.to_owned(),
            reason: reason.to_owned(),
        },
    )
    .expect("suggest")
}

pub fn definition_segment(raw: &[u8], id: &str) -> Vec<u8> {
    let text = std::str::from_utf8(raw).expect("UTF-8 document");
    let header = format!("[^teff-{id}]:");
    let start = text.find(&header).expect("definition header");
    let close = text[start..]
        .find("    </details>")
        .expect("definition close")
        + start;
    let end = text[close..]
        .find('\n')
        .map(|offset| close + offset + 1)
        .unwrap_or(text.len());
    raw[start..end].to_vec()
}

pub fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

pub fn git(cwd: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("run git")
}

pub fn git_ok(cwd: &Path, args: &[&str]) -> String {
    let output = git(cwd, args);
    assert!(
        output.status.success(),
        "git {:?} failed: {} {}",
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub fn configure_signing(repo: &Path, key: &Path, allowed: &Path) {
    git_ok(repo, &["config", "user.name", "Teff Scenario"]);
    git_ok(repo, &["config", "user.email", "teff@example.com"]);
    git_ok(repo, &["config", "gpg.format", "ssh"]);
    git_ok(repo, &["config", "user.signingKey", key.to_str().unwrap()]);
    git_ok(
        repo,
        &[
            "config",
            "gpg.ssh.allowedSignersFile",
            allowed.to_str().unwrap(),
        ],
    );
    git_ok(repo, &["config", "commit.gpgSign", "false"]);
}

pub fn init_signed_repo(dir: &TempDir, name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let key = dir.path().join("id_ed25519");
    let status = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f", key.to_str().unwrap()])
        .status()
        .expect("ssh-keygen");
    assert!(status.success());
    let public = fs::read_to_string(key.with_extension("pub")).expect("read public key");
    let allowed = dir.path().join("allowed_signers");
    fs::write(&allowed, format!("teff@example.com {}\n", public.trim()))
        .expect("write allowed signers");
    let repo = dir.path().join(name);
    fs::create_dir_all(&repo).expect("create repo");
    git_ok(&repo, &["init", "-q", "-b", "main"]);
    configure_signing(&repo, &key, &allowed);
    (repo, key, allowed)
}

pub fn init_bare_remote(dir: &TempDir, name: &str) -> PathBuf {
    let remote = dir.path().join(name);
    fs::create_dir_all(&remote).expect("create remote");
    git_ok(&remote, &["init", "-q", "--bare", "-b", "main"]);
    remote
}

pub fn clone_signed(
    dir: &TempDir,
    remote: &Path,
    name: &str,
    key: &Path,
    allowed: &Path,
) -> PathBuf {
    let clone = dir.path().join(name);
    git_ok(
        dir.path(),
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    configure_signing(&clone, key, allowed);
    clone
}

pub fn commit_document(
    repo: &Path,
    relative: &str,
    token: &ContentToken,
    expected_head: Option<String>,
    message: &str,
) -> String {
    TeffService::git_commit_signed(
        repo,
        &GitCommitRequest {
            expected_head,
            message: message.to_owned(),
            documents: vec![DocumentToken {
                path: relative.to_owned(),
                content_token: token.clone(),
            }],
        },
    )
    .expect("guarded signed commit")
    .commit
}

pub fn push_main(repo: &Path, head: &str) {
    TeffService::git_push_main(
        repo,
        &GitPushRequest {
            expected_head: head.to_owned(),
            remote: "origin".to_owned(),
        },
    )
    .expect("guarded push");
}

pub fn commit_parents(repo: &Path, revision: &str) -> Vec<String> {
    git_ok(repo, &["rev-list", "--parents", "-n", "1", revision])
        .split_whitespace()
        .skip(1)
        .map(str::to_owned)
        .collect()
}

pub fn head(repo: &Path) -> String {
    git_ok(repo, &["rev-parse", "HEAD"]).trim().to_owned()
}

pub fn assert_commit_signed(repo: &Path, revision: &str) {
    git_ok(repo, &["verify-commit", revision]);
}
