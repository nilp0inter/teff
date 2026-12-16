mod common;

use std::collections::BTreeMap;
use std::fs;

use common::*;
use teff_core::{DomainError, OccurrenceId, RefusalReason};
use teff_service::{
    ApplyAcceptedRequest, BodyConflictResolution, BodyEdit, DecideRequest, DecisionChoice,
    DirectEditRequest, DocumentToken, MergeBodyChoice, ResolveSemanticConflictsRequest,
    SemanticConflictPlan, SemanticMergeRequest, ServiceError, TeffService,
};
use tempfile::tempdir;

fn run_conflicting_acceptance_order(swap: bool) -> (String, BTreeMap<String, Vec<String>>) {
    let dir = tempdir().expect("tempdir");
    let (repo, key, allowed) = init_signed_repo(&dir, "repo");
    let remote = init_bare_remote(&dir, "origin.git");
    git_ok(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    let (path, view) = write_repo_doc(&repo, "docs/doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let discussion_id = view.discussions[0].id.clone();
    let view = suggest(&path, &view.content_token, &discussion_id, "Hi", "first");
    let v1 = view.discussions[0].proposals[0].version.id.clone();
    let view = suggest(&path, &view.content_token, &discussion_id, "Hey", "second");
    let v2 = view.discussions[0]
        .proposals
        .iter()
        .find(|proposal| proposal.version.id != v1)
        .unwrap()
        .version
        .id
        .clone();
    let base_token = view.content_token.clone();
    let base_commit = commit_document(&repo, "docs/doc.md", &base_token, None, "base");
    push_main(&repo, &base_commit);

    let clone = clone_signed(&dir, &remote, "clone", &key, &allowed);
    let theirs_path = clone.join("docs/doc.md");

    let (repo_version, repo_actor, clone_version, clone_actor) = if swap {
        (v2.clone(), "bob", v1.clone(), "alice")
    } else {
        (v1.clone(), "alice", v2.clone(), "bob")
    };
    let repo_view = TeffService::open_document(&path).unwrap();
    let repo_view = TeffService::decide(
        &path,
        &repo_view.content_token,
        &DecideRequest {
            actor: repo_actor.to_owned(),
            discussion_id: discussion_id.clone(),
            version_id: repo_version,
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .expect("repo accept");
    let ours_token = repo_view.content_token.clone();
    let ours_commit = commit_document(
        &repo,
        "docs/doc.md",
        &ours_token,
        Some(base_commit.clone()),
        "ours accept",
    );

    let clone_view = TeffService::open_document(&theirs_path).unwrap();
    let clone_view = TeffService::decide(
        &theirs_path,
        &clone_view.content_token,
        &DecideRequest {
            actor: clone_actor.to_owned(),
            discussion_id: discussion_id.clone(),
            version_id: clone_version,
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .expect("theirs accept");
    let theirs_commit = commit_document(
        &clone,
        "docs/doc.md",
        &clone_view.content_token,
        Some(base_commit),
        "theirs accept",
    );
    push_main(&clone, &theirs_commit);

    let merged = TeffService::semantic_merge(
        &repo,
        &SemanticMergeRequest {
            expected_head: ours_commit.clone(),
            remote: "origin".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: ours_token,
            }],
        },
    )
    .expect("semantic merge of acceptances");
    assert_eq!(merged.status, "clean");
    assert_eq!(merged.parents, vec![ours_commit.clone(), theirs_commit]);
    assert!(merged.merge_commit.is_some());

    let view = TeffService::open_document(&path).unwrap();
    assert_eq!(view.conflicts.len(), 1);
    let conflict = &view.conflicts[0];
    assert_eq!(conflict.occurrence, view.discussions[0].occurrence);
    let effects: BTreeMap<String, Vec<String>> = conflict
        .effects
        .iter()
        .map(|effect| (effect.effect.clone(), effect.contributors.clone()))
        .collect();
    assert_eq!(effects.len(), 2);
    assert_eq!(
        effects.get("Hi"),
        Some(&vec!["alice".to_owned()]),
        "both orders keep Hi attributed to alice"
    );
    assert_eq!(
        effects.get("Hey"),
        Some(&vec!["bob".to_owned()]),
        "both orders keep Hey attributed to bob"
    );

    let before = fs::read(&path).unwrap();
    let occurrence = OccurrenceId::parse(&conflict.occurrence).expect("occurrence id");
    let error = TeffService::apply_accepted(
        &path,
        &view.content_token,
        &ApplyAcceptedRequest { discussion_id },
    )
    .expect_err("conflicting acceptances must refuse apply");
    assert!(matches!(
        error,
        ServiceError::Domain(DomainError::Refused(RefusalReason::Conflict {
            occurrence: actual
        })) if actual == occurrence
    ));
    assert_eq!(fs::read(&path).unwrap(), before);
    (conflict.occurrence.clone(), effects)
}

#[test]
fn a13_offline_incompatible_acceptances_conflict_in_both_merge_orders() {
    let first = run_conflicting_acceptance_order(false);
    let second = run_conflicting_acceptance_order(true);
    assert_eq!(first.1, second.1);
}

#[test]
fn a14_identical_acceptance_unites_contributors_once_and_self_merge_is_noop() {
    let dir = tempdir().expect("tempdir");
    let (repo, key, allowed) = init_signed_repo(&dir, "repo");
    let remote = init_bare_remote(&dir, "origin.git");
    git_ok(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    let (path, view) = write_repo_doc(&repo, "docs/doc.md", b"Hello world\n");
    let view = comment(&path, &view.content_token, 0, 5, "Greet");
    let discussion_id = view.discussions[0].id.clone();
    let view = suggest(&path, &view.content_token, &discussion_id, "Hi", "shorter");
    let version = view.discussions[0].proposals[0].version.id.clone();
    let base_token = view.content_token.clone();
    let base_commit = commit_document(&repo, "docs/doc.md", &base_token, None, "base");
    push_main(&repo, &base_commit);

    let clone = clone_signed(&dir, &remote, "clone", &key, &allowed);
    let theirs_path = clone.join("docs/doc.md");

    let repo_view = TeffService::open_document(&path).unwrap();
    let repo_view = TeffService::decide(
        &path,
        &repo_view.content_token,
        &DecideRequest {
            actor: "alice".to_owned(),
            discussion_id: discussion_id.clone(),
            version_id: version.clone(),
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .unwrap();
    let ours_token = repo_view.content_token.clone();
    let ours_commit = commit_document(
        &repo,
        "docs/doc.md",
        &ours_token,
        Some(base_commit.clone()),
        "alice accept",
    );

    let clone_view = TeffService::open_document(&theirs_path).unwrap();
    let clone_view = TeffService::decide(
        &theirs_path,
        &clone_view.content_token,
        &DecideRequest {
            actor: "bob".to_owned(),
            discussion_id: discussion_id.clone(),
            version_id: version,
            decision: DecisionChoice::Accept,
            seen_versions: Vec::new(),
        },
    )
    .unwrap();
    let theirs_commit = commit_document(
        &clone,
        "docs/doc.md",
        &clone_view.content_token,
        Some(base_commit),
        "bob accept",
    );
    push_main(&clone, &theirs_commit);

    let merged = TeffService::semantic_merge(
        &repo,
        &SemanticMergeRequest {
            expected_head: ours_commit.clone(),
            remote: "origin".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: ours_token,
            }],
        },
    )
    .expect("semantic merge");
    assert_eq!(merged.status, "clean");
    let merge_commit = merged.merge_commit.clone().expect("merge commit");
    assert_eq!(merged.parents, vec![ours_commit.clone(), theirs_commit]);
    assert_commit_signed(&repo, &merge_commit);

    let view = TeffService::open_document(&path).unwrap();
    assert!(view.conflicts.is_empty());
    let discussion = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .unwrap();
    assert_eq!(discussion.proposals.len(), 1);
    assert_eq!(discussion.proposals[0].verdict, "accepted");
    let mut contributors = discussion.proposals[0].accept_contributors.clone();
    contributors.sort();
    assert_eq!(contributors, vec!["alice".to_owned(), "bob".to_owned()]);

    let merged_bytes = fs::read(&path).unwrap();
    let merged_token = view.content_token.clone();
    let self_merge = TeffService::semantic_merge(
        &repo,
        &SemanticMergeRequest {
            expected_head: merge_commit.clone(),
            remote: "origin".to_owned(),
            documents: vec![DocumentToken {
                path: "docs/doc.md".to_owned(),
                content_token: merged_token.clone(),
            }],
        },
    )
    .expect("self merge");
    assert_eq!(self_merge.status, "up_to_date");
    assert!(self_merge.merge_commit.is_none());
    assert_eq!(head(&repo), merge_commit);
    assert_eq!(fs::read(&path).unwrap(), merged_bytes);
    let view = TeffService::open_document(&path).unwrap();
    let discussion = view
        .discussions
        .iter()
        .find(|discussion| discussion.id == discussion_id)
        .unwrap();
    assert_eq!(discussion.proposals[0].accept_contributors.len(), 2);

    let view = TeffService::apply_accepted(
        &path,
        &merged_token,
        &ApplyAcceptedRequest { discussion_id },
    )
    .expect("apply unique accepted effect once");
    assert!(view.body.starts_with("Hi world\n"));
    assert_eq!(TeffService::check_paths(&[&path], true).unwrap().code, 0);
}

#[test]
fn a13_explicit_semantic_merge_conflict_resolution() {
    let dir = tempdir().expect("tempdir");
    let (repo, key, allowed) = init_signed_repo(&dir, "repo");
    let remote = init_bare_remote(&dir, "origin.git");
    git_ok(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    let (path, view) = write_repo_doc(&repo, "docs/doc.md", b"base line\nsecond\n");
    let view = comment(&path, &view.content_token, 0, 4, "base note");
    let base_token = view.content_token;
    let base_commit = commit_document(&repo, "docs/doc.md", &base_token, None, "base");
    push_main(&repo, &base_commit);

    let clone = clone_signed(&dir, &remote, "clone", &key, &allowed);
    let theirs_path = clone.join("docs/doc.md");
    let theirs_view = TeffService::open_document(&theirs_path).unwrap();
    let theirs_view = TeffService::direct_edit(
        &theirs_path,
        &theirs_view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 4,
                replacement: b"theirs".to_vec(),
            }],
        },
    )
    .expect("theirs edit");
    let theirs_commit = commit_document(
        &clone,
        "docs/doc.md",
        &theirs_view.content_token,
        Some(base_commit.clone()),
        "theirs edit",
    );
    push_main(&clone, &theirs_commit);

    let ours_view = TeffService::open_document(&path).unwrap();
    let ours_view = TeffService::direct_edit(
        &path,
        &ours_view.content_token,
        &DirectEditRequest {
            edits: vec![BodyEdit {
                start: 0,
                end: 4,
                replacement: b"ours".to_vec(),
            }],
        },
    )
    .expect("ours edit");
    let ours_token = ours_view.content_token.clone();
    let ours_commit = commit_document(
        &repo,
        "docs/doc.md",
        &ours_token,
        Some(base_commit),
        "ours edit",
    );

    let request = SemanticMergeRequest {
        expected_head: ours_commit.clone(),
        remote: "origin".to_owned(),
        documents: vec![DocumentToken {
            path: "docs/doc.md".to_owned(),
            content_token: ours_token.clone(),
        }],
    };
    let merged = TeffService::semantic_merge(&repo, &request).expect("conflict report");
    assert_eq!(merged.status, "conflicts");
    assert!(merged.merge_commit.is_none());
    let report = merged.conflict_report.clone().expect("conflict report");
    assert_eq!(report.documents.len(), 1);
    assert!(!report.documents[0].body.is_empty());
    assert!(TeffService::git_status(&repo).unwrap().clean);

    let mut plan = SemanticConflictPlan::default();
    for index in 0..report.documents[0].body.len() {
        plan.body.push(BodyConflictResolution {
            index,
            choice: MergeBodyChoice::Ours,
        });
    }
    for conflict in &report.documents[0].definitions {
        plan.discussions
            .push(teff_service::DiscussionConflictResolution {
                discussion_id: conflict.discussion_id.clone(),
                choice: teff_service::MergeDiscussionChoice::Ours,
            });
    }
    let mut plans = BTreeMap::new();
    plans.insert("docs/doc.md".to_owned(), plan);
    let resolved = TeffService::resolve_semantic_conflicts(
        &repo,
        &ResolveSemanticConflictsRequest {
            expected_head: ours_commit.clone(),
            expected_theirs: merged.theirs.clone(),
            remote: "origin".to_owned(),
            documents: request.documents,
            plans,
        },
    )
    .expect("explicit resolution");
    assert_eq!(resolved.status, "clean");
    let merge_commit = resolved.merge_commit.clone().expect("merge commit");
    assert_eq!(resolved.parents, vec![ours_commit.clone(), theirs_commit]);
    assert_eq!(commit_parents(&repo, &merge_commit), resolved.parents);
    let resolved_view = TeffService::open_document(&path).unwrap();
    assert!(
        resolved_view.body.starts_with("ours line\nsecond\n"),
        "resolved body: {:?}",
        resolved_view.body
    );
    assert!(!fs::read_to_string(&path).unwrap().contains("theirs"));
    assert_commit_signed(&repo, &merge_commit);
    assert!(TeffService::git_status(&repo).unwrap().clean);
}
