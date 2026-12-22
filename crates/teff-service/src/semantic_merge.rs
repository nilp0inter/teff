#[cfg(feature = "native")]
use std::collections::BTreeMap;
use std::collections::BTreeSet;
#[cfg(feature = "native")]
use std::path::{Path, PathBuf};

use teff_format::{Document as FormatDocument, EventElement};
#[cfg(feature = "native")]
use teff_git::{ConflictEntry, Git, GitError, PreparedMerge};
use teff_merge::{
    AnchorIdentity, BodyChoice, ConflictPlan, ConflictReport, DiscussionChoice,
    DiscussionConflictKind, MergeError, MergeOutcome, ResolveError,
};

use crate::document::render_summary_for_merge;
use crate::error::ServiceError;
#[cfg(feature = "native")]
use crate::git::{head_from_status, relative_document_path, stale_head};
#[cfg(feature = "native")]
use crate::lock::DocumentLock;
use crate::types::{
    AttributeView, BodyConflictView, DiscussionConflictKindView, DiscussionConflictView,
    DocumentConflictReportView, MergeBodyChoice, MergeDiscussionChoice, SemanticAnchorIdentityView,
    SemanticConflictPlan, SemanticDocumentMergeView,
};
#[cfg(feature = "native")]
use crate::types::{
    DocumentToken, ResolveSemanticConflictsRequest, SemanticConflictReportView,
    SemanticMergeRequest, SemanticMergeView,
};

#[cfg(feature = "native")]
struct MergeDocument {
    requested: DocumentToken,
    relative: PathBuf,
    absolute: PathBuf,
}

pub(crate) struct MergeDocumentResult {
    path: String,
    merged: Option<Vec<u8>>,
    report: Option<DocumentConflictReportView>,
}

fn validate_merged_document(bytes: &[u8], path: &str) -> Result<(), ServiceError> {
    let parsed = FormatDocument::parse(bytes);
    if parsed.is_valid() {
        Ok(())
    } else {
        Err(ServiceError::SemanticMerge(format!(
            "merged document `{path}` is invalid"
        )))
    }
}

/// Three-way semantic merge of whole documents from raw bytes.
pub(crate) fn merge_document_bytes(
    path: &str,
    base: &[u8],
    ours: &[u8],
    theirs: &[u8],
) -> Result<MergeDocumentResult, ServiceError> {
    match teff_merge::merge_with(base, ours, theirs, render_summary_for_merge)
        .map_err(|error| ServiceError::SemanticMerge(error.to_string()))?
    {
        MergeOutcome::Clean(bytes) => {
            validate_merged_document(&bytes, path)?;
            Ok(MergeDocumentResult {
                path: path.to_owned(),
                merged: Some(bytes),
                report: None,
            })
        }
        MergeOutcome::Conflicts(report) => Ok(MergeDocumentResult {
            path: path.to_owned(),
            merged: None,
            report: Some(document_conflict_view(path, report)),
        }),
    }
}

/// Applies an explicit service conflict plan to raw three-way inputs.
pub(crate) fn resolve_document_bytes(
    path: &str,
    base: &[u8],
    ours: &[u8],
    theirs: &[u8],
    plan: &SemanticConflictPlan,
) -> Result<Vec<u8>, ServiceError> {
    resolve_with_core_plan(path, base, ours, theirs, &convert_plan(plan)?)
}

/// Applies an already-converted core plan and validates the rebuilt document.
pub(crate) fn resolve_with_core_plan(
    path: &str,
    base: &[u8],
    ours: &[u8],
    theirs: &[u8],
    plan: &ConflictPlan,
) -> Result<Vec<u8>, ServiceError> {
    let bytes = match teff_merge::resolve_with(base, ours, theirs, plan, render_summary_for_merge) {
        Ok(bytes) => bytes,
        Err(error) => Err(match error {
            ResolveError::MissingBodyChoice { .. }
            | ResolveError::ExtraBodyChoice { .. }
            | ResolveError::MissingDiscussionChoice { .. }
            | ResolveError::ExtraDiscussionChoice { .. }
            | ResolveError::UnavailableChoice { .. } => {
                ServiceError::InvalidConflictPlan(error.to_string())
            }
            ResolveError::MarkerAssociation { .. } => {
                ServiceError::SemanticResolution(error.to_string())
            }
            ResolveError::Merge(MergeError::Input(_) | MergeError::Codec(_)) => {
                ServiceError::SemanticMerge(error.to_string())
            }
            ResolveError::Merge(_) => ServiceError::SemanticResolution(error.to_string()),
        })?,
    };
    validate_merged_document(&bytes, path)?;
    Ok(bytes)
}

#[cfg(feature = "native")]
fn guard_clean_expected_head(
    git: &Git,
    operation: &'static str,
    expected_head: &str,
) -> Result<(), ServiceError> {
    git.require_main_branch()?;
    let status = git.status()?;
    let actual = head_from_status(&status);
    if actual.as_deref() != Some(expected_head) {
        return Err(stale_head(
            operation,
            Some(expected_head.to_owned()),
            actual,
        ));
    }
    if !status.is_clean() {
        return Err(ServiceError::DirtyWorktree {
            entries: status
                .entries
                .iter()
                .map(|entry| entry.path.display().to_string())
                .collect(),
        });
    }
    Ok(())
}

#[cfg(feature = "native")]
fn prepare_documents(
    git: &Git,
    requested: &[DocumentToken],
) -> Result<(Vec<MergeDocument>, Vec<DocumentLock>), ServiceError> {
    if requested.is_empty() {
        return Err(ServiceError::InvalidInput(
            "semantic merge requires at least one document".to_owned(),
        ));
    }
    let root = git.root().to_path_buf();
    let mut seen = BTreeSet::new();
    let mut documents = Vec::with_capacity(requested.len());
    let mut lock_paths = BTreeMap::<PathBuf, ()>::new();
    for item in requested {
        let relative = relative_document_path(&item.path)?;
        if !seen.insert(relative.display().to_string()) {
            return Err(ServiceError::InvalidInput(format!(
                "duplicate document path `{}`",
                item.path
            )));
        }
        let absolute = root.join(&relative);
        lock_paths.insert(absolute.clone(), ());
        documents.push(MergeDocument {
            requested: item.clone(),
            relative,
            absolute,
        });
    }

    let mut locks = Vec::with_capacity(lock_paths.len());
    for absolute in lock_paths.keys() {
        locks.push(DocumentLock::try_acquire(absolute)?);
    }
    for document in &documents {
        let raw = std::fs::read(&document.absolute).map_err(|error| {
            ServiceError::io(
                "read document before semantic merge",
                Some(&document.absolute),
                error,
            )
        })?;
        let actual = crate::types::ContentToken::from_bytes(&raw);
        if actual != document.requested.content_token {
            return Err(ServiceError::StaleDocument {
                path: document.requested.path.clone(),
                expected: document.requested.content_token.clone(),
                actual,
            });
        }
    }
    Ok((documents, locks))
}

fn anchor_identity_view(identity: &AnchorIdentity) -> SemanticAnchorIdentityView {
    SemanticAnchorIdentityView {
        occurrence: identity.occurrence.clone(),
        byte_length: identity.byte_length,
        expected_sha1: identity.expected_sha1.to_hex(),
    }
}

fn event_attributes(event: &EventElement) -> Vec<AttributeView> {
    event
        .attributes
        .iter()
        .map(|(name, value)| AttributeView {
            name: name.clone(),
            value: value.clone(),
        })
        .collect()
}

fn discussion_conflict_kind_view(kind: &DiscussionConflictKind) -> DiscussionConflictKindView {
    match kind {
        DiscussionConflictKind::AnchorOccurrence { base, ours, theirs } => {
            DiscussionConflictKindView::AnchorOccurrence {
                base: base.as_ref().map(anchor_identity_view),
                ours: anchor_identity_view(ours),
                theirs: anchor_identity_view(theirs),
            }
        }
        DiscussionConflictKind::Summary { base, ours, theirs } => {
            DiscussionConflictKindView::Summary {
                base: base.clone(),
                ours: ours.clone(),
                theirs: theirs.clone(),
            }
        }
        DiscussionConflictKind::EventIdCollision {
            event_id,
            ours,
            theirs,
        } => DiscussionConflictKindView::EventIdCollision {
            event_id: event_id.clone(),
            ours: event_attributes(ours),
            theirs: event_attributes(theirs),
        },
        DiscussionConflictKind::EventIdAcrossDiscussions {
            event_id,
            first_discussion,
            second_discussion,
        } => DiscussionConflictKindView::EventIdAcrossDiscussions {
            event_id: event_id.clone(),
            first_discussion: first_discussion.clone(),
            second_discussion: second_discussion.clone(),
        },
        DiscussionConflictKind::DeleteVsModify => DiscussionConflictKindView::DeleteVsModify,
        DiscussionConflictKind::CleanupVsReply => DiscussionConflictKindView::CleanupVsReply,
        DiscussionConflictKind::MarkerAssociation { message } => {
            DiscussionConflictKindView::MarkerAssociation {
                message: message.clone(),
            }
        }
    }
}

fn document_conflict_view(path: &str, report: ConflictReport) -> DocumentConflictReportView {
    DocumentConflictReportView {
        path: path.to_owned(),
        body: report
            .body
            .iter()
            .map(|conflict| BodyConflictView {
                base: String::from_utf8_lossy(&conflict.base).into_owned(),
                ours: String::from_utf8_lossy(&conflict.ours).into_owned(),
                theirs: String::from_utf8_lossy(&conflict.theirs).into_owned(),
            })
            .collect(),
        definitions: report
            .definitions
            .iter()
            .map(|conflict| DiscussionConflictView {
                discussion_id: conflict.discussion_id.clone(),
                kind: discussion_conflict_kind_view(&conflict.kind),
            })
            .collect(),
    }
}

pub(crate) fn document_merge_view(result: &MergeDocumentResult) -> SemanticDocumentMergeView {
    SemanticDocumentMergeView {
        path: result.path.clone(),
        status: if result.report.is_some() {
            "conflicts".to_owned()
        } else {
            "clean".to_owned()
        },
        merged: result.merged.clone(),
        conflict_report: result.report.clone(),
    }
}

#[cfg(feature = "native")]
fn clean_view(
    status: &str,
    ours: &str,
    base: &str,
    theirs: &str,
    merge_commit: Option<String>,
    parents: Vec<String>,
    results: &[MergeDocumentResult],
) -> SemanticMergeView {
    SemanticMergeView {
        status: status.to_owned(),
        ours: ours.to_owned(),
        base: base.to_owned(),
        theirs: theirs.to_owned(),
        merge_commit,
        parents,
        documents: results.iter().map(document_merge_view).collect(),
        conflict_report: None,
    }
}

#[cfg(feature = "native")]
fn conflict_view(
    ours: &str,
    base: &str,
    theirs: &str,
    results: Vec<MergeDocumentResult>,
) -> SemanticMergeView {
    let conflict_documents = results
        .iter()
        .filter_map(|result| result.report.clone())
        .collect();
    SemanticMergeView {
        status: "conflicts".to_owned(),
        ours: ours.to_owned(),
        base: base.to_owned(),
        theirs: theirs.to_owned(),
        merge_commit: None,
        parents: Vec::new(),
        documents: results.iter().map(document_merge_view).collect(),
        conflict_report: Some(SemanticConflictReportView {
            documents: conflict_documents,
        }),
    }
}

#[cfg(feature = "native")]
fn merge_document(
    git: &Git,
    base_commit: &str,
    ours_commit: &str,
    theirs_commit: &str,
    document: &MergeDocument,
) -> Result<MergeDocumentResult, ServiceError> {
    let base = git.read_document_bytes(base_commit, &document.relative)?;
    let ours = git.read_document_bytes(ours_commit, &document.relative)?;
    let theirs = git.read_document_bytes(theirs_commit, &document.relative)?;
    let ours_token = crate::types::ContentToken::from_bytes(&ours);
    if ours_token != document.requested.content_token {
        return Err(ServiceError::StaleDocument {
            path: document.requested.path.clone(),
            expected: document.requested.content_token.clone(),
            actual: ours_token,
        });
    }
    merge_document_bytes(&document.requested.path, &base, &ours, &theirs)
}

fn convert_plan(plan: &SemanticConflictPlan) -> Result<ConflictPlan, ServiceError> {
    let mut seen_body = BTreeSet::new();
    let mut seen_discussions = BTreeSet::new();
    let mut core = ConflictPlan::new();
    for entry in &plan.body {
        if !seen_body.insert(entry.index) {
            return Err(ServiceError::InvalidConflictPlan(format!(
                "duplicate choice for body conflict {}",
                entry.index
            )));
        }
        core = core.choose_body(
            entry.index,
            match entry.choice {
                MergeBodyChoice::Base => BodyChoice::Base,
                MergeBodyChoice::Ours => BodyChoice::Ours,
                MergeBodyChoice::Theirs => BodyChoice::Theirs,
                MergeBodyChoice::Delete => BodyChoice::Delete,
            },
        );
    }
    for entry in &plan.discussions {
        if !seen_discussions.insert(entry.discussion_id.clone()) {
            return Err(ServiceError::InvalidConflictPlan(format!(
                "duplicate choice for discussion `{}`",
                entry.discussion_id
            )));
        }
        core = core.choose_discussion(
            entry.discussion_id.clone(),
            match entry.choice {
                MergeDiscussionChoice::Base => DiscussionChoice::Base,
                MergeDiscussionChoice::Ours => DiscussionChoice::Ours,
                MergeDiscussionChoice::Theirs => DiscussionChoice::Theirs,
                MergeDiscussionChoice::Delete => DiscussionChoice::Delete,
            },
        );
    }
    Ok(core)
}

#[cfg(feature = "native")]
fn resolve_document(
    git: &Git,
    base_commit: &str,
    ours_commit: &str,
    theirs_commit: &str,
    document: &MergeDocument,
    plan: &ConflictPlan,
) -> Result<Vec<u8>, ServiceError> {
    let base = git.read_document_bytes(base_commit, &document.relative)?;
    let ours = git.read_document_bytes(ours_commit, &document.relative)?;
    let theirs = git.read_document_bytes(theirs_commit, &document.relative)?;
    resolve_with_core_plan(&document.requested.path, &base, &ours, &theirs, plan)
}

#[cfg(feature = "native")]
fn conflict_entries_paths(conflicts: &[ConflictEntry]) -> Vec<String> {
    conflicts
        .iter()
        .map(|conflict| conflict.path.display().to_string())
        .collect()
}

#[cfg(feature = "native")]
fn finish_prepared_merge(
    git: &Git,
    ours: &str,
    base: &str,
    theirs: &str,
    documents: &[MergeDocument],
    merged: &[Vec<u8>],
) -> Result<SemanticMergeView, ServiceError> {
    let staged_result = (|| -> Result<String, ServiceError> {
        for (document, bytes) in documents.iter().zip(merged) {
            validate_merged_document(bytes, &document.requested.path)?;
            crate::atomic_write(&document.absolute, bytes)?;
        }
        let paths: Vec<PathBuf> = documents
            .iter()
            .map(|document| document.relative.clone())
            .collect();
        let _ = git.stage_documents(&paths)?;
        let conflicts = git.conflicts()?;
        if !conflicts.is_empty() {
            return Err(ServiceError::UnresolvedConflicts {
                paths: conflict_entries_paths(&conflicts),
            });
        }
        if git.merge_head()?.as_deref() != Some(theirs) {
            return Err(ServiceError::SemanticMerge(
                "prepared MERGE_HEAD changed during semantic merge".to_owned(),
            ));
        }
        let commit = git.continue_merge()?;
        Ok(commit.commit)
    })();
    let commit = match staged_result {
        Ok(commit) => commit,
        Err(error) => {
            if git.merge_in_progress().unwrap_or(false) {
                let _ = git.abort_merge();
            }
            return Err(error);
        }
    };
    let results: Vec<MergeDocumentResult> = documents
        .iter()
        .zip(merged)
        .map(|(document, bytes)| MergeDocumentResult {
            path: document.requested.path.clone(),
            merged: Some(bytes.clone()),
            report: None,
        })
        .collect();
    Ok(clean_view(
        "clean",
        ours,
        base,
        theirs,
        Some(commit),
        vec![ours.to_owned(), theirs.to_owned()],
        &results,
    ))
}

#[cfg(feature = "native")]
fn target_document_results(
    git: &Git,
    target_commit: &str,
    documents: &[MergeDocument],
) -> Result<Vec<MergeDocumentResult>, ServiceError> {
    let mut results = Vec::with_capacity(documents.len());
    for document in documents {
        let bytes = git.read_document_bytes(target_commit, &document.relative)?;
        validate_merged_document(&bytes, &document.requested.path)?;
        results.push(MergeDocumentResult {
            path: document.requested.path.clone(),
            merged: Some(bytes),
            report: None,
        });
    }
    Ok(results)
}

#[cfg(feature = "native")]
fn complete_with_prepared_merge(
    git: &Git,
    expected_head: &str,
    remote: &str,
    base: &str,
    theirs: &str,
    documents: &[MergeDocument],
    merged: &[Vec<u8>],
) -> Result<SemanticMergeView, ServiceError> {
    let second = git.fetch(remote)?;
    guard_clean_expected_head(git, "semantic merge", expected_head)?;
    if second.commit != theirs {
        return Err(ServiceError::StaleRemoteHead {
            expected: theirs.to_owned(),
            actual: Some(second.commit),
        });
    }
    let confirmed_base = git.merge_base(expected_head, theirs)?;
    if confirmed_base != base {
        return Err(ServiceError::SemanticMerge(
            "merge base changed during semantic merge".to_owned(),
        ));
    }
    if theirs == expected_head || confirmed_base == theirs {
        let results = target_document_results(git, expected_head, documents)?;
        return Ok(clean_view(
            "up_to_date",
            expected_head,
            base,
            theirs,
            None,
            vec![expected_head.to_owned()],
            &results,
        ));
    }
    if confirmed_base == expected_head {
        let results = target_document_results(git, theirs, documents)?;
        let outcome = match git.fast_forward_main(expected_head, theirs) {
            Ok(outcome) => outcome,
            Err(GitError::HeadMismatch { expected, actual }) => {
                return Err(stale_head("semantic merge", Some(expected), actual));
            }
            Err(error) => return Err(error.into()),
        };
        return Ok(clean_view(
            "fast_forward",
            expected_head,
            base,
            theirs,
            Some(outcome.commit.clone()),
            vec![outcome.commit],
            &results,
        ));
    }
    let prepared = match git.begin_merge_main(expected_head, theirs) {
        Ok(prepared) => prepared,
        Err(GitError::HeadMismatch { expected, actual }) => {
            return Err(stale_head("semantic merge", Some(expected), actual));
        }
        Err(error) => return Err(error.into()),
    };
    match prepared {
        PreparedMerge::Prepared {
            ours,
            theirs: prepared_theirs,
            base: prepared_base,
            ..
        }
        | PreparedMerge::Conflicts {
            ours,
            theirs: prepared_theirs,
            base: prepared_base,
            ..
        } => {
            if ours != expected_head {
                if git.merge_in_progress().unwrap_or(false) {
                    let _ = git.abort_merge();
                }
                return Err(stale_head(
                    "semantic merge",
                    Some(expected_head.to_owned()),
                    Some(ours),
                ));
            }
            if prepared_theirs != theirs {
                if git.merge_in_progress().unwrap_or(false) {
                    let _ = git.abort_merge();
                }
                return Err(ServiceError::StaleRemoteHead {
                    expected: theirs.to_owned(),
                    actual: Some(prepared_theirs),
                });
            }
            if prepared_base != base {
                if git.merge_in_progress().unwrap_or(false) {
                    let _ = git.abort_merge();
                }
                return Err(ServiceError::SemanticMerge(
                    "merge base changed during semantic merge".to_owned(),
                ));
            }
            finish_prepared_merge(git, expected_head, base, theirs, documents, merged)
        }
        PreparedMerge::UpToDate { commit, .. } => Err(ServiceError::SemanticMerge(format!(
            "divergent merge unexpectedly reported up to date at {commit}"
        ))),
        PreparedMerge::FastForward { commit, .. } => Err(ServiceError::SemanticMerge(format!(
            "divergent merge unexpectedly fast-forwarded to {commit}"
        ))),
    }
}

#[cfg(feature = "native")]
pub(crate) fn semantic_merge(
    path: &Path,
    request: &SemanticMergeRequest,
) -> Result<SemanticMergeView, ServiceError> {
    let git = Git::open(path)?;
    guard_clean_expected_head(&git, "semantic merge", &request.expected_head)?;
    let (documents, _locks) = prepare_documents(&git, &request.documents)?;

    let fetched = git.fetch(&request.remote)?;
    let base = git.merge_base(&request.expected_head, &fetched.commit)?;
    let mut results = Vec::with_capacity(documents.len());
    for document in &documents {
        results.push(merge_document(
            &git,
            &base,
            &request.expected_head,
            &fetched.commit,
            document,
        )?);
    }
    if results.iter().any(|result| result.report.is_some()) {
        return Ok(conflict_view(
            &request.expected_head,
            &base,
            &fetched.commit,
            results,
        ));
    }
    let merged: Vec<Vec<u8>> = results
        .into_iter()
        .map(|result| {
            result.merged.ok_or_else(|| {
                ServiceError::SemanticMerge("clean result omitted merged bytes".to_owned())
            })
        })
        .collect::<Result<_, _>>()?;
    complete_with_prepared_merge(
        &git,
        &request.expected_head,
        &request.remote,
        &base,
        &fetched.commit,
        &documents,
        &merged,
    )
}

#[cfg(feature = "native")]
pub(crate) fn resolve_semantic_conflicts(
    path: &Path,
    request: &ResolveSemanticConflictsRequest,
) -> Result<SemanticMergeView, ServiceError> {
    let git = Git::open(path)?;
    guard_clean_expected_head(&git, "semantic resolution", &request.expected_head)?;
    let (documents, _locks) = prepare_documents(&git, &request.documents)?;
    let document_paths: BTreeSet<String> = request
        .documents
        .iter()
        .map(|document| document.path.clone())
        .collect();
    for document_path in &document_paths {
        if !request.plans.contains_key(document_path) {
            return Err(ServiceError::InvalidConflictPlan(format!(
                "missing document plan for `{document_path}`"
            )));
        }
    }
    for planned_path in request.plans.keys() {
        if !document_paths.contains(planned_path) {
            return Err(ServiceError::InvalidConflictPlan(format!(
                "extra document plan for `{planned_path}`"
            )));
        }
    }
    let fetched = git.fetch(&request.remote)?;
    if fetched.commit != request.expected_theirs {
        return Err(ServiceError::StaleRemoteHead {
            expected: request.expected_theirs.clone(),
            actual: Some(fetched.commit),
        });
    }
    let base = git.merge_base(&request.expected_head, &fetched.commit)?;

    let mut merged = Vec::with_capacity(documents.len());
    for document in &documents {
        let plan = convert_plan(request.plans.get(&document.requested.path).ok_or_else(|| {
            ServiceError::InvalidConflictPlan(format!(
                "missing document plan for `{}`",
                document.requested.path
            ))
        })?)?;
        merged.push(resolve_document(
            &git,
            &base,
            &request.expected_head,
            &fetched.commit,
            document,
            &plan,
        )?);
    }
    complete_with_prepared_merge(
        &git,
        &request.expected_head,
        &request.remote,
        &base,
        &fetched.commit,
        &documents,
        &merged,
    )
}
