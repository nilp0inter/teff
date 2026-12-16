//! Three-way merge invariant checks for arbitrary base/ours/theirs bytes.

use teff_format::{Anchor, Document, EventElement};
use teff_merge::{MergeError, MergeOutcome, merge_with};

use crate::format::assert_format_invariants;

pub struct MergeParts<'a> {
    pub base: &'a [u8],
    pub ours: &'a [u8],
    pub theirs: &'a [u8],
}

pub fn decode_merge_parts(data: &[u8]) -> MergeParts<'_> {
    if data.len() < 8 {
        let first = data.len() / 3;
        let second = first * 2;
        return MergeParts {
            base: &data[..first],
            ours: &data[first..second],
            theirs: &data[second..],
        };
    }
    let base_want = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    let ours_want = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
    let payload = &data[8..];
    if payload.is_empty() {
        return MergeParts {
            base: &[],
            ours: &[],
            theirs: &[],
        };
    }
    let base_len = base_want % (payload.len() + 1);
    let base = &payload[..base_len];
    let rest = &payload[base_len..];
    let ours_len = if rest.is_empty() {
        0
    } else {
        ours_want % (rest.len() + 1)
    };
    let ours = &rest[..ours_len];
    let theirs = &rest[ours_len..];
    MergeParts {
        base,
        ours,
        theirs,
    }
}

fn render_summary(
    _discussion_id: &str,
    _occurrence: &str,
    _anchor: &Anchor,
    events: &[EventElement],
) -> Result<String, MergeError> {
    Ok(format!("Merged discussion with {} event(s)", events.len()))
}

pub fn check_merge_parts(base: &[u8], ours: &[u8], theirs: &[u8]) {
    let all_valid = Document::parse(base).is_valid()
        && Document::parse(ours).is_valid()
        && Document::parse(theirs).is_valid();
    let outcome = merge_with(base, ours, theirs, render_summary);
    match outcome {
        Err(error) => {
            assert!(
                !all_valid,
                "valid base/ours/theirs returned merge error: {error:?}"
            );
        }
        Ok(MergeOutcome::Conflicts(report)) => {
            assert!(
                !report.body.is_empty() || !report.definitions.is_empty(),
                "conflict outcome carried an empty conflict report"
            );
        }
        Ok(MergeOutcome::Clean(bytes)) => {
            let document = Document::parse(&bytes);
            assert!(
                document.is_valid(),
                "merge returned clean bytes that fail format validation: {:?}",
                document.diagnostics()
            );
            assert_format_invariants(&bytes, &document);
        }
    }
}

pub fn run_merge_triple(data: &[u8]) {
    let parts = decode_merge_parts(data);
    check_merge_parts(parts.base, parts.ours, parts.theirs);
}
