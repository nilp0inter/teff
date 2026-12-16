use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};
use tempfile::TempDir;

fn send(stdin: &mut ChildStdin, message: Value) {
    writeln!(stdin, "{message}").expect("write message");
    stdin.flush().expect("flush message");
}

fn read_response(reader: &mut BufReader<ChildStdout>, id: u64) -> Value {
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line).expect("read response line");
        assert!(read > 0, "server closed stdout before response id {id}");
        let value: Value = serde_json::from_str(&line).expect("valid JSON-RPC line");
        if value.get("id").and_then(Value::as_u64) == Some(id) {
            return value;
        }
    }
}

#[test]
fn stdio_server_lists_tools_and_opens_a_document() {
    let dir = TempDir::new().expect("tempdir");
    let path = dir.path().join("stdio.md");
    fs::write(&path, "Hello stdio\n").expect("write document");

    let mut child = Command::new(env!("CARGO_BIN_EXE_teff-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn teff-mcp");
    let mut stdin = child.stdin.take().expect("child stdin");
    let mut stdout = BufReader::new(child.stdout.take().expect("child stdout"));

    send(
        &mut stdin,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "teff-mcp-test", "version": "0.1.0" }
            }
        }),
    );
    let initialized = read_response(&mut stdout, 1);
    assert!(
        initialized.get("error").is_none(),
        "initialize failed: {initialized}"
    );
    assert!(
        initialized["result"]["capabilities"]["tools"].is_object(),
        "tools capability missing: {initialized}"
    );

    send(
        &mut stdin,
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    );
    send(
        &mut stdin,
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }),
    );
    let listed = read_response(&mut stdout, 2);
    let names = listed["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect::<Vec<_>>();
    assert!(names.contains(&"check"));
    assert!(names.contains(&"open"));
    assert!(names.contains(&"add_comment"));
    assert!(names.contains(&"recover_document"));
    assert!(names.contains(&"git_commit_signed"));
    assert!(names.contains(&"semantic_merge"));
    assert!(names.contains(&"resolve_semantic_conflicts"));
    let add_comment = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "add_comment")
        .expect("add_comment tool");
    let required = add_comment["inputSchema"]["required"]
        .as_array()
        .expect("required fields");
    assert!(required.iter().any(|field| field == "content_token"));
    assert!(required.iter().any(|field| field == "actor"));

    send(
        &mut stdin,
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "open",
                "arguments": { "path": path.to_str().expect("utf-8 path") }
            }
        }),
    );
    let called = read_response(&mut stdout, 3);
    assert_eq!(called["result"]["isError"], false, "{called}");
    assert_eq!(
        called["result"]["structuredContent"]["body"],
        "Hello stdio\n"
    );
    assert_eq!(
        called["result"]["structuredContent"]["valid"], true,
        "{called}"
    );

    send(
        &mut stdin,
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "open",
                "arguments": { "path": "relative.md" }
            }
        }),
    );
    let rejected = read_response(&mut stdout, 4);
    assert_eq!(rejected["result"]["isError"], true, "{rejected}");
    assert_eq!(
        rejected["result"]["structuredContent"]["error"]["code"],
        "invalid_input"
    );

    drop(stdin);
    let output = child.wait_with_output().expect("wait for teff-mcp");
    assert!(
        output.status.success(),
        "server exited unsuccessfully: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
