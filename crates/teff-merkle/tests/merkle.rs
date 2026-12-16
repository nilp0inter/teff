use teff_merkle::{
    SHA1_BYTES, SHA1_HEX_LEN, Sha1Digest, digest_bytes, leaf_hash, merkle_root, node_hash,
    verify_root,
};

fn digest(hex: &str) -> Sha1Digest {
    Sha1Digest::from_hex_lower(hex).expect("valid lowercase SHA-1 hex")
}

#[test]
fn sha1_digest_hex_and_bytes_conversion_is_stable() {
    let hex_text = "da39a3ee5e6b4b0d3255bfef95601890afd80709";
    let digest = digest(hex_text);
    let expected_bytes: [u8; SHA1_BYTES] = [
        0xda, 0x39, 0xa3, 0xee, 0x5e, 0x6b, 0x4b, 0x0d, 0x32, 0x55, 0xbf, 0xef, 0x95, 0x60, 0x18,
        0x90, 0xaf, 0xd8, 0x07, 0x09,
    ];

    assert_eq!(digest.to_bytes(), expected_bytes);
    assert_eq!(digest.as_bytes(), &expected_bytes);
    assert_eq!(Sha1Digest::from_bytes(expected_bytes), digest);
    assert_eq!(digest.to_hex(), hex_text);
    assert_eq!(digest.to_hex().len(), SHA1_HEX_LEN);
    assert_eq!(digest.to_string(), hex_text);
    assert_eq!(format!("{digest:?}"), format!("Sha1Digest({hex_text})"));
    assert_eq!(Sha1Digest::from_hex(hex_text), Some(digest));
    assert_eq!(Sha1Digest::from_hex_lower(hex_text), Some(digest));
    assert_eq!(
        Sha1Digest::from_hex_lower("DA39A3EE5E6B4B0D3255BFEF95601890AFD80709"),
        None
    );
    assert_eq!(Sha1Digest::from_hex_lower("da39"), None);
    assert_eq!(
        Sha1Digest::from_hex_lower("zz39a3ee5e6b4b0d3255bfef95601890afd80709"),
        None
    );
}

#[test]
fn digest_bytes_matches_known_sha1_vectors() {
    assert_eq!(
        digest_bytes(b"").to_hex(),
        "da39a3ee5e6b4b0d3255bfef95601890afd80709"
    );
    assert_eq!(
        digest_bytes(b"abc").to_hex(),
        "a9993e364706816aba3e25717850c26c9cd0d89d"
    );
}

#[test]
fn empty_tree_uses_empty_domain_sha1() {
    let root = merkle_root(&[]);

    assert_eq!(root, digest("c4ea21bb365bbeeaf5f2c654883e56d11e43c44e"));
    assert_eq!(root, digest_bytes(&[0x02]));
    assert!(verify_root(&[], root));
    assert!(!verify_root(
        &[],
        digest("0000000000000000000000000000000000000000")
    ));
}

#[test]
fn one_leaf_is_its_leaf_hash() {
    let leaf: &[u8] = b"abc";
    let root = merkle_root(&[leaf]);

    assert_eq!(root, leaf_hash(leaf));
    assert_eq!(root, digest("df6f2007966b8eb39e7eb78aca957499c1a90127"));
    assert!(verify_root(&[leaf], root));
}

#[test]
fn two_leaves_combine_as_left_then_right_node() {
    let left: &[u8] = b"a";
    let right: &[u8] = b"bc";
    let root = merkle_root(&[left, right]);

    assert_eq!(root, node_hash(leaf_hash(left), leaf_hash(right)));
    assert_eq!(root, digest("5d437950ccd436afa6332d4e754a46ebf0da712f"));
}

#[test]
fn odd_final_node_is_promoted_unchanged_never_duplicated() {
    let a: &[u8] = b"a";
    let b: &[u8] = b"b";
    let c: &[u8] = b"c";
    let left = node_hash(leaf_hash(a), leaf_hash(b));
    let right = leaf_hash(c);
    let promoted = node_hash(left, right);
    let duplicated = node_hash(left, node_hash(right, right));
    let root = merkle_root(&[a, b, c]);

    assert_eq!(root, promoted);
    assert_eq!(root, digest("10e474b519f7220bc1e78bd46148b0c1f4670f5d"));
    assert_ne!(root, duplicated);
    assert_ne!(root, digest("f8a9a92655dbbbe0499ffa6506549cfa1ca0a56b"));

    let d: &[u8] = b"d";
    let e: &[u8] = b"e";
    let expected_five = node_hash(
        node_hash(
            node_hash(leaf_hash(a), leaf_hash(b)),
            node_hash(leaf_hash(c), leaf_hash(d)),
        ),
        leaf_hash(e),
    );
    assert_eq!(merkle_root(&[a, b, c, d, e]), expected_five);
    assert_eq!(
        merkle_root(&[a, b, c, d, e]),
        digest("53864bb351fd4f80ab03433930883118810c84bf")
    );
}

#[test]
fn leaf_order_changes_root() {
    let a: &[u8] = b"a";
    let b: &[u8] = b"b";
    let bc: &[u8] = b"bc";

    assert_ne!(merkle_root(&[a, bc]), merkle_root(&[bc, a]));
    assert_ne!(merkle_root(&[a, b]), merkle_root(&[b, a]));
}

#[test]
fn length_prefix_prevents_concatenation_ambiguity() {
    let a: &[u8] = b"a";
    let ab: &[u8] = b"ab";
    let bc: &[u8] = b"bc";
    let c: &[u8] = b"c";

    assert_eq!(
        leaf_hash(a),
        digest("0475af42378f8fd92ac3a7cfaaa2f1bb03b69a39")
    );
    assert_eq!(
        leaf_hash(ab),
        digest("b46790c240512eb6ab9ec17cb11176659133c002")
    );
    assert_ne!(merkle_root(&[a, bc]), merkle_root(&[ab, c]));
    assert_eq!(
        merkle_root(&[a, bc]),
        digest("5d437950ccd436afa6332d4e754a46ebf0da712f")
    );
    assert_eq!(
        merkle_root(&[ab, c]),
        digest("384dae9ce9d448b024d71cc1773b481ea7033df6")
    );
}

#[test]
fn changing_leaf_changes_root_and_breaks_verification() {
    let a: &[u8] = b"a";
    let b: &[u8] = b"b";
    let c: &[u8] = b"c";
    let x: &[u8] = b"x";
    let original = merkle_root(&[a, b, c]);
    let changed = merkle_root(&[a, b, x]);

    assert_ne!(original, changed);
    assert_eq!(original, digest("10e474b519f7220bc1e78bd46148b0c1f4670f5d"));
    assert_eq!(changed, digest("a891c0dde748dbc92b7be27ba16d2e90c38ec59b"));
    assert!(verify_root(&[a, b, c], original));
    assert!(!verify_root(&[a, b, x], original));
    assert!(verify_root(&[a, b, x], changed));
}

#[test]
fn changing_internal_node_changes_root() {
    let a: &[u8] = b"a";
    let b: &[u8] = b"b";
    let c: &[u8] = b"c";
    let d: &[u8] = b"d";
    let x: &[u8] = b"x";
    let left = node_hash(leaf_hash(a), leaf_hash(b));
    let old_right = node_hash(leaf_hash(c), leaf_hash(d));
    let new_right = node_hash(leaf_hash(x), leaf_hash(d));
    let old_root = node_hash(left, old_right);
    let new_root = node_hash(left, new_right);

    assert_ne!(old_right, new_right);
    assert_eq!(merkle_root(&[a, b, c, d]), old_root);
    assert_eq!(merkle_root(&[a, b, x, d]), new_root);
    assert_eq!(old_root, digest("b2246fe59e3369c737089c39a55c0a771b955c11"));
    assert_eq!(new_root, digest("7948ae849a5d5d07c2f4566363cdb51ffa55cd6d"));
    assert_ne!(old_root, new_root);
}

#[test]
fn known_fixed_vectors_match() {
    assert_eq!(
        digest_bytes(b"").to_hex(),
        "da39a3ee5e6b4b0d3255bfef95601890afd80709"
    );
    assert_eq!(
        digest_bytes(b"abc").to_hex(),
        "a9993e364706816aba3e25717850c26c9cd0d89d"
    );
    assert_eq!(
        digest_bytes(&[0x02u8]).to_hex(),
        "c4ea21bb365bbeeaf5f2c654883e56d11e43c44e"
    );
    assert_eq!(
        leaf_hash(b"").to_hex(),
        "c259e771b237769cb6bce9a5ab734c576a6da3e1"
    );
    assert_eq!(
        leaf_hash(b"a").to_hex(),
        "0475af42378f8fd92ac3a7cfaaa2f1bb03b69a39"
    );
    assert_eq!(
        leaf_hash(b"abc").to_hex(),
        "df6f2007966b8eb39e7eb78aca957499c1a90127"
    );
    assert_eq!(
        leaf_hash(b"hello").to_hex(),
        "ad2a2c3187839c55d05792b3bcd4623b4ca77287"
    );

    let a: &[u8] = b"a";
    let b: &[u8] = b"b";
    let c: &[u8] = b"c";
    let d: &[u8] = b"d";
    let e: &[u8] = b"e";
    let bc: &[u8] = b"bc";
    let ab: &[u8] = b"ab";

    assert_eq!(
        merkle_root(&[a, bc]).to_hex(),
        "5d437950ccd436afa6332d4e754a46ebf0da712f"
    );
    assert_eq!(
        merkle_root(&[ab, c]).to_hex(),
        "384dae9ce9d448b024d71cc1773b481ea7033df6"
    );
    assert_eq!(
        merkle_root(&[a, b, c]).to_hex(),
        "10e474b519f7220bc1e78bd46148b0c1f4670f5d"
    );
    assert_eq!(
        merkle_root(&[a, b, c, d, e]).to_hex(),
        "53864bb351fd4f80ab03433930883118810c84bf"
    );
}
