//! Native wire dump for the engine parity check.
//!
//! Run with `TEFF_PARITY_OUT=<file> cargo test -p teff-service --test
//! wire_parity -- --ignored`. The companion script
//! `crates/teff-wasm/scripts/node-parity.mjs` runs the same fixtures through
//! the WASM engine under Node and the two JSON documents must be identical.
//! Event identifiers embed wall-clock UUIDs, so both dumps normalize them to
//! a fixed placeholder before comparison.

use std::path::PathBuf;

use teff_service::{
    AddCommentRequest, ByteDocument, ContentToken, DirectEditRequest, DocumentOperation,
    RecoveryMode, RecoveryRequest, ReplyRequest, ReviewRequest, ReviewStep, SemanticConflictPlan,
};

fn token(raw: &[u8]) -> ContentToken {
    ContentToken::from_bytes(raw)
}

/// Event identifiers embed UUID v7 millisecond timestamps and are sorted by
/// full id. Putting each event-producing operation in its own millisecond
/// bucket makes id order equal creation order in every run, on both sides of
/// the parity comparison.
fn tick() {
    std::thread::sleep(std::time::Duration::from_millis(3));
}

fn uuid_stable(value: &str) -> String {
    // Replace UUID v7 identifiers (time-ordered, differ per run). UUIDs are
    // ASCII; the scan works on chars so multi-byte text passes through.
    let chars: Vec<char> = value.chars().collect();
    let mut out = String::with_capacity(value.len());
    let mut i = 0usize;
    while i < chars.len() {
        if i + 36 <= chars.len() && is_uuid_chars(&chars, i) {
            out.push_str("uuid-stable");
            i += 36;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Replaces maximal runs of exactly 40 lowercase hex characters (content
/// tokens, anchor and root digests) whose inputs contain per-run identifiers.
/// Runs of other lengths (normalized hex byte payloads) stay intact. The node
/// harness applies the identical expression after its own UUID masking.
fn replace_hex40_runs(text: &str) -> String {
    let is_hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < chars.len() {
        if is_hex(chars[i]) {
            let mut end = i;
            while end < chars.len() && is_hex(chars[end]) {
                end += 1;
            }
            if end - i == 40 {
                out.push_str("sha1-stable");
            } else {
                out.extend(&chars[i..end]);
            }
            i = end;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn is_uuid(bytes: &[u8], start: usize) -> bool {
    let hex = |c: u8| c.is_ascii_digit() || (b'a'..=b'f').contains(&c.to_ascii_lowercase());
    let shape = [8, 4, 4, 4, 12];
    let mut position = start;
    for (group, width) in shape.iter().enumerate() {
        if group > 0 {
            if bytes.get(position) != Some(&b'-') {
                return false;
            }
            position += 1;
        }
        for _ in 0..*width {
            if !hex(*bytes.get(position).unwrap_or(&0)) {
                return false;
            }
            position += 1;
        }
    }
    position == start + 36
}

fn is_uuid_chars(chars: &[char], start: usize) -> bool {
    let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c.to_ascii_lowercase());
    let shape = [8, 4, 4, 4, 12];
    let mut position = start;
    for (group, width) in shape.iter().enumerate() {
        if group > 0 {
            if chars.get(position) != Some(&'-') {
                return false;
            }
            position += 1;
        }
        for _ in 0..*width {
            if !hex(*chars.get(position).unwrap_or(&'\0')) {
                return false;
            }
            position += 1;
        }
    }
    position == start + 36
}

/// Replaces embedded UUIDs in raw bytes and renders hex so both dumps compare
/// byte sequences without exposing per-run identifiers. UUIDs are fixed-length
/// ASCII, so surrounding offsets stay identical.
fn stable_hex(bytes: &[u8]) -> String {
    let mut normalized = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if i + 36 <= bytes.len() && is_uuid(bytes, i) {
            normalized.extend_from_slice(b"uuid-stable");
            i += 36;
        } else {
            normalized.push(bytes[i]);
            i += 1;
        }
    }
    // Document text embeds 40-hex digests (roots) computed over per-run ids;
    // mask maximal 40-hex runs before hex-encoding so offsets stay aligned.
    let hexchar = |c: u8| c.is_ascii_digit() || (b'a'..=b'f').contains(&c.to_ascii_lowercase());
    let mut masked = Vec::with_capacity(normalized.len());
    let mut i = 0usize;
    while i < normalized.len() {
        if hexchar(normalized[i]) {
            let mut end = i;
            while end < normalized.len() && hexchar(normalized[end]) {
                end += 1;
            }
            if end - i == 40 {
                masked.extend_from_slice(b"sha1-stable");
            } else {
                masked.extend_from_slice(&normalized[i..end]);
            }
            i = end;
        } else {
            masked.push(normalized[i]);
            i += 1;
        }
    }
    let mut hex = String::with_capacity(masked.len() * 2);
    for byte in masked {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

fn error_code<T: std::fmt::Debug>(result: Result<T, teff_service::ServiceError>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(error) => error.code().to_owned(),
    }
}

/// Makes run-to-run ordering deterministic. Event and proposal identifiers
/// embed UUID v7 values whose random parts differ per run, so same-millisecond
/// items could sort differently between the native and engine runs. Ordering
/// uses content-derived keys instead; the node harness applies the same keys.
fn field(item: &serde_json::Value, key: &str) -> String {
    match item.get(key) {
        Some(serde_json::Value::String(text)) => text.clone(),
        Some(serde_json::Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn stabilize(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Array(items) => {
            for item in items.iter_mut() {
                stabilize(item);
            }
        }
        serde_json::Value::Object(map) => {
            for item in map.values_mut() {
                stabilize(item);
            }
            // Compare raw byte fields as normalized hex strings.
            for key in ["bytes", "merged"] {
                if let Some(serde_json::Value::Array(items)) = map.get_mut(key) {
                    let raw: Vec<u8> = items
                        .iter()
                        .filter_map(|item| item.as_u64().map(|value| value as u8))
                        .collect();
                    map.insert(key.to_owned(), serde_json::Value::String(stable_hex(&raw)));
                }
            }
            if let Some(serde_json::Value::Array(items)) = map.get_mut("events") {
                items.sort_by(|left, right| {
                    (
                        field(left, "kind"),
                        field(left, "actor"),
                        field(left, "text"),
                    )
                        .cmp(&(
                            field(right, "kind"),
                            field(right, "actor"),
                            field(right, "text"),
                        ))
                });
            }
            if let Some(serde_json::Value::Array(items)) = map.get_mut("proposals") {
                items.sort_by_key(|item| {
                    let version = item.get("version").cloned().unwrap_or_default();
                    (
                        field(&version, "effect"),
                        field(&version, "occurrence"),
                        field(&version, "revision"),
                    )
                });
            }
            for key in ["seen_versions", "seen_replies", "accept_contributors"] {
                if let Some(serde_json::Value::Array(items)) = map.get_mut(key) {
                    for item in items.iter_mut() {
                        if let serde_json::Value::String(text) = item {
                            *text = uuid_stable(text);
                        }
                    }
                    items.sort_by_key(serde_json::Value::to_string);
                }
            }
        }
        _ => {}
    }
}

#[test]
#[ignore = "writes the native parity dump; run via TEFF_PARITY_OUT"]
fn dump_native_wire_fixtures() {
    let out = std::env::var("TEFF_PARITY_OUT").expect("TEFF_PARITY_OUT must be set");
    let mut fixtures = Vec::<serde_json::Value>::new();

    let plain = b"# Title\n\nShared paragraph text here.\n".to_vec();
    let unicode = "Ünïcödé 🌍 wörld\n".as_bytes().to_vec();
    let malformed: Vec<u8> = {
        let mut bytes = b"Not markdown ".to_vec();
        bytes.extend_from_slice("🌍".as_bytes());
        bytes.extend_from_slice(&[0x00, 0xff]);
        bytes.extend_from_slice(b" end\n");
        bytes
    };

    // Inspections over plain, unicode, and malformed inputs.
    for (name, raw) in [
        ("plain", &plain),
        ("unicode", &unicode),
        ("malformed", &malformed),
    ] {
        let document = ByteDocument::from_bytes(raw.clone()).expect("load");
        fixtures.push(serde_json::json!({
            "case": format!("view-{name}"),
            "view": document.view("docs/file one.md"),
            "check": document.check("docs/file one.md", true),
        }));
        let valid = document.validate_for_commit("docs/file one.md", &token(raw));
        fixtures.push(serde_json::json!({
            "case": format!("validate-{name}"),
            "code": error_code(valid),
        }));
        let wrong = document.validate_for_commit("docs/file one.md", &token(b"other"));
        fixtures.push(serde_json::json!({
            "case": format!("validate-wrong-token-{name}"),
            "code": error_code(wrong),
        }));
    }

    // Comment, reply, preview and real review over the same base document.
    let base = ByteDocument::from_bytes(b"Hello world\nSecond line\n".to_vec()).expect("load");
    tick();
    let commented = base
        .prepare(
            &base.content_token(),
            DocumentOperation::AddComment(&AddCommentRequest {
                actor: "alice".to_owned(),
                start: 6,
                end: 11,
                text: "first\nnew <tag> & more".to_owned(),
            }),
        )
        .expect("comment");
    let discussion_id = commented.document.view("doc.md").discussions[0].id.clone();
    let event_id = commented.document.view("doc.md").discussions[0].events[0]
        .id
        .clone();
    fixtures.push(serde_json::json!({
        "case": "add-comment",
        "bytes": commented.document.as_bytes(),
        "preview": commented.preview,
        "view": commented.document.view("doc.md"),
    }));

    tick();
    let reply = commented
        .document
        .prepare(
            &commented.document.content_token(),
            DocumentOperation::Reply(&ReplyRequest {
                actor: "bob".to_owned(),
                discussion_id: discussion_id.clone(),
                body: "agreed ✓".to_owned(),
            }),
        )
        .expect("reply");
    fixtures.push(serde_json::json!({
        "case": "reply",
        "bytes": reply.document.as_bytes(),
        "view": reply.document.view("doc.md"),
    }));

    tick();
    let preview = reply
        .document
        .prepare(
            &reply.document.content_token(),
            DocumentOperation::Review(&ReviewRequest {
                actor: "carol".to_owned(),
                steps: vec![ReviewStep::React {
                    discussion_id: discussion_id.clone(),
                    event_id: event_id.clone(),
                    value: "👍".to_owned(),
                }],
                preview: true,
            }),
        )
        .expect("preview");
    fixtures.push(serde_json::json!({
        "case": "review-preview",
        "bytes": preview.document.as_bytes(),
        "preview": preview.preview,
    }));

    tick();
    let applied = reply
        .document
        .prepare(
            &reply.document.content_token(),
            DocumentOperation::Review(&ReviewRequest {
                actor: "carol".to_owned(),
                steps: vec![ReviewStep::React {
                    discussion_id,
                    event_id,
                    value: "👍".to_owned(),
                }],
                preview: false,
            }),
        )
        .expect("review");
    fixtures.push(serde_json::json!({
        "case": "review-apply",
        "bytes": applied.document.as_bytes(),
        "preview": applied.preview,
        "view": applied.document.view("doc.md"),
    }));

    // Direct edits including one refusal and one invalid-span refusal.
    tick();
    let edit = applied
        .document
        .prepare(
            &applied.document.content_token(),
            DocumentOperation::DesktopDirectEdit(&DirectEditRequest {
                edits: vec![teff_service::BodyEdit {
                    start: 0,
                    end: 0,
                    replacement: "Ünïcödé ".as_bytes().to_vec(),
                }],
            }),
        )
        .expect("edit");
    fixtures.push(serde_json::json!({
        "case": "desktop-edit",
        "bytes": edit.document.as_bytes(),
        "view": edit.document.view("doc.md"),
    }));
    let refused = applied.document.prepare(
        &token(b"wrong"),
        DocumentOperation::DesktopDirectEdit(&DirectEditRequest {
            edits: vec![teff_service::BodyEdit {
                start: 0,
                end: 0,
                replacement: b"x".to_vec(),
            }],
        }),
    );
    fixtures.push(serde_json::json!({
        "case": "desktop-edit-stale",
        "code": error_code(refused),
    }));

    // Recovery: restore with pinned bytes plus two refusals.
    let restored = edit.document.recover(
        &edit.document.content_token(),
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "restore".to_owned(),
            mode: RecoveryMode::RestoreFromCommit {
                commit: "deadbeef".to_owned(),
            },
        },
        Some(plain.clone()),
    );
    let restore_view = restored
        .as_ref()
        .ok()
        .map(|r| (r.document.as_bytes().to_vec(), r.receipt.clone()));
    fixtures.push(serde_json::json!({
        "case": "recover-restore",
        "code": if restored.is_ok() { "ok" } else { "error" },
        "bytes": restore_view.as_ref().map(|(bytes, _)| bytes.clone()),
        "receipt": restore_view.map(|(_, receipt)| receipt),
    }));
    let missing = edit.document.recover(
        &edit.document.content_token(),
        &RecoveryRequest {
            actor: "alice".to_owned(),
            reason: "restore".to_owned(),
            mode: RecoveryMode::RestoreFromCommit {
                commit: "deadbeef".to_owned(),
            },
        },
        None,
    );
    fixtures.push(serde_json::json!({
        "case": "recover-missing-restore",
        "code": error_code(missing),
    }));
    let blank = edit.document.recover(
        &edit.document.content_token(),
        &RecoveryRequest {
            actor: " ".to_owned(),
            reason: "restore".to_owned(),
            mode: RecoveryMode::AcceptCurrentBytes {
                discussion_id: "d".to_owned(),
            },
        },
        None,
    );
    fixtures.push(serde_json::json!({
        "case": "recover-blank-actor",
        "code": error_code(blank),
    }));

    // Semantic merge: clean, conflicting, plan resolution, plan refusal.
    let ours = "# Title\n\nOurs paragraph rewritten differently.\n"
        .as_bytes()
        .to_vec();
    let theirs = "# Title\n\nTheir paragraph reworded entirely.\n"
        .as_bytes()
        .to_vec();
    let clean = ByteDocument::semantic_merge("doc.md", &plain, &ours, &plain).expect("clean");
    fixtures.push(serde_json::json!({
        "case": "merge-clean",
        "view": clean,
    }));
    let conflicted =
        ByteDocument::semantic_merge("doc.md", &plain, &ours, &theirs).expect("conflicts");
    fixtures.push(serde_json::json!({
        "case": "merge-conflict",
        "view": conflicted,
    }));
    let report = conflicted.conflict_report.clone().expect("report");
    let mut plan = SemanticConflictPlan::default();
    for index in 0..report.body.len() {
        plan.body.push(teff_service::BodyConflictResolution {
            index,
            choice: teff_service::MergeBodyChoice::Ours,
        });
    }
    for conflict in &report.definitions {
        plan.discussions
            .push(teff_service::DiscussionConflictResolution {
                discussion_id: conflict.discussion_id.clone(),
                choice: teff_service::MergeDiscussionChoice::Ours,
            });
    }
    let resolved =
        ByteDocument::resolve_semantic_conflicts("doc.md", &plain, &ours, &theirs, &plan)
            .expect("resolve");
    fixtures.push(serde_json::json!({
        "case": "resolve-plan",
        "bytes": resolved.as_bytes(),
    }));
    let refusal = ByteDocument::resolve_semantic_conflicts(
        "doc.md",
        &plain,
        &ours,
        &theirs,
        &SemanticConflictPlan::default(),
    );
    fixtures.push(serde_json::json!({
        "case": "resolve-empty-plan",
        "code": error_code(refusal),
    }));

    for fixture in fixtures.iter_mut() {
        stabilize(fixture);
    }
    let dump = serde_json::to_string_pretty(&fixtures).expect("serialize");
    // Ids and content digests embed per-run UUIDs; digests over them vary even
    // when documents agree, so both dumps replace 40-hex digests too.
    let dump = uuid_stable(&dump);
    let dump = replace_hex40_runs(&dump);
    std::fs::write(PathBuf::from(out), dump).expect("write dump");
}
