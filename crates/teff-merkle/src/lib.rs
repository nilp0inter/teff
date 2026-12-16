//! Shared SHA-1 digest and domain-separated Merkle tree primitives.

use std::fmt;

use sha1::{Digest, Sha1};

pub const SHA1_BYTES: usize = 20;
pub const SHA1_HEX_LEN: usize = 40;

const LEAF_DOMAIN: &[u8] = &[0x00];
const NODE_DOMAIN: &[u8] = &[0x01];
const EMPTY_DOMAIN: &[u8] = &[0x02];

/// A SHA-1 digest stored as raw bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Sha1Digest([u8; SHA1_BYTES]);

impl Sha1Digest {
    /// Constructs a digest from raw bytes.
    pub const fn from_bytes(bytes: [u8; SHA1_BYTES]) -> Self {
        Self(bytes)
    }

    /// Returns the raw digest bytes.
    pub const fn as_bytes(&self) -> &[u8; SHA1_BYTES] {
        &self.0
    }

    /// Returns the raw digest bytes by value.
    pub const fn to_bytes(self) -> [u8; SHA1_BYTES] {
        self.0
    }

    /// Returns the canonical lowercase 40-character hexadecimal form.
    pub fn to_hex(&self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut output = String::with_capacity(SHA1_HEX_LEN);
        for byte in self.0 {
            output.push(HEX[(byte >> 4) as usize] as char);
            output.push(HEX[(byte & 0x0f) as usize] as char);
        }
        output
    }

    /// Parses exactly 40 lowercase hexadecimal characters.
    pub fn from_hex_lower(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        if bytes.len() != SHA1_HEX_LEN {
            return None;
        }
        let mut output = [0u8; SHA1_BYTES];
        let (pairs, _) = bytes.as_chunks::<2>();
        for (index, pair) in pairs.iter().enumerate() {
            let high = lower_hex_nibble(pair[0])?;
            let low = lower_hex_nibble(pair[1])?;
            output[index] = (high << 4) | low;
        }
        Some(Self::from_bytes(output))
    }

    /// Parses exactly 40 lowercase hexadecimal characters.
    pub fn from_hex(text: &str) -> Option<Self> {
        Self::from_hex_lower(text)
    }
}

fn lower_hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

impl fmt::Display for Sha1Digest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_hex())
    }
}

impl fmt::Debug for Sha1Digest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Sha1Digest({})", self.to_hex())
    }
}

fn finish(hasher: Sha1) -> Sha1Digest {
    let digest = hasher.finalize();
    let mut bytes = [0u8; SHA1_BYTES];
    bytes.copy_from_slice(&digest);
    Sha1Digest::from_bytes(bytes)
}

/// Computes the raw SHA-1 digest of `bytes`.
pub fn digest_bytes(bytes: &[u8]) -> Sha1Digest {
    let mut hasher = Sha1::new();
    hasher.update(bytes);
    finish(hasher)
}

/// Hashes one leaf: `SHA1(0x00 || u64_be(len) || payload)`.
pub fn leaf_hash(payload: &[u8]) -> Sha1Digest {
    let mut hasher = Sha1::new();
    hasher.update(LEAF_DOMAIN);
    hasher.update((payload.len() as u64).to_be_bytes());
    hasher.update(payload);
    finish(hasher)
}

/// Hashes an internal node: `SHA1(0x01 || left || right)`.
pub fn node_hash(left: Sha1Digest, right: Sha1Digest) -> Sha1Digest {
    let mut hasher = Sha1::new();
    hasher.update(NODE_DOMAIN);
    hasher.update(left.0);
    hasher.update(right.0);
    finish(hasher)
}

/// Computes the Merkle root for ordered leaves. An odd final node at each level
/// is promoted unchanged and never duplicated. The empty root is `SHA1(0x02)`.
pub fn merkle_root(leaves: &[&[u8]]) -> Sha1Digest {
    if leaves.is_empty() {
        return digest_bytes(EMPTY_DOMAIN);
    }

    let mut level: Vec<Sha1Digest> = leaves.iter().map(|leaf| leaf_hash(leaf)).collect();
    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        let (pairs, remainder) = level.as_chunks::<2>();
        for pair in pairs {
            next.push(node_hash(pair[0], pair[1]));
        }
        if let Some(&last) = remainder.first() {
            next.push(last);
        }
        level = next;
    }
    level[0]
}

/// Returns whether `expected` matches the Merkle root of `leaves`.
pub fn verify_root(leaves: &[&[u8]], expected: Sha1Digest) -> bool {
    merkle_root(leaves) == expected
}
