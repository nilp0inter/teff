mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{generate_ssh_key, TestContext};
use teff_git::{
    Git, GitError, HeadState, MergeOutcome, PreparedMerge, PushStatus, SignatureFormat,
    SignatureStatus, StatusKind,
};

#[test]
fn discover_status_and_stage_exact_paths() {
    let ctx = TestContext::new("stage");
    let repo = ctx.init_repo("repo");
    let nested = repo.join("docs");
    fs::create_dir_all(&nested).expect("create docs dir");

    let git = ctx.open(&repo);
    let nested_git = ctx.open(&nested);
    assert_eq!(nested_git.root(), git.root());

    let outside = ctx.temp.path().join("outside");
    fs::create_dir_all(&outside).expect("create outside dir");
    let error = Git::open_with_env(&outside, ctx.git_env()).unwrap_err();
    match error {
        GitError::NotRepository { path, diagnostics } => {
            assert_eq!(path, outside);
            assert_eq!(diagnostics.operation, "discover");
            assert!(!diagnostics.stderr.is_empty());
        }
        other => panic!("expected NotRepository, got {other:?}"),
    }

    let status = git.status().expect("initial status");
    assert_eq!(
        status.head,
        HeadState::Branch {
            name: "main".to_owned(),
            commit: None,
        }
    );
    assert!(status.is_on_main());
    assert!(status.is_clean());
    assert_eq!(status.upstream, None);
    assert_eq!(status.ahead, None);
    assert_eq!(status.behind, None);

    ctx.write(&repo, "docs/a.teff", b"alpha\n");
    ctx.write(&repo, "docs/b.teff", b"beta\n");
    ctx.write(&repo, "star*.teff", b"literal\n");
    ctx.write(&repo, "starA.teff", b"other\n");

    let staged = git
        .stage_documents(&[Path::new("docs/a.teff"), Path::new("star*.teff")])
        .expect("stage exact paths");
    assert_eq!(
        staged.paths,
        vec![PathBuf::from("docs/a.teff"), PathBuf::from("star*.teff")]
    );
    assert_eq!(staged.diagnostics.exit_code, Some(0));

    let status = git.status().expect("status after staging");
    let ordinary: Vec<_> = status
        .entries
        .iter()
        .filter(|entry| entry.kind == StatusKind::Ordinary)
        .collect();
    assert_eq!(ordinary.len(), 2);
    assert!(status.entries.iter().any(|entry| {
        entry.path == Path::new("docs/a.teff")
            && entry.index_status == Some('A')
            && entry.worktree_status == Some('.')
    }));
    assert!(status
        .entries
        .iter()
        .any(|entry| { entry.path == Path::new("star*.teff") && entry.index_status == Some('A') }));
    assert!(status.entries.iter().any(|entry| {
        entry.path == Path::new("starA.teff") && entry.kind == StatusKind::Untracked
    }));
    assert!(status.entries.iter().any(|entry| {
        entry.path == Path::new("docs/b.teff") && entry.kind == StatusKind::Untracked
    }));
    assert!(!status.entries.iter().any(|entry| {
        entry.index_status.is_some()
            && entry.path != Path::new("docs/a.teff")
            && entry.path != Path::new("star*.teff")
    }));

    assert!(matches!(
        git.stage_documents::<&str>(&[]),
        Err(GitError::InvalidArgument { name: "paths", .. })
    ));
    match git
        .stage_documents(&[Path::new("docs")])
        .expect_err("directories must be rejected")
    {
        GitError::InvalidPath { path, reason } => {
            assert_eq!(path, Path::new("docs"));
            assert!(reason.contains("directories"));
        }
        other => panic!("expected InvalidPath, got {other:?}"),
    }
    for bad in [
        Path::new("../escape.teff"),
        Path::new("/abs.teff"),
        Path::new(".git/config"),
        Path::new("docs/../docs/a.teff"),
        Path::new("docs/"),
    ] {
        assert!(
            matches!(
                git.stage_documents(&[bad]),
                Err(GitError::InvalidPath { .. })
            ),
            "expected InvalidPath for {}",
            bad.display()
        );
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        use std::os::unix::net::UnixListener;

        symlink("docs/a.teff", repo.join("docs/link.teff")).expect("create final symlink");
        match git
            .stage_documents(&[Path::new("docs/link.teff")])
            .expect_err("final symlinks must be rejected")
        {
            GitError::InvalidPath { path, reason } => {
                assert_eq!(path, Path::new("docs/link.teff"));
                assert!(reason.contains("symlink"), "unexpected reason: {reason}");
            }
            other => panic!("expected InvalidPath, got {other:?}"),
        }

        let socket_path = repo.join("docs/socket.teff");
        let _listener = UnixListener::bind(&socket_path).expect("bind unix socket");
        match git
            .stage_documents(&[Path::new("docs/socket.teff")])
            .expect_err("non-regular files must be rejected")
        {
            GitError::InvalidPath { path, reason } => {
                assert_eq!(path, Path::new("docs/socket.teff"));
                assert!(
                    reason.contains("regular file"),
                    "unexpected reason: {reason}"
                );
            }
            other => panic!("expected InvalidPath, got {other:?}"),
        }
    }

    ctx.commit_paths(&repo, &["docs/a.teff"], "track a", true);
    fs::remove_file(repo.join("docs/a.teff")).expect("remove tracked document");
    let deletion = git
        .stage_documents(&[Path::new("docs/a.teff")])
        .expect("stage deletion of a missing tracked document");
    assert_eq!(deletion.paths, vec![PathBuf::from("docs/a.teff")]);
    let status = git.status().expect("status after deletion");
    let deleted = status
        .entries
        .iter()
        .find(|entry| entry.path == Path::new("docs/a.teff"))
        .expect("deleted status entry");
    assert_eq!(deleted.kind, StatusKind::Ordinary);
    assert_eq!(deleted.index_status, Some('D'));
    assert_eq!(deleted.worktree_status, Some('.'));
}

#[test]
fn signed_commit_verification_and_history_bytes() {
    let ctx = TestContext::new("sign");
    let repo = ctx.init_repo("repo");
    let git = ctx.open(&repo);

    let version_one = b"line one\r\nline two\x00binary\n";
    ctx.write(&repo, "docs/note.teff", version_one);
    ctx.write(&repo, "docs/other.teff", b"other\n");

    let staged = git
        .stage_documents(&[Path::new("docs/note.teff")])
        .expect("stage note");
    assert_eq!(staged.paths, vec![PathBuf::from("docs/note.teff")]);

    let commit_one = git
        .commit_signed("add note\n\nInitial revision.")
        .expect("commit");
    assert_eq!(commit_one.branch, "main");
    assert_eq!(commit_one.commit, ctx.rev_parse(&repo, "HEAD"));
    assert_eq!(commit_one.diagnostics.exit_code, Some(0));
    assert!(git.status().expect("status").entries.iter().any(|entry| {
        entry.path == Path::new("docs/other.teff") && entry.kind == StatusKind::Untracked
    }));

    let signature = git
        .verify_commit_signature("main")
        .expect("verify signed commit");
    assert_eq!(signature.commit, commit_one.commit);
    assert_eq!(signature.format, Some(SignatureFormat::Ssh));
    assert_eq!(signature.status, SignatureStatus::Good);
    assert!(signature.is_signed());
    assert!(signature.is_valid());
    assert_eq!(signature.signer.as_deref(), Some("teff@example.com"));
    assert!(signature
        .key
        .as_deref()
        .unwrap_or("")
        .starts_with("SHA256:"));
    assert!(signature
        .fingerprint
        .as_deref()
        .unwrap_or("")
        .starts_with("SHA256:"));
    assert_eq!(signature.diagnostics.exit_code, Some(0));
    assert!(!signature.diagnostics.stderr.is_empty());

    let version_two = b"line one\r\nchanged\n";
    ctx.write(&repo, "docs/note.teff", version_two);
    let commit_two = ctx.commit_paths(&repo, &["docs/note.teff"], "second", true);
    assert_ne!(commit_one.commit, commit_two);
    assert_eq!(
        git.read_document_bytes(&commit_one.commit, "docs/note.teff")
            .expect("read first bytes"),
        version_one
    );
    assert_eq!(
        git.read_document_bytes("HEAD", Path::new("docs/note.teff"))
            .expect("read head bytes"),
        version_two
    );
    assert_eq!(
        git.read_document_bytes(&commit_two, "docs/note.teff")
            .expect("read second bytes"),
        version_two
    );
    let missing = git
        .read_document_bytes("HEAD", "docs/missing.teff")
        .expect_err("missing document must fail");
    match missing {
        GitError::InvalidPath { path, reason } => {
            assert_eq!(path, Path::new("docs/missing.teff"));
            assert!(
                reason.contains("does not exist"),
                "unexpected reason: {reason}"
            );
        }
        other => panic!("expected InvalidPath, got {other:?}"),
    }
    let tree_error = git
        .read_document_bytes(&commit_two, "docs")
        .expect_err("directory trees must be rejected");
    match tree_error {
        GitError::InvalidPath { path, reason } => {
            assert_eq!(path, Path::new("docs"));
            assert!(
                reason.contains("directory tree"),
                "unexpected reason: {reason}"
            );
        }
        other => panic!("expected InvalidPath, got {other:?}"),
    }
    assert!(matches!(
        git.read_document_bytes("-bad", "docs/note.teff"),
        Err(GitError::InvalidArgument {
            name: "revision",
            ..
        })
    ));

    ctx.write(&repo, "docs/unsigned.teff", b"unsigned\n");
    ctx.git_ok(&repo, &["add", "--", "docs/unsigned.teff"]);
    ctx.git_ok(&repo, &["commit", "--no-gpg-sign", "-m", "unsigned"]);
    let unsigned_commit = ctx.rev_parse(&repo, "HEAD");
    let unsigned = git
        .verify_commit_signature(&unsigned_commit)
        .expect("inspect unsigned commit");
    assert_eq!(unsigned.format, None);
    assert_eq!(unsigned.status, SignatureStatus::NoSignature);
    assert!(!unsigned.is_signed());
    assert!(!unsigned.is_valid());

    let other_public_key = generate_ssh_key(&ctx.temp.path().join("other_key"));
    ctx.write(&repo, "docs/untrusted.teff", b"untrusted\n");
    ctx.git_ok(&repo, &["add", "--", "docs/untrusted.teff"]);
    let override_key = format!(
        "user.signingKey={}",
        other_public_key.to_str().expect("UTF-8 key path")
    );
    ctx.git_ok(
        &repo,
        &[
            "-c",
            &override_key,
            "commit",
            "-S",
            "-m",
            "untrusted signer",
        ],
    );
    let untrusted_commit = ctx.rev_parse(&repo, "HEAD");
    let untrusted = git
        .verify_commit_signature(&untrusted_commit)
        .expect("inspect untrusted signature");
    assert_eq!(untrusted.format, Some(SignatureFormat::Ssh));
    assert_eq!(untrusted.status, SignatureStatus::GoodUnknownValidity);
    assert!(!untrusted.is_valid());
    assert!(untrusted.signer.is_none());
    assert_eq!(untrusted.diagnostics.exit_code, Some(1));
    let combined = format!(
        "{}{}",
        untrusted.diagnostics.stdout_lossy(),
        untrusted.diagnostics.stderr_lossy()
    );
    assert!(combined.contains("No principal matched"));

    let link_target_file = ctx.temp.path().join("link-target.txt");
    fs::write(&link_target_file, b"docs/note.teff\n").expect("write symlink target");
    let link_target_oid = ctx
        .git_ok(
            &repo,
            &[
                "hash-object",
                "-w",
                link_target_file.to_str().expect("UTF-8 target path"),
            ],
        )
        .trim()
        .to_owned();
    let symlink_entry = format!("120000,{link_target_oid},docs/link.teff");
    ctx.git_ok(
        &repo,
        &["update-index", "--add", "--cacheinfo", &symlink_entry],
    );
    ctx.git_ok(&repo, &["commit", "-S", "-m", "add symlink"]);
    let symlink_commit = ctx.rev_parse(&repo, "HEAD");
    let symlink_tree = ctx.git_ok(&repo, &["ls-tree", "HEAD", "--", "docs/link.teff"]);
    assert!(
        symlink_tree.starts_with("120000 blob "),
        "unexpected symlink tree: {symlink_tree}"
    );
    let symlink_error = git
        .read_document_bytes(&symlink_commit, "docs/link.teff")
        .expect_err("historical symlinks must be rejected");
    match symlink_error {
        GitError::InvalidPath { path, reason } => {
            assert_eq!(path, Path::new("docs/link.teff"));
            assert!(reason.contains("symlink"), "unexpected reason: {reason}");
        }
        other => panic!("expected InvalidPath, got {other:?}"),
    }

    let gitlink_entry = format!("160000,{commit_two},vendor/submodule");
    ctx.git_ok(
        &repo,
        &["update-index", "--add", "--cacheinfo", &gitlink_entry],
    );
    ctx.git_ok(&repo, &["commit", "-S", "-m", "add gitlink"]);
    let gitlink_commit = ctx.rev_parse(&repo, "HEAD");
    let gitlink_tree = ctx.git_ok(&repo, &["ls-tree", "HEAD", "--", "vendor/submodule"]);
    assert!(
        gitlink_tree.starts_with("160000 commit "),
        "unexpected gitlink tree: {gitlink_tree}"
    );
    let gitlink_error = git
        .read_document_bytes(&gitlink_commit, "vendor/submodule")
        .expect_err("historical gitlinks must be rejected");
    match gitlink_error {
        GitError::InvalidPath { path, reason } => {
            assert_eq!(path, Path::new("vendor/submodule"));
            assert!(reason.contains("gitlink"), "unexpected reason: {reason}");
        }
        other => panic!("expected InvalidPath, got {other:?}"),
    }

    let executable_bytes = b"#!/bin/sh\necho teff\n";
    ctx.write(&repo, "scripts/tool.teff", executable_bytes);
    ctx.git_ok(&repo, &["add", "--", "scripts/tool.teff"]);
    ctx.git_ok(&repo, &["update-index", "--chmod=+x", "scripts/tool.teff"]);
    ctx.git_ok(&repo, &["commit", "-S", "-m", "add executable"]);
    let executable_commit = ctx.rev_parse(&repo, "HEAD");
    let executable_tree = ctx.git_ok(&repo, &["ls-tree", "HEAD", "--", "scripts/tool.teff"]);
    assert!(
        executable_tree.starts_with("100755 blob "),
        "unexpected executable tree: {executable_tree}"
    );
    assert_eq!(
        git.read_document_bytes(&executable_commit, "scripts/tool.teff")
            .expect("read executable"),
        executable_bytes
    );

    let rename_content = (1..=20)
        .map(|line| format!("rename line {line}\n"))
        .collect::<String>();
    ctx.write(&repo, "docs/old.teff", rename_content.as_bytes());
    ctx.commit_paths(&repo, &["docs/old.teff"], "add rename source", true);
    ctx.git_ok(&repo, &["mv", "docs/old.teff", "docs/renamed.teff"]);
    let status = git.status().expect("status with rename");
    let renamed = status
        .entries
        .iter()
        .find(|entry| entry.path == Path::new("docs/renamed.teff"))
        .expect("renamed entry");
    assert_eq!(renamed.kind, StatusKind::RenameOrCopy);
    assert_eq!(
        renamed.original_path.as_deref(),
        Some(Path::new("docs/old.teff"))
    );
    assert_eq!(renamed.index_status, Some('R'));
    assert_eq!(renamed.worktree_status, Some('.'));
}

#[test]
fn resolves_revisions_and_merge_base_in_divergent_repo() {
    let ctx = TestContext::new("revisions");
    let repo = ctx.init_repo("repo");
    ctx.write(&repo, "docs/base.teff", b"base\n");
    let base_commit = ctx.commit_paths(&repo, &["docs/base.teff"], "base", true);

    ctx.git_ok(&repo, &["checkout", "-q", "-b", "feature"]);
    ctx.write(&repo, "docs/feature.teff", b"feature\n");
    let feature_commit = ctx.commit_paths(&repo, &["docs/feature.teff"], "feature", true);

    ctx.git_ok(&repo, &["checkout", "-q", "main"]);
    ctx.write(&repo, "docs/main.teff", b"main\n");
    let main_commit = ctx.commit_paths(&repo, &["docs/main.teff"], "main", true);
    assert_ne!(main_commit, feature_commit);

    let git = ctx.open(&repo);
    assert_eq!(
        git.resolve_revision("main").expect("resolve main"),
        main_commit
    );
    assert_eq!(
        git.resolve_revision("feature").expect("resolve feature"),
        feature_commit
    );
    assert_eq!(
        git.resolve_revision(&base_commit)
            .expect("resolve object id"),
        base_commit
    );
    assert_eq!(
        git.resolve_revision("main~1").expect("resolve parent"),
        base_commit
    );
    assert_eq!(
        git.merge_base("main", "feature").expect("merge base"),
        base_commit
    );
    assert_eq!(
        git.merge_base("feature", "main")
            .expect("reverse merge base"),
        base_commit
    );
    assert_eq!(
        git.merge_base("main", "main").expect("self merge base"),
        main_commit
    );

    for invalid in [
        "",
        "-bad",
        "main:docs/base.teff",
        "main name",
        "main\n",
        "main..feature",
    ] {
        assert!(
            matches!(
                git.resolve_revision(invalid),
                Err(GitError::InvalidArgument {
                    name: "revision",
                    ..
                })
            ),
            "expected InvalidArgument for resolve_revision({invalid:?})"
        );
        assert!(
            matches!(
                git.merge_base(invalid, "main"),
                Err(GitError::InvalidArgument {
                    name: "revision",
                    ..
                })
            ),
            "expected InvalidArgument for merge_base({invalid:?}, main)"
        );
        assert!(
            matches!(
                git.merge_base("main", invalid),
                Err(GitError::InvalidArgument {
                    name: "revision",
                    ..
                })
            ),
            "expected InvalidArgument for merge_base(main, {invalid:?})"
        );
    }

    match git
        .resolve_revision("missing-ref")
        .expect_err("missing revision must fail")
    {
        GitError::CommandFailed(diagnostics) => {
            assert_eq!(diagnostics.operation, "resolve_revision");
            assert!(!diagnostics.stderr.is_empty());
        }
        other => panic!("expected CommandFailed, got {other:?}"),
    }
    match git
        .merge_base("main", "missing-ref")
        .expect_err("missing merge-base revision must fail")
    {
        GitError::CommandFailed(diagnostics) => {
            assert_eq!(diagnostics.operation, "resolve_revision");
            assert!(!diagnostics.stderr.is_empty());
        }
        other => panic!("expected CommandFailed, got {other:?}"),
    }
}

#[test]
fn begin_merge_fetched_main_prepares_clean_divergent_merge() {
    let ctx = TestContext::new("prepared-clean");
    let remote = ctx.create_bare_remote("remote.git");
    let repo_a = ctx.init_repo("a");
    ctx.add_remote(&repo_a, "origin", &remote);
    let git_a = ctx.open(&repo_a);

    ctx.write(&repo_a, "docs/base.teff", b"base\n");
    let base = ctx.commit_paths(&repo_a, &["docs/base.teff"], "base", true);
    assert_eq!(
        git_a.push_main("origin").expect("base push").status,
        PushStatus::NewBranch
    );

    let repo_b = ctx.clone_repo(&remote, "b");
    let git_b = ctx.open(&repo_b);
    ctx.write(&repo_b, "docs/remote.teff", b"remote\n");
    let remote_tip = ctx.commit_paths(&repo_b, &["docs/remote.teff"], "remote work", true);
    assert_eq!(
        git_b.push_main("origin").expect("remote push").status,
        PushStatus::FastForward
    );

    let repo_c = ctx.clone_repo(&remote, "c");
    let git_c = ctx.open(&repo_c);
    let up_to_date = git_c
        .begin_merge_fetched_main("origin")
        .expect("up-to-date prepared merge");
    match &up_to_date {
        PreparedMerge::UpToDate { commit, .. } => assert_eq!(commit, &remote_tip),
        other => panic!("expected UpToDate, got {other:?}"),
    }
    assert_eq!(up_to_date.commit(), Some(remote_tip.as_str()));
    assert!(!up_to_date.is_prepared());
    assert!(!git_c.merge_in_progress().expect("no merge state"));

    ctx.write(&repo_a, "docs/local.teff", b"local\n");
    let local_tip = ctx.commit_paths(&repo_a, &["docs/local.teff"], "local work", true);

    let prepared = git_a
        .begin_merge_fetched_main("origin")
        .expect("prepare clean divergent merge");
    match &prepared {
        PreparedMerge::Prepared {
            ours,
            theirs,
            base: prepared_base,
            diagnostics,
        } => {
            assert_eq!(ours, &local_tip);
            assert_eq!(theirs, &remote_tip);
            assert_eq!(prepared_base, &base);
            assert_eq!(diagnostics.exit_code, Some(0));
        }
        other => panic!("expected Prepared, got {other:?}"),
    }
    assert!(prepared.is_prepared());
    assert!(!prepared.has_conflicts());
    assert_eq!(prepared.commit(), None);
    assert!(git_a.merge_in_progress().expect("prepared merge state"));
    assert_eq!(ctx.rev_parse(&repo_a, "HEAD"), local_tip);
    assert_eq!(
        git_a.merge_head().expect("merge head").as_deref(),
        Some(remote_tip.as_str())
    );
    let status = git_a.status().expect("prepared status");
    assert!(status.conflict_paths().is_empty());
    assert!(!status.is_clean());
    assert!(status.entries.iter().any(|entry| {
        entry.path == Path::new("docs/remote.teff") && entry.index_status == Some('A')
    }));
}

#[test]
fn begin_merge_fetched_main_reports_conflict_state() {
    let ctx = TestContext::new("prepared-conflict");
    let remote = ctx.create_bare_remote("remote.git");
    let repo_a = ctx.init_repo("a");
    ctx.add_remote(&repo_a, "origin", &remote);
    let git_a = ctx.open(&repo_a);

    ctx.write(&repo_a, "docs/doc.teff", b"base\nsecond line\n");
    let base = ctx.commit_paths(&repo_a, &["docs/doc.teff"], "base", true);
    assert_eq!(
        git_a.push_main("origin").expect("base push").status,
        PushStatus::NewBranch
    );

    let repo_b = ctx.clone_repo(&remote, "b");
    let git_b = ctx.open(&repo_b);
    ctx.write(&repo_b, "docs/doc.teff", b"theirs\nsecond line\n");
    let theirs = ctx.commit_paths(&repo_b, &["docs/doc.teff"], "theirs", true);
    assert_eq!(
        git_b.push_main("origin").expect("theirs push").status,
        PushStatus::FastForward
    );

    ctx.write(&repo_a, "docs/doc.teff", b"ours\nsecond line\n");
    let ours = ctx.commit_paths(&repo_a, &["docs/doc.teff"], "ours", true);

    let prepared = git_a
        .begin_merge_fetched_main("origin")
        .expect("prepare conflicting merge");
    match &prepared {
        PreparedMerge::Conflicts {
            ours: prepared_ours,
            theirs: prepared_theirs,
            base: prepared_base,
            conflicts,
            diagnostics,
        } => {
            assert_eq!(prepared_ours, &ours);
            assert_eq!(prepared_theirs, &theirs);
            assert_eq!(prepared_base, &base);
            assert_eq!(conflicts.len(), 1);
            let conflict = &conflicts[0];
            assert_eq!(conflict.path, PathBuf::from("docs/doc.teff"));
            let stages: Vec<u8> = conflict.stages.iter().map(|stage| stage.stage).collect();
            assert_eq!(stages, vec![1, 2, 3]);
            assert_eq!(diagnostics.exit_code, Some(1));
            let combined = format!(
                "{}{}",
                diagnostics.stdout_lossy(),
                diagnostics.stderr_lossy()
            );
            assert!(
                combined.contains("CONFLICT"),
                "unexpected conflict diagnostics: {combined}"
            );
        }
        other => panic!("expected Conflicts, got {other:?}"),
    }
    assert!(prepared.has_conflicts());
    assert!(prepared.is_prepared());
    assert_eq!(prepared.commit(), None);
    assert!(git_a.merge_in_progress().expect("conflict merge state"));
    assert_eq!(ctx.rev_parse(&repo_a, "HEAD"), ours);
    assert_eq!(
        git_a.merge_head().expect("merge head").as_deref(),
        Some(theirs.as_str())
    );
    let status = git_a.status().expect("conflict status");
    assert_eq!(status.conflict_paths(), vec![Path::new("docs/doc.teff")]);
}

#[test]
fn begin_merge_fetched_main_refuses_when_merge_in_progress() {
    let ctx = TestContext::new("prepared-existing");
    let remote = ctx.create_bare_remote("remote.git");
    let repo_a = ctx.init_repo("a");
    ctx.add_remote(&repo_a, "origin", &remote);
    let git_a = ctx.open(&repo_a);

    ctx.write(&repo_a, "docs/base.teff", b"base\n");
    ctx.commit_paths(&repo_a, &["docs/base.teff"], "base", true);
    assert_eq!(
        git_a.push_main("origin").expect("base push").status,
        PushStatus::NewBranch
    );

    let repo_b = ctx.clone_repo(&remote, "b");
    let git_b = ctx.open(&repo_b);
    ctx.write(&repo_b, "docs/remote.teff", b"remote\n");
    let remote_tip = ctx.commit_paths(&repo_b, &["docs/remote.teff"], "remote work", true);
    assert_eq!(
        git_b.push_main("origin").expect("remote push").status,
        PushStatus::FastForward
    );

    ctx.write(&repo_a, "docs/local.teff", b"local\n");
    let local_tip = ctx.commit_paths(&repo_a, &["docs/local.teff"], "local work", true);
    let prepared = git_a
        .begin_merge_fetched_main("origin")
        .expect("prepare clean merge");
    assert!(prepared.is_prepared());
    assert!(!prepared.has_conflicts());

    let refused = git_a
        .begin_merge_fetched_main("origin")
        .expect_err("existing merge must refuse a new prepared merge");
    assert!(matches!(refused, GitError::MergeInProgress));
    assert!(git_a.merge_in_progress().expect("merge still in progress"));
    assert_eq!(ctx.rev_parse(&repo_a, "HEAD"), local_tip);
    assert_eq!(
        git_a.merge_head().expect("merge head").as_deref(),
        Some(remote_tip.as_str())
    );
}

#[test]
fn begin_merge_fetched_main_fast_forwards_strict_descendant_safely() {
    let ctx = TestContext::new("prepared-ff");
    let remote = ctx.create_bare_remote("remote.git");
    let repo_a = ctx.init_repo("a");
    ctx.add_remote(&repo_a, "origin", &remote);
    let git_a = ctx.open(&repo_a);

    ctx.write(&repo_a, "docs/base.teff", b"base\n");
    let base = ctx.commit_paths(&repo_a, &["docs/base.teff"], "base", true);
    assert_eq!(
        git_a.push_main("origin").expect("base push").status,
        PushStatus::NewBranch
    );

    let same = git_a
        .begin_merge_fetched_main("origin")
        .expect("same commit");
    match same {
        PreparedMerge::UpToDate { commit, .. } => assert_eq!(commit, base),
        other => panic!("expected UpToDate, got {other:?}"),
    }
    assert_eq!(ctx.rev_parse(&repo_a, "HEAD"), base);
    assert!(!git_a.merge_in_progress().expect("no merge state"));

    let repo_b = ctx.clone_repo(&remote, "b");
    let git_b = ctx.open(&repo_b);
    ctx.write(&repo_b, "docs/remote.teff", b"remote\n");
    let remote_tip = ctx.commit_paths(&repo_b, &["docs/remote.teff"], "remote work", true);
    assert_eq!(
        git_b.push_main("origin").expect("remote push").status,
        PushStatus::FastForward
    );

    let fast_forward = git_a
        .begin_merge_fetched_main("origin")
        .expect("fast-forward descendant");
    match &fast_forward {
        PreparedMerge::FastForward {
            previous, commit, ..
        } => {
            assert_eq!(previous.as_deref(), Some(base.as_str()));
            assert_eq!(commit, &remote_tip);
        }
        other => panic!("expected FastForward, got {other:?}"),
    }
    assert_eq!(fast_forward.commit(), Some(remote_tip.as_str()));
    assert_eq!(ctx.rev_parse(&repo_a, "HEAD"), remote_tip);
    assert_eq!(ctx.parents(&repo_a, &remote_tip), vec![base.clone()]);
    assert_eq!(
        fs::read(repo_a.join("docs/remote.teff")).expect("worktree updated"),
        b"remote\n"
    );
    assert!(git_a.status().expect("status").is_clean());
    assert!(!git_a.merge_in_progress().expect("no merge state"));

    ctx.write(&repo_a, "docs/local.teff", b"local\n");
    let local_tip = ctx.commit_paths(&repo_a, &["docs/local.teff"], "local work", true);
    let behind = git_a
        .begin_merge_fetched_main("origin")
        .expect("remote behind local");
    match behind {
        PreparedMerge::UpToDate { commit, .. } => assert_eq!(commit, local_tip),
        other => panic!("expected UpToDate, got {other:?}"),
    }
    assert_eq!(ctx.rev_parse(&repo_a, "HEAD"), local_tip);
    assert!(git_a.status().expect("status").is_clean());
}

#[test]
fn fast_forward_main_guards_head_and_rejects_non_descendants() {
    let ctx = TestContext::new("ff-guards");
    let remote = ctx.create_bare_remote("remote.git");
    let repo_a = ctx.init_repo("a");
    ctx.add_remote(&repo_a, "origin", &remote);
    let git_a = ctx.open(&repo_a);

    ctx.write(&repo_a, "docs/base.teff", b"base\n");
    let base = ctx.commit_paths(&repo_a, &["docs/base.teff"], "base", true);
    assert_eq!(
        git_a.push_main("origin").expect("base push").status,
        PushStatus::NewBranch
    );

    let repo_b = ctx.clone_repo(&remote, "b");
    let git_b = ctx.open(&repo_b);
    ctx.write(&repo_b, "docs/remote.teff", b"remote\n");
    let remote_tip = ctx.commit_paths(&repo_b, &["docs/remote.teff"], "remote work", true);
    assert_eq!(
        git_b.push_main("origin").expect("remote push").status,
        PushStatus::FastForward
    );

    assert_eq!(git_a.fetch("origin").unwrap().commit, remote_tip);
    match git_a
        .fast_forward_main(&remote_tip, &remote_tip)
        .expect_err("stale expected head")
    {
        GitError::HeadMismatch { expected, actual } => {
            assert_eq!(expected, remote_tip);
            assert_eq!(actual.as_deref(), Some(base.as_str()));
        }
        other => panic!("expected HeadMismatch, got {other:?}"),
    }
    assert_eq!(ctx.rev_parse(&repo_a, "HEAD"), base);
    assert!(!repo_a.join("docs/remote.teff").exists());

    match git_a
        .fast_forward_main(&base, &base)
        .expect_err("same target is not a strict descendant")
    {
        GitError::NotFastForward { expected, target } => {
            assert_eq!(expected, base);
            assert_eq!(target, base);
        }
        other => panic!("expected NotFastForward, got {other:?}"),
    }
    assert_eq!(ctx.rev_parse(&repo_a, "HEAD"), base);

    let outcome = git_a
        .fast_forward_main(&base, &remote_tip)
        .expect("strict descendant fast-forward");
    assert_eq!(outcome.previous, base);
    assert_eq!(outcome.commit, remote_tip);
    assert_eq!(ctx.rev_parse(&repo_a, "HEAD"), remote_tip);
    assert_eq!(ctx.parents(&repo_a, &remote_tip), vec![base.clone()]);
    assert_eq!(
        fs::read(repo_a.join("docs/remote.teff")).expect("worktree updated"),
        b"remote\n"
    );
    assert!(git_a.status().expect("status").is_clean());
    assert!(!git_a.merge_in_progress().expect("no merge state"));

    match git_a
        .fast_forward_main(&remote_tip, &base)
        .expect_err("ancestor target is not a descendant")
    {
        GitError::NotFastForward { expected, target } => {
            assert_eq!(expected, remote_tip);
            assert_eq!(target, base);
        }
        other => panic!("expected NotFastForward, got {other:?}"),
    }
    assert_eq!(ctx.rev_parse(&repo_a, "HEAD"), remote_tip);
    assert_eq!(
        fs::read(repo_a.join("docs/remote.teff")).expect("unchanged worktree"),
        b"remote\n"
    );
}

#[test]
fn begin_merge_main_refuses_head_mismatch_before_movement() {
    let ctx = TestContext::new("begin-guard");
    let remote = ctx.create_bare_remote("remote.git");
    let repo_a = ctx.init_repo("a");
    ctx.add_remote(&repo_a, "origin", &remote);
    let git_a = ctx.open(&repo_a);

    ctx.write(&repo_a, "docs/base.teff", b"base\n");
    let base = ctx.commit_paths(&repo_a, &["docs/base.teff"], "base", true);
    assert_eq!(
        git_a.push_main("origin").expect("base push").status,
        PushStatus::NewBranch
    );

    let repo_b = ctx.clone_repo(&remote, "b");
    let git_b = ctx.open(&repo_b);
    ctx.write(&repo_b, "docs/remote.teff", b"remote\n");
    let remote_tip = ctx.commit_paths(&repo_b, &["docs/remote.teff"], "remote work", true);
    assert_eq!(
        git_b.push_main("origin").expect("remote push").status,
        PushStatus::FastForward
    );

    ctx.write(&repo_a, "docs/local.teff", b"local\n");
    let local_tip = ctx.commit_paths(&repo_a, &["docs/local.teff"], "local work", true);

    assert_eq!(git_a.fetch("origin").unwrap().commit, remote_tip);
    match git_a
        .begin_merge_main(&remote_tip, &remote_tip)
        .expect_err("stale expected head")
    {
        GitError::HeadMismatch { expected, actual } => {
            assert_eq!(expected, remote_tip);
            assert_eq!(actual.as_deref(), Some(local_tip.as_str()));
        }
        other => panic!("expected HeadMismatch, got {other:?}"),
    }
    assert_eq!(ctx.rev_parse(&repo_a, "HEAD"), local_tip);
    assert!(!git_a.merge_in_progress().expect("no merge state"));
    assert!(git_a.status().expect("clean after refusal").is_clean());
    assert!(!repo_a.join("docs/remote.teff").exists());
    assert!(repo_a.join("docs/local.teff").exists());

    let prepared = git_a
        .begin_merge_main(&local_tip, &remote_tip)
        .expect("prepare divergent merge");
    match &prepared {
        PreparedMerge::Prepared {
            ours,
            theirs,
            base: prepared_base,
            ..
        } => {
            assert_eq!(ours, &local_tip);
            assert_eq!(theirs, &remote_tip);
            assert_eq!(prepared_base, &base);
        }
        other => panic!("expected Prepared, got {other:?}"),
    }
    assert_eq!(
        git_a.merge_head().expect("merge head").as_deref(),
        Some(remote_tip.as_str())
    );
    assert_eq!(ctx.parents(&repo_a, &remote_tip), vec![base]);
}

#[test]
fn writes_require_main_and_reject_detached_head() {
    let ctx = TestContext::new("guard");
    let repo = ctx.init_repo("repo");
    ctx.write(&repo, "docs/doc.teff", b"base\n");
    let base_commit = ctx.commit_paths(&repo, &["docs/doc.teff"], "base", true);
    let git = ctx.open(&repo);

    ctx.git_ok(&repo, &["checkout", "-q", "-b", "feature"]);
    let status = git.status().expect("feature status");
    assert_eq!(status.head.branch_name(), Some("feature"));
    assert!(!status.is_on_main());
    assert!(matches!(
        git.stage_documents(&[Path::new("docs/doc.teff")]),
        Err(GitError::NotMainBranch { branch }) if branch == "feature"
    ));
    assert!(matches!(
        git.commit_signed("wrong branch"),
        Err(GitError::NotMainBranch { branch }) if branch == "feature"
    ));
    assert!(matches!(
        git.push_main("origin"),
        Err(GitError::NotMainBranch { branch }) if branch == "feature"
    ));
    assert!(matches!(
        git.merge_fetched_main("origin"),
        Err(GitError::NotMainBranch { branch }) if branch == "feature"
    ));
    assert!(matches!(
        git.fetch_and_merge_main("origin"),
        Err(GitError::NotMainBranch { branch }) if branch == "feature"
    ));
    assert!(matches!(
        git.begin_merge_fetched_main("origin"),
        Err(GitError::NotMainBranch { branch }) if branch == "feature"
    ));
    assert!(matches!(
        git.abort_merge(),
        Err(GitError::NotMainBranch { branch }) if branch == "feature"
    ));
    assert!(matches!(
        git.continue_merge(),
        Err(GitError::NotMainBranch { branch }) if branch == "feature"
    ));
    assert_eq!(
        git.read_document_bytes("HEAD", "docs/doc.teff")
            .expect("read on feature"),
        b"base\n"
    );
    assert!(git
        .verify_commit_signature("HEAD")
        .expect("verify on feature")
        .is_valid());

    ctx.git_ok(&repo, &["checkout", "-q", "main"]);
    ctx.git_ok(&repo, &["checkout", "-q", "--detach"]);
    let status = git.status().expect("detached status");
    match &status.head {
        HeadState::Detached { commit } => assert_eq!(commit, &base_commit),
        other => panic!("expected detached head, got {other:?}"),
    }
    assert!(!status.is_on_main());

    let check_detached = |error: GitError| match error {
        GitError::DetachedHead { commit } => {
            assert_eq!(commit.as_deref(), Some(base_commit.as_str()))
        }
        other => panic!("expected DetachedHead, got {other:?}"),
    };
    check_detached(
        git.stage_documents(&[Path::new("docs/doc.teff")])
            .expect_err("stage on detached"),
    );
    check_detached(
        git.commit_signed("detached commit")
            .expect_err("commit on detached"),
    );
    check_detached(git.push_main("origin").expect_err("push on detached"));
    check_detached(
        git.merge_fetched_main("origin")
            .expect_err("merge on detached"),
    );
    check_detached(
        git.fetch_and_merge_main("origin")
            .expect_err("fetch/merge on detached"),
    );
    check_detached(
        git.begin_merge_fetched_main("origin")
            .expect_err("begin prepared merge on detached"),
    );
    check_detached(git.abort_merge().expect_err("abort on detached"));
    check_detached(git.continue_merge().expect_err("continue on detached"));
    assert_eq!(
        git.read_document_bytes("HEAD", "docs/doc.teff")
            .expect("read detached"),
        b"base\n"
    );
    assert!(git
        .verify_commit_signature("HEAD")
        .expect("verify detached")
        .is_valid());

    ctx.git_ok(&repo, &["checkout", "-q", "main"]);
    assert!(matches!(
        git.abort_merge(),
        Err(GitError::NoMergeInProgress)
    ));
    assert!(matches!(
        git.continue_merge(),
        Err(GitError::NoMergeInProgress)
    ));
    assert!(matches!(
        git.push_main("-f"),
        Err(GitError::InvalidArgument { name: "remote", .. })
    ));
    assert!(matches!(
        git.fetch("bad remote"),
        Err(GitError::InvalidArgument { name: "remote", .. })
    ));
    assert!(matches!(
        git.commit_signed(""),
        Err(GitError::InvalidArgument {
            name: "message",
            ..
        })
    ));
}

#[test]
fn fetch_push_merge_fast_forward_and_non_fast_forward() {
    let ctx = TestContext::new("remote");
    let remote = ctx.create_bare_remote("remote.git");
    let repo_a = ctx.init_repo("a");
    ctx.add_remote(&repo_a, "origin", &remote);
    let git_a = ctx.open(&repo_a);

    ctx.write(&repo_a, "docs/base.teff", b"base\n");
    let initial = ctx.commit_paths(&repo_a, &["docs/base.teff"], "initial", true);
    ctx.git_ok(&repo_a, &["config", "--local", "push.followTags", "true"]);
    ctx.git_ok(&repo_a, &["tag", "-a", "v1", "-m", "release"]);

    let first_push = git_a.push_main("origin").expect("initial push");
    assert_eq!(first_push.remote, "origin");
    assert_eq!(first_push.refspec, "refs/heads/main:refs/heads/main");
    assert_eq!(first_push.status, PushStatus::NewBranch);
    assert_eq!(first_push.diagnostics.exit_code, Some(0));
    assert_eq!(ctx.rev_parse(&remote, "refs/heads/main"), initial);
    assert_eq!(ctx.git_ok(&remote, &["tag", "--list"]).trim(), "");
    assert_eq!(
        git_a.push_main("origin").expect("up-to-date push").status,
        PushStatus::UpToDate
    );

    let repo_b = ctx.clone_repo(&remote, "b");
    let git_b = ctx.open(&repo_b);
    let status_b = git_b.status().expect("clone status");
    assert_eq!(status_b.upstream.as_deref(), Some("origin/main"));
    assert_eq!(status_b.ahead, Some(0));
    assert_eq!(status_b.behind, Some(0));
    assert!(status_b.is_on_main());

    ctx.write(&repo_b, "docs/from-b.teff", b"from b\n");
    git_b
        .stage_documents(&[Path::new("docs/from-b.teff")])
        .expect("stage b");
    let commit_b = git_b.commit_signed("remote work").expect("b commit").commit;
    let status_b = git_b.status().expect("ahead status");
    assert_eq!(status_b.ahead, Some(1));
    assert_eq!(status_b.behind, Some(0));
    let push_b = git_b.push_main("origin").expect("b push");
    assert_eq!(push_b.status, PushStatus::FastForward);
    assert_eq!(ctx.rev_parse(&remote, "refs/heads/main"), commit_b);
    let status_b = git_b.status().expect("synced status");
    assert_eq!(status_b.ahead, Some(0));
    assert_eq!(status_b.behind, Some(0));

    ctx.git_ok(&repo_b, &["push", "-q", "origin", "HEAD:refs/heads/other"]);
    let fetched = git_a.fetch("origin").expect("fetch main");
    assert_eq!(fetched.remote, "origin");
    assert_eq!(fetched.tracking_ref, "refs/remotes/origin/main");
    assert_eq!(fetched.commit, commit_b);
    let remote_refs = ctx.git_ok(
        &repo_a,
        &["for-each-ref", "--format=%(refname)", "refs/remotes/origin"],
    );
    assert_eq!(
        remote_refs.lines().collect::<Vec<_>>(),
        vec!["refs/remotes/origin/main"]
    );

    let outcome = git_a
        .fetch_and_merge_main("origin")
        .expect("fast-forward integration");
    match outcome {
        MergeOutcome::FastForward {
            previous,
            commit,
            diagnostics,
        } => {
            assert_eq!(previous.as_deref(), Some(initial.as_str()));
            assert_eq!(commit, commit_b);
            assert_eq!(diagnostics.exit_code, Some(0));
        }
        other => panic!("expected fast-forward, got {other:?}"),
    }
    assert_eq!(
        git_a.status().expect("a status").head,
        HeadState::Branch {
            name: "main".to_owned(),
            commit: Some(commit_b.clone()),
        }
    );
    assert_eq!(
        git_a
            .read_document_bytes("HEAD", "docs/from-b.teff")
            .expect("read from-b"),
        b"from b\n"
    );
    assert!(git_a.status().expect("clean a").is_clean());
    assert!(matches!(
        git_a.fetch_and_merge_main("origin").expect("up-to-date integration"),
        MergeOutcome::UpToDate { commit, .. } if commit == commit_b
    ));

    ctx.write(&repo_a, "docs/from-a.teff", b"from a\n");
    git_a
        .stage_documents(&[Path::new("docs/from-a.teff")])
        .expect("stage a");
    let commit_a = git_a.commit_signed("local work").expect("a commit").commit;
    ctx.write(&repo_b, "docs/more-b.teff", b"more b\n");
    git_b
        .stage_documents(&[Path::new("docs/more-b.teff")])
        .expect("stage b2");
    let commit_b2 = git_b
        .commit_signed("more remote work")
        .expect("b2 commit")
        .commit;
    assert_eq!(
        git_b.push_main("origin").expect("b2 push").status,
        PushStatus::FastForward
    );
    assert_eq!(ctx.rev_parse(&remote, "refs/heads/main"), commit_b2);

    let rejected = git_a
        .push_main("origin")
        .expect_err("non-ff push must fail");
    match rejected {
        GitError::CommandFailed(diagnostics) => {
            assert_ne!(diagnostics.exit_code, Some(0));
            let combined = format!(
                "{}{}",
                diagnostics.stdout_lossy(),
                diagnostics.stderr_lossy()
            );
            assert!(
                combined.contains("rejected")
                    || combined.contains("non-fast-forward")
                    || combined.contains("fetch first"),
                "unexpected push diagnostics: {combined}"
            );
        }
        other => panic!("expected CommandFailed, got {other:?}"),
    }
    assert_eq!(ctx.rev_parse(&remote, "refs/heads/main"), commit_b2);
    assert_eq!(ctx.rev_parse(&repo_a, "HEAD"), commit_a);

    let merged = git_a
        .fetch_and_merge_main("origin")
        .expect("diverged integration");
    let merge_commit = match &merged {
        MergeOutcome::Merged {
            previous,
            commit,
            diagnostics,
        } => {
            assert_eq!(previous.as_deref(), Some(commit_a.as_str()));
            assert_eq!(diagnostics.exit_code, Some(0));
            commit.clone()
        }
        other => panic!("expected merged, got {other:?}"),
    };
    assert_eq!(
        ctx.parents(&repo_a, &merge_commit),
        vec![commit_a.clone(), commit_b2.clone()]
    );
    let signature = git_a
        .verify_commit_signature(&merge_commit)
        .expect("verify merge commit");
    assert_eq!(signature.format, Some(SignatureFormat::Ssh));
    assert_eq!(signature.status, SignatureStatus::Good);
    assert!(signature.is_valid());
    assert_eq!(
        git_a
            .read_document_bytes(&merge_commit, "docs/from-a.teff")
            .expect("read from-a"),
        b"from a\n"
    );
    assert_eq!(
        git_a
            .read_document_bytes(&merge_commit, "docs/from-b.teff")
            .expect("read from-b"),
        b"from b\n"
    );
    assert_eq!(
        git_a
            .read_document_bytes(&merge_commit, "docs/more-b.teff")
            .expect("read more-b"),
        b"more b\n"
    );
    assert!(git_a.status().expect("clean after merge").is_clean());

    let merge_push = git_a.push_main("origin").expect("push merge");
    assert_eq!(merge_push.status, PushStatus::FastForward);
    assert_eq!(ctx.rev_parse(&remote, "refs/heads/main"), merge_commit);
    assert_eq!(ctx.git_ok(&remote, &["tag", "--list"]).trim(), "");

    let outcome = git_b
        .fetch_and_merge_main("origin")
        .expect("b integrate merge");
    match outcome {
        MergeOutcome::FastForward {
            previous, commit, ..
        } => {
            assert_eq!(previous.as_deref(), Some(commit_b2.as_str()));
            assert_eq!(commit, merge_commit);
        }
        other => panic!("expected fast-forward, got {other:?}"),
    }
    let signature = git_b
        .verify_commit_signature(&merge_commit)
        .expect("verify merge from b");
    assert!(signature.is_valid());
}

#[test]
fn merge_conflicts_abort_and_continue_signed() {
    let ctx = TestContext::new("conflict");
    let remote = ctx.create_bare_remote("remote.git");
    let repo_a = ctx.init_repo("a");
    ctx.add_remote(&repo_a, "origin", &remote);
    let git_a = ctx.open(&repo_a);

    ctx.write(&repo_a, "docs/doc.teff", b"base\nsecond line\n");
    ctx.commit_paths(&repo_a, &["docs/doc.teff"], "base", true);
    assert_eq!(
        git_a.push_main("origin").expect("initial push").status,
        PushStatus::NewBranch
    );

    let repo_b = ctx.clone_repo(&remote, "b");
    let git_b = ctx.open(&repo_b);
    ctx.write(&repo_b, "docs/doc.teff", b"theirs\nsecond line\n");
    git_b
        .stage_documents(&[Path::new("docs/doc.teff")])
        .expect("stage theirs");
    let theirs_commit = git_b.commit_signed("theirs").expect("b commit").commit;
    assert_eq!(
        git_b.push_main("origin").expect("b push").status,
        PushStatus::FastForward
    );

    ctx.write(&repo_a, "docs/doc.teff", b"ours\nsecond line\n");
    git_a
        .stage_documents(&[Path::new("docs/doc.teff")])
        .expect("stage ours");
    let ours_commit = git_a.commit_signed("ours").expect("a commit").commit;

    let outcome = git_a
        .fetch_and_merge_main("origin")
        .expect("conflicting integration");
    match outcome {
        MergeOutcome::Conflicts {
            conflicts,
            diagnostics,
        } => {
            assert_eq!(conflicts.len(), 1);
            let conflict = &conflicts[0];
            assert_eq!(conflict.path, PathBuf::from("docs/doc.teff"));
            let stages: Vec<u8> = conflict.stages.iter().map(|stage| stage.stage).collect();
            assert_eq!(stages, vec![1, 2, 3]);
            assert!(conflict
                .stages
                .iter()
                .all(|stage| !stage.mode.is_empty() && !stage.object.is_empty()));
            let combined = format!(
                "{}{}",
                diagnostics.stdout_lossy(),
                diagnostics.stderr_lossy()
            );
            assert!(
                combined.contains("CONFLICT"),
                "unexpected conflict diagnostics: {combined}"
            );
            assert_eq!(diagnostics.exit_code, Some(1));
        }
        other => panic!("expected conflicts, got {other:?}"),
    }
    assert!(git_a.merge_in_progress().expect("merge state"));
    assert_eq!(
        git_a.merge_head().expect("merge head").as_deref(),
        Some(theirs_commit.as_str())
    );
    let status = git_a.status().expect("conflicted status");
    assert_eq!(status.conflict_paths(), vec![Path::new("docs/doc.teff")]);
    let entry = status
        .entries
        .iter()
        .find(|entry| entry.path == Path::new("docs/doc.teff"))
        .expect("conflicted entry");
    assert_eq!(entry.kind, StatusKind::Unmerged);
    assert!(entry.is_conflict());
    assert_eq!(git_a.conflicts().expect("conflict list").len(), 1);

    let continue_error = git_a
        .continue_merge()
        .expect_err("continue must reject unresolved conflicts");
    assert!(matches!(
        continue_error,
        GitError::UnmergedPaths(paths)
            if paths == vec![PathBuf::from("docs/doc.teff")]
    ));
    assert!(git_a.merge_in_progress().expect("still merging"));

    let aborted = git_a.abort_merge().expect("abort merge");
    assert_eq!(aborted.diagnostics.exit_code, Some(0));
    assert!(!git_a.merge_in_progress().expect("merge cleared"));
    assert_eq!(ctx.rev_parse(&repo_a, "HEAD"), ours_commit);
    assert_eq!(
        fs::read(repo_a.join("docs/doc.teff")).expect("read after abort"),
        b"ours\nsecond line\n"
    );
    assert!(git_a.status().expect("clean after abort").is_clean());
    assert!(matches!(
        git_a.abort_merge(),
        Err(GitError::NoMergeInProgress)
    ));
    assert!(matches!(
        git_a.continue_merge(),
        Err(GitError::NoMergeInProgress)
    ));

    let outcome = git_a
        .fetch_and_merge_main("origin")
        .expect("conflicting integration again");
    assert!(outcome.has_conflicts());
    assert!(outcome.commit().is_none());

    ctx.write(&repo_a, "docs/doc.teff", b"resolved\nsecond line\n");
    let staged = git_a
        .stage_documents(&[Path::new("docs/doc.teff")])
        .expect("stage resolution");
    assert_eq!(staged.paths, vec![PathBuf::from("docs/doc.teff")]);
    assert!(git_a
        .status()
        .expect("resolved status")
        .conflict_paths()
        .is_empty());

    let continued = git_a.continue_merge().expect("continue merge");
    assert_eq!(continued.branch, "main");
    assert_eq!(continued.commit, ctx.rev_parse(&repo_a, "HEAD"));
    assert_eq!(continued.diagnostics.exit_code, Some(0));
    assert!(!git_a.merge_in_progress().expect("merge finished"));
    assert_eq!(
        ctx.parents(&repo_a, &continued.commit),
        vec![ours_commit.clone(), theirs_commit.clone()]
    );
    let signature = git_a
        .verify_commit_signature(&continued.commit)
        .expect("verify continued merge commit");
    assert_eq!(signature.format, Some(SignatureFormat::Ssh));
    assert_eq!(signature.status, SignatureStatus::Good);
    assert!(signature.is_valid());
    assert_eq!(
        git_a
            .read_document_bytes(&continued.commit, "docs/doc.teff")
            .expect("read resolution"),
        b"resolved\nsecond line\n"
    );

    let pushed = git_a.push_main("origin").expect("push resolution");
    assert_eq!(pushed.status, PushStatus::FastForward);
    assert_eq!(ctx.rev_parse(&remote, "refs/heads/main"), continued.commit);

    let outcome = git_b
        .fetch_and_merge_main("origin")
        .expect("b integrate resolution");
    match outcome {
        MergeOutcome::FastForward {
            previous, commit, ..
        } => {
            assert_eq!(previous.as_deref(), Some(theirs_commit.as_str()));
            assert_eq!(commit, continued.commit);
        }
        other => panic!("expected fast-forward, got {other:?}"),
    }
    let signature = git_b
        .verify_commit_signature(&continued.commit)
        .expect("verify merge from b");
    assert!(signature.is_valid());
    assert_eq!(
        git_b
            .read_document_bytes("HEAD", "docs/doc.teff")
            .expect("read resolved document"),
        b"resolved\nsecond line\n"
    );
}
