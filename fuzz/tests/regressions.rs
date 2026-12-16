use std::path::PathBuf;

use teff_format::Document;
use teff_fuzz::history::check_core_history;
use teff_fuzz::format::{
    FixtureMutation, MutationOp, assert_format_invariants, check_fixture_mutation,
    decode_fixture_mutation,
};
use teff_fuzz::merge::{check_merge_parts, decode_merge_parts};
use teff_fuzz::service::check_service_external;
use teff_fuzz::{FIXTURE_FILES, VALID_FIXTURE_FILES};

fn corpus_seeds(target: &str) -> Vec<(String, Vec<u8>)> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("corpus")
        .join(target);
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&directory)
        .unwrap_or_else(|error| panic!("read corpus {}: {error}", directory.display()))
        .map(|entry| entry.expect("corpus entry").path())
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "corpus {target} must not be empty");
    paths
        .into_iter()
        .map(|path| {
            let name = path
                .file_name()
                .expect("corpus filename")
                .to_string_lossy()
                .into_owned();
            let bytes = std::fs::read(&path).expect("read corpus seed");
            (name, bytes)
        })
        .collect()
}

#[test]
fn all_fixtures_preserve_parse_invariants() {
    for (name, fixture) in FIXTURE_FILES {
        let document = Document::parse(fixture);
        assert_format_invariants(fixture, &document);
        let expected_valid = VALID_FIXTURE_FILES
            .iter()
            .any(|(valid_name, _)| valid_name == name);
        assert_eq!(
            document.is_valid(),
            expected_valid,
            "fixture {name} validity mismatch: {:?}",
            document.diagnostics()
        );
        assert_eq!(Document::parse(fixture), document, "fixture {name} parse is nondeterministic");
    }
}

#[test]
fn valid_fixture_mutations_preserve_invariants_at_every_offset() {
    let sampled: &[(MutationOp, &[u8])] = &[
        (MutationOp::Xor, &[0x5a]),
        (MutationOp::Delete, &[]),
        (MutationOp::Insert, b" "),
        (MutationOp::Truncate, &[]),
    ];
    for (name, fixture) in VALID_FIXTURE_FILES {
        for offset in 0..fixture.len() {
            let mutation = FixtureMutation {
                op: MutationOp::Replace,
                offset,
                payload: &[0xff],
            };
            let result = std::panic::catch_unwind(|| check_fixture_mutation(fixture, &mutation));
            assert!(
                result.is_ok(),
                "replacement mutation failed for {name} offset={offset}"
            );
        }
        for offset in (0..fixture.len()).step_by(16) {
            for (op, payload) in sampled {
                let mutation = FixtureMutation {
                    op: *op,
                    offset,
                    payload,
                };
                let result = std::panic::catch_unwind(|| check_fixture_mutation(fixture, &mutation));
                assert!(
                    result.is_ok(),
                    "mutation invariant failed for {name} op={op:?} offset={offset}"
                );
            }
        }
        for op in [MutationOp::Insert, MutationOp::Truncate] {
            let mutation = FixtureMutation {
                op,
                offset: fixture.len(),
                payload: b"x",
            };
            let result = std::panic::catch_unwind(|| check_fixture_mutation(fixture, &mutation));
            assert!(
                result.is_ok(),
                "end-offset mutation failed for {name} op={op:?}"
            );
        }
    }
}

#[test]
fn service_external_mutations_never_write_and_classify() {
    let directory = tempfile::Builder::new()
        .prefix("teff-fuzz-regression-")
        .tempdir()
        .expect("tempdir");
    let path: PathBuf = directory.path().join("document.md");
    for (name, fixture) in VALID_FIXTURE_FILES {
        let _ = name;
        check_service_external(fixture, &path);
    }
    let (_, valid) = VALID_FIXTURE_FILES
        .iter()
        .find(|(name, _)| *name == "valid.md")
        .expect("valid fixture");
    for offset in (0..valid.len()).step_by(16) {
        let mut mutated = valid.to_vec();
        mutated[offset] ^= 0x5a;
        check_service_external(&mutated, &path);
    }
}

#[test]
fn format_parse_corpus_preserves_invariants() {
    for (name, bytes) in corpus_seeds("format_parse") {
        let document = Document::parse(&bytes);
        assert_format_invariants(&bytes, &document);
        let _ = name;
    }
}

#[test]
fn fixture_mutation_corpus_preserves_invariants() {
    for (name, bytes) in corpus_seeds("fixture_mutation") {
        let Some((_fixture, fixture, mutation)) = decode_fixture_mutation(&bytes) else {
            panic!("seed {name} failed mutation decode");
        };
        let result = std::panic::catch_unwind(|| check_fixture_mutation(fixture, &mutation));
        assert!(result.is_ok(), "fixture mutation seed {name} failed invariants");
    }
}

#[test]
fn service_external_corpus_classifies_without_writes() {
    let directory = tempfile::Builder::new()
        .prefix("teff-fuzz-corpus-service-")
        .tempdir()
        .expect("tempdir");
    let path = directory.path().join("document.md");
    for (_name, bytes) in corpus_seeds("service_external") {
        check_service_external(&bytes, &path);
    }
}

#[test]
fn merge_triple_corpus_never_returns_invalid_clean_bytes() {
    for (name, bytes) in corpus_seeds("merge_triple") {
        let parts = decode_merge_parts(&bytes);
        let result =
            std::panic::catch_unwind(|| check_merge_parts(parts.base, parts.ours, parts.theirs));
        assert!(result.is_ok(), "merge seed {name} failed invariants");
    }
}

#[test]
fn core_history_corpus_preserves_event_laws() {
    for (name, bytes) in corpus_seeds("core_history") {
        let result = std::panic::catch_unwind(|| check_core_history(&bytes));
        assert!(result.is_ok(), "history seed {name} failed laws");
    }
}
