//! Pure Teff review domain: no parsing, storage, Git, UI, MCP, or filesystem I/O.

pub mod body;
pub mod ci;
pub mod digest;
pub mod document;
pub mod ids;
pub mod policy;
pub mod projection;
pub mod review;

pub use body::{Anchor, Body, SelectionError, SpliceError, Spliced, guarded_splice};
pub use ci::{CheckInput, CheckStatus, aggregate_status, ci_status, file_status, item_status};
pub use digest::{Sha1Digest, fragment_sha1};
pub use document::{
    DiscussionRecord, Document, DomainError, Quarantine, RecordHealth, RefusalReason, State,
    TEFF_REVIEW_SCHEMA, TEFF_REVIEW_SCHEMA_VERSION, ValidationOutcome, ValidationReport,
    anchor_leaf, canonical_discussion_leaves, discussion_id_leaf, discussion_root, event_leaf,
    schema_leaf, summary_leaf, verify_discussion_root,
};
pub use ids::{ActorId, DiscussionId, EventId, IdParseError, OccurrenceId, Revision, VersionId};
pub use policy::UnsettledPolicy;
pub use projection::{
    DocElement, PublicElement, body_bytes, map_hidden_metadata, public_projection,
};
pub use review::{
    CommonBase, Conflict, DecisionKind, Effect, History, HistoryError, MergeError, MergeResult,
    ProposalDraft, ProposalVerdict, ProposalVersion, Resolution, ReviewAction, SubmittedEvent,
    ThreadStatus, merge_from_common_base, merge_without_common_base,
};
