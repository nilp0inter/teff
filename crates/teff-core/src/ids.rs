use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;
use uuid::{Uuid, Variant};

/// Stable identity of a human or automated review actor.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ActorId(String);

impl ActorId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for ActorId {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for ActorId {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl fmt::Display for ActorId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Strict parse error for canonical lowercase hyphenated UUIDv7 identifiers.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum IdParseError {
    InvalidLength,
    InvalidSeparator,
    InvalidHex,
    NotVersion7,
    NotRfc4122Variant,
}

impl fmt::Display for IdParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidLength => "identifier must contain 36 characters",
            Self::InvalidSeparator => "identifier must use canonical hyphen positions",
            Self::InvalidHex => "identifier must use lowercase hexadecimal characters",
            Self::NotVersion7 => "identifier must be a UUID version 7",
            Self::NotRfc4122Variant => "identifier must use the RFC 4122 variant",
        })
    }
}

impl std::error::Error for IdParseError {}

fn parse_uuid_v7(value: &str) -> Result<Uuid, IdParseError> {
    let bytes = value.as_bytes();
    if bytes.len() != 36 {
        return Err(IdParseError::InvalidLength);
    }
    for (index, byte) in bytes.iter().enumerate() {
        if matches!(index, 8 | 13 | 18 | 23) {
            if *byte != b'-' {
                return Err(IdParseError::InvalidSeparator);
            }
        } else if !matches!(*byte, b'0'..=b'9' | b'a'..=b'f') {
            return Err(IdParseError::InvalidHex);
        }
    }
    let uuid = Uuid::parse_str(value).map_err(|_| IdParseError::InvalidHex)?;
    if uuid.get_version_num() != 7 {
        return Err(IdParseError::NotVersion7);
    }
    if uuid.get_variant() != Variant::RFC4122 {
        return Err(IdParseError::NotRfc4122Variant);
    }
    Ok(uuid)
}

macro_rules! uuid_v7_id {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
        pub struct $name(Uuid);

        impl $name {
            /// Explicitly generate a fresh UUIDv7 identifier.
            pub fn new_v7() -> Self {
                Self(Uuid::now_v7())
            }

            /// Parse a strict canonical lowercase hyphenated UUIDv7.
            pub fn parse(value: &str) -> Result<Self, IdParseError> {
                parse_uuid_v7(value).map(Self)
            }

            /// Raw UUID bytes for canonical domain leaves.
            pub fn as_bytes(&self) -> &[u8; 16] {
                self.0.as_bytes()
            }
        }

        impl FromStr for $name {
            type Err = IdParseError;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                Self::parse(value)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(formatter)
            }
        }

        impl PartialOrd for $name {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }

        impl Ord for $name {
            fn cmp(&self, other: &Self) -> Ordering {
                self.0.as_bytes().cmp(other.0.as_bytes())
            }
        }
    };
}

uuid_v7_id!(DiscussionId, "UUIDv7-backed opaque discussion identity.");
uuid_v7_id!(EventId, "UUIDv7-backed opaque submitted-event identity.");
uuid_v7_id!(OccurrenceId, "UUIDv7-backed opaque occurrence identity.");
uuid_v7_id!(VersionId, "UUIDv7-backed opaque proposal-version identity.");

/// Document revision used for optimistic concurrency checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Default)]
pub struct Revision(u64);

impl Revision {
    pub const ZERO: Self = Self(0);

    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u64 {
        self.0
    }

    pub fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

impl From<u64> for Revision {
    fn from(value: u64) -> Self {
        Self::new(value)
    }
}

impl fmt::Display for Revision {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}
