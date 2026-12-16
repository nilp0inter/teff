use crate::digest::{Sha1Digest, fragment_sha1};
use std::fmt;

/// Body bytes B after Teff elements have been removed.
#[derive(Clone, Debug, Default, Eq, PartialEq, Hash)]
pub struct Body(Vec<u8>);

impl Body {
    pub fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self(bytes.into())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// True when `index` is a UTF-8 scalar boundary in a valid UTF-8 body.
    pub fn is_utf8_boundary(&self, index: usize) -> bool {
        std::str::from_utf8(&self.0)
            .map(|text| text.is_char_boundary(index))
            .unwrap_or(false)
    }
}

impl From<Vec<u8>> for Body {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl From<&[u8]> for Body {
    fn from(bytes: &[u8]) -> Self {
        Self(bytes.to_vec())
    }
}

impl AsRef<[u8]> for Body {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// Abstract anchor: marker endpoint in B, selected UTF-8 byte length, expected SHA-1.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct Anchor {
    pub marker_endpoint: usize,
    pub byte_length: usize,
    pub expected_sha1: Sha1Digest,
}

impl Anchor {
    pub const fn new(
        marker_endpoint: usize,
        byte_length: usize,
        expected_sha1: Sha1Digest,
    ) -> Self {
        Self {
            marker_endpoint,
            byte_length,
            expected_sha1,
        }
    }

    pub fn for_fragment(marker_endpoint: usize, fragment: &[u8]) -> Self {
        Self {
            marker_endpoint,
            byte_length: fragment.len(),
            expected_sha1: fragment_sha1(fragment),
        }
    }

    /// Start offset of the selected fragment, or a selection guard failure.
    pub fn selection_start(&self, body: &Body) -> Result<usize, SelectionError> {
        if self.marker_endpoint > body.len() {
            return Err(SelectionError::EndpointOutOfBounds);
        }
        if self.byte_length == 0 {
            return Ok(self.marker_endpoint);
        }
        if self.byte_length > self.marker_endpoint {
            return Err(SelectionError::LengthExceedsEndpoint);
        }
        let start = self.marker_endpoint - self.byte_length;
        if !body.is_utf8_boundary(start) {
            return Err(SelectionError::StartNotUtf8Boundary);
        }
        if !body.is_utf8_boundary(self.marker_endpoint) {
            return Err(SelectionError::EndpointNotUtf8Boundary);
        }
        Ok(start)
    }

    pub fn selected<'a>(&self, body: &'a Body) -> Result<&'a [u8], SelectionError> {
        let start = self.selection_start(body)?;
        Ok(&body.as_bytes()[start..self.marker_endpoint])
    }

    pub fn selected_range(&self, body: &Body) -> Result<std::ops::Range<usize>, SelectionError> {
        let start = self.selection_start(body)?;
        Ok(start..self.marker_endpoint)
    }

    pub fn actual_sha1(&self, body: &Body) -> Option<Sha1Digest> {
        self.selected(body).ok().map(fragment_sha1)
    }

    pub fn is_synced(&self, body: &Body) -> bool {
        self.selected(body)
            .map(|fragment| fragment_sha1(fragment) == self.expected_sha1)
            .unwrap_or(false)
    }

    /// Anchor for the replacement bytes placed at `start`.
    pub fn after_replacement(&self, start: usize, replacement: &[u8]) -> Self {
        Self {
            marker_endpoint: start + replacement.len(),
            byte_length: replacement.len(),
            expected_sha1: fragment_sha1(replacement),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SelectionError {
    EndpointOutOfBounds,
    LengthExceedsEndpoint,
    StartNotUtf8Boundary,
    EndpointNotUtf8Boundary,
}

impl fmt::Display for SelectionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::EndpointOutOfBounds => "anchor endpoint is outside the body",
            Self::LengthExceedsEndpoint => "anchor byte length exceeds its endpoint",
            Self::StartNotUtf8Boundary => "selection start is not a UTF-8 boundary",
            Self::EndpointNotUtf8Boundary => "selection endpoint is not a UTF-8 boundary",
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SpliceError {
    Selection(SelectionError),
    DigestMismatch {
        expected: Sha1Digest,
        actual: Sha1Digest,
    },
}

impl fmt::Display for SpliceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Selection(error) => error.fmt(formatter),
            Self::DigestMismatch { expected, actual } => {
                write!(
                    formatter,
                    "digest mismatch: expected {expected}, actual {actual}"
                )
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Spliced {
    pub body: Body,
    pub anchor: Anchor,
}

/// Guarded splice: apply replacement only when the current selected fragment matches.
pub fn guarded_splice(
    body: &Body,
    anchor: &Anchor,
    replacement: &[u8],
) -> Result<Spliced, SpliceError> {
    let start = anchor
        .selection_start(body)
        .map_err(SpliceError::Selection)?;
    let end = anchor.marker_endpoint;
    let fragment = &body.as_bytes()[start..end];
    let actual = fragment_sha1(fragment);
    if actual != anchor.expected_sha1 {
        return Err(SpliceError::DigestMismatch {
            expected: anchor.expected_sha1,
            actual,
        });
    }

    let mut bytes = Vec::with_capacity(body.len() - fragment.len() + replacement.len());
    bytes.extend_from_slice(&body.as_bytes()[..start]);
    bytes.extend_from_slice(replacement);
    bytes.extend_from_slice(&body.as_bytes()[end..]);
    Ok(Spliced {
        body: Body::new(bytes),
        anchor: anchor.after_replacement(start, replacement),
    })
}
