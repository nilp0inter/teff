//! Opt-in real-UI A25 scenario runner.
//!
//! Drives the actual Tauri/WebKitGTK desktop window through `WebKitWebDriver`
//! (no desktop command wrappers, no human interaction), pairs every
//! rendered-UI action with the corresponding MCP tool on an identical Git repo
//! copy, commits after each stage, and compares normalized domain state.
//!
//! Opt in with `TEFF_A25_UI=1`. Requires:
//! - a built desktop binary: `cargo build -p teff-desktop`
//! - `WebKitWebDriver` on `PATH` (provided by webkitgtk in the Nix devshell)
//! - a graphical session (Wayland with X11 backend or X11)
//! - UI dependencies installed (`pnpm install` in `crates/teff-desktop/ui`),
//!   and port 1420 free or already serving the Vite dev server
//!
//! Run:
//! `TEFF_A25_UI=1 cargo test -p teff-scenarios --test a25_ui -- --nocapture`

mod common;

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::compare::{IdComparison, assert_domain_pair, comment_comparison};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use serde_json::{Value, json};
use teff_mcp::{
    AddCommentParams, ApplyAcceptedParams, BodyEditParam, CommitDocumentParam, DecideParams,
    DecisionParam, DirectEditParams, DocumentParams, GitCommitParams, ReplyParams, ResolveParams,
    TeffMcpServer,
};
use teff_service::{DocumentView, TeffService};
use tempfile::{TempDir, tempdir};

const A1: &str = "0190a5e0-0000-7000-8000-0000000000a1";
const A1_VERSION: &str = "0190a5e0-0000-7000-8000-0000000000f1";
const SHIFT: &str = "\u{e008}";
const CTRL: &str = "\u{e009}";
const ALT: &str = "\u{e00a}";
const HOME: &str = "\u{e011}";
const END: &str = "\u{e010}";
const ARROW_RIGHT: &str = "\u{e014}";
const ENTER: &str = "\u{e007}";

fn http_request(port: u16, method: &str, path: &str, body: Option<&Value>) -> Value {
    let payload = body.map(|body| serde_json::to_vec(body).expect("serialize JSON"));
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect WebDriver");
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .expect("set read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(30)))
        .expect("set write timeout");
    let mut request = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
    if let Some(payload) = &payload {
        request.push_str("Content-Type: application/json\r\n");
        request.push_str(&format!("Content-Length: {}\r\n", payload.len()));
    }
    request.push_str("Connection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).expect("write request");
    if let Some(payload) = &payload {
        stream.write_all(payload).expect("write payload");
    }
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read response");
    let text = String::from_utf8_lossy(&raw);
    let (head, body_text) = text.split_once("\r\n\r\n").unwrap_or((text.as_ref(), ""));
    let content_length = head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            value.trim().parse::<usize>().ok()
        } else {
            None
        }
    });
    let json_text = match content_length {
        Some(length) if length <= body_text.len() => &body_text[..length],
        _ => body_text,
    };
    serde_json::from_str(json_text)
        .unwrap_or_else(|error| panic!("invalid WebDriver JSON ({error}): {text}"))
}

fn port_open(port: u16) -> bool {
    let address: SocketAddr = format!("127.0.0.1:{port}").parse().expect("socket address");
    TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_ok()
}

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().expect("local addr").port()
}

fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

fn sleep_millis(millis: u64) {
    std::thread::sleep(Duration::from_millis(millis));
}

struct Ui {
    port: u16,
    session: String,
    driver: Child,
    vite: Option<Child>,
    _data_home: TempDir,
    _neutral: TempDir,
}

impl Drop for Ui {
    fn drop(&mut self) {
        let _ = http_request(
            self.port,
            "DELETE",
            &format!("/session/{}", self.session),
            None,
        );
        let _ = self.driver.kill();
        let _ = self.driver.wait();
        if let Some(vite) = self.vite.as_mut() {
            let _ = vite.kill();
            let _ = vite.wait();
        }
    }
}

impl Ui {
    fn launch(workspace_root: &Path) -> Self {
        let app = workspace_root.join("target/debug/teff-desktop");
        assert!(
            app.is_file(),
            "desktop binary missing at {}; run `cargo build -p teff-desktop` first",
            app.display()
        );
        let webdriver = std::env::var_os("TEFF_WEBKIT_WEBDRIVER")
            .map(PathBuf::from)
            .or_else(|| on_path("WebKitWebDriver"))
            .expect("WebKitWebDriver not found; use the Nix devshell or set TEFF_WEBKIT_WEBDRIVER");

        let mut vite = None;
        if !port_open(1420) {
            let ui_dir = workspace_root.join("crates/teff-desktop/ui");
            let vite_bin = ui_dir.join("node_modules/.bin/vite");
            assert!(
                vite_bin.is_file(),
                "Vite binary missing at {}; run `pnpm install` in the UI directory",
                vite_bin.display()
            );
            let child = Command::new(&vite_bin)
                .args(["--host", "127.0.0.1"])
                .current_dir(&ui_dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("spawn Vite dev server");
            vite = Some(child);
            let start = Instant::now();
            while !port_open(1420) {
                assert!(
                    start.elapsed() < Duration::from_secs(30),
                    "Vite dev server did not start on 127.0.0.1:1420"
                );
                sleep_millis(150);
            }
        }

        let neutral = tempdir().expect("neutral cwd tempdir");
        let data_home = tempdir().expect("fresh XDG_DATA_HOME tempdir");
        let port = free_port();
        let driver = Command::new(&webdriver)
            .arg(format!("--port={port}"))
            .current_dir(neutral.path())
            .env("XDG_DATA_HOME", data_home.path())
            .env("TAURI_WEBVIEW_AUTOMATION", "true")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn WebKitWebDriver");
        let start = Instant::now();
        while !port_open(port) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "WebKitWebDriver did not start on port {port}"
            );
            sleep_millis(100);
        }
        let response = http_request(
            port,
            "POST",
            "/session",
            Some(&json!({
                "capabilities": {"alwaysMatch": {"webkitgtk:browserOptions": {
                    "binary": app.to_str().expect("UTF-8 app path"),
                    "args": []
                }}}
            })),
        );
        let session = response["value"]["sessionId"]
            .as_str()
            .unwrap_or_else(|| panic!("WebDriver session failed: {response}"))
            .to_owned();
        let ui = Self {
            port,
            session,
            driver,
            vite,
            _data_home: data_home,
            _neutral: neutral,
        };
        ui.wait_js(
            "desktop app UI",
            r#"return !!document.querySelector('button[aria-label="Settings"]')"#,
        );
        ui
    }

    fn post(&self, path: &str, body: Value) -> Value {
        let response = http_request(
            self.port,
            "POST",
            &format!("/session/{}{path}", self.session),
            Some(&body),
        );
        if response["value"].get("error").is_some() {
            panic!("WebDriver call {path} failed: {response}");
        }
        response
    }

    fn js(&self, script: &str) -> Value {
        self.post("/execute/sync", json!({"script": script, "args": []}))["value"].clone()
    }

    fn find(&self, using: &str, selector: &str) -> Option<String> {
        let response = self.post("/elements", json!({"using": using, "value": selector}));
        let first = response["value"].as_array()?.first()?;
        first
            .as_object()?
            .values()
            .next()?
            .as_str()
            .map(str::to_owned)
    }

    fn wait<T>(&self, what: &str, mut probe: impl FnMut() -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            if let Some(value) = probe() {
                return value;
            }
            if start.elapsed() > Duration::from_secs(25) {
                let text = self.js("return document.body.innerText.slice(0, 800)");
                panic!("timed out waiting for {what}; page text: {text}");
            }
            sleep_millis(150);
        }
    }

    fn wait_find(&self, what: &str, using: &str, selector: &str) -> String {
        self.wait(what, || self.find(using, selector))
    }

    fn wait_js(&self, what: &str, script: &str) -> Value {
        self.wait(what, || {
            let value = self.js(script);
            if value.is_null() || value == Value::Bool(false) {
                None
            } else {
                Some(value)
            }
        })
    }

    fn click_what(&self, what: &str, element: &str) {
        let path = format!("/element/{element}/click");
        let response = http_request(
            self.port,
            "POST",
            &format!("/session/{}{path}", self.session),
            Some(&json!({})),
        );
        if response["value"].get("error").is_some() {
            let text = self.js("return document.body.innerText.slice(0, 500)");
            panic!("click failed for {what}: {response}; page text: {text}");
        }
    }

    fn clear(&self, element: &str) {
        self.post(&format!("/element/{element}/clear"), json!({}));
    }

    fn send_keys(&self, element: &str, text: &str) {
        let chars: Vec<String> = text
            .chars()
            .map(|character| character.to_string())
            .collect();
        self.post(
            &format!("/element/{element}/value"),
            json!({"text": text, "value": chars}),
        );
    }

    fn set_identity(&self, name: &str) {
        let button = self.wait_find(
            "settings button",
            "css selector",
            r#"button[aria-label="Settings"]"#,
        );
        self.click_what("settings button", &button);
        self.wait_js(
            "settings modal",
            r#"return !!document.querySelector('[aria-label="Workspace and identity settings"]')"#,
        );
        let input = self.wait_find(
            "identity input",
            "css selector",
            r#"input[placeholder="Your display name"]"#,
        );
        self.clear(&input);
        self.send_keys(&input, name);
        sleep_millis(150);
        let save = self.wait_find(
            "save identity",
            "xpath",
            r#"//*[@aria-label="Workspace and identity settings"]//button[normalize-space(.)="Save"]"#,
        );
        self.click_what("save identity", &save);
        sleep_millis(300);
        let close = self.wait_find(
            "close settings",
            "xpath",
            r#"//*[@aria-label="Workspace and identity settings"]//button[@aria-label="Close"]"#,
        );
        self.click_what("close settings", &close);
        self.wait_js(
            "settings modal closed",
            r#"return !document.querySelector('[aria-label="Workspace and identity settings"]')"#,
        );
    }

    fn open_folder(&self, repo: &Path) {
        let button = self.wait_find(
            "settings button",
            "css selector",
            r#"button[aria-label="Settings"]"#,
        );
        self.click_what("settings button", &button);
        self.wait_js(
            "settings modal",
            r#"return !!document.querySelector('[aria-label="Workspace and identity settings"]')"#,
        );
        let input = self.wait_find(
            "folder path input",
            "css selector",
            r#"input[placeholder="/path/to/project-repo"]"#,
        );
        self.clear(&input);
        self.send_keys(&input, repo.to_str().expect("UTF-8 repo path"));
        sleep_millis(200);
        let open = self.wait_find(
            "open folder button",
            "xpath",
            r#"//*[@aria-label="Workspace and identity settings"]//button[normalize-space(.)="Open folder"]"#,
        );
        self.click_what("open folder button", &open);
        self.wait_js(
            "workspace opened",
            r#"return document.body.innerText.includes("doc.md") && !document.querySelector('[aria-label="Workspace and identity settings"]')"#,
        );
        if let Some(file) = self.find(
            "xpath",
            r#"//aside//button[contains(normalize-space(.), "doc.md")]"#,
        ) {
            self.click_what("doc.md file entry", &file);
        }
        self.wait_js(
            "document editor",
            r#"return !!document.querySelector("div.ProseMirror.teff-editor")"#,
        );
    }

    fn save_snapshot(&self, repo: &Path, message: &str) -> String {
        let before = git_head(repo);
        let sync = self.wait_find("sync button", "css selector", ".sync-btn");
        self.click_what("sync button", &sync);
        let input = self.wait_find(
            "commit message input",
            "css selector",
            r#"section[aria-label="Git sync and signed snapshots"] input[placeholder^="Summary of changes"]"#,
        );
        self.clear(&input);
        self.send_keys(&input, message);
        sleep_millis(200);
        let save = self.wait_find(
            "save snapshot button",
            "xpath",
            r#"//section[@aria-label="Git sync and signed snapshots"]//button[.//span[normalize-space(.)="Save Snapshot"]]"#,
        );
        self.click_what("save snapshot button", &save);
        let start = Instant::now();
        loop {
            if let Some(head) = git_head(repo)
                && Some(&head) != before.as_ref()
            {
                sleep_millis(200);
                let close = self.wait_find(
                    "close sync popover",
                    "xpath",
                    r#"//section[@aria-label="Git sync and signed snapshots"]//button[@title="Close"]"#,
                );
                self.click_what("close sync popover", &close);
                self.wait_js(
                    "sync popover closed",
                    r#"return !document.querySelector('section[aria-label="Git sync and signed snapshots"]')"#,
                );
                return head;
            }
            if start.elapsed() > Duration::from_secs(25) {
                let text = self.js("return document.body.innerText.slice(0, 800)");
                panic!("Save Snapshot did not create a commit; page text: {text}");
            }
            sleep_millis(200);
        }
    }
}

fn git_head(repo: &Path) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "--verify", "HEAD"])
        .output()
        .expect("run git rev-parse");
    if output.status.success() {
        Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        None
    }
}

fn assert_committed_cleanly(repo: &Path, expected_head: &str) {
    assert_eq!(git_head(repo).as_deref(), Some(expected_head));
    let verify = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["verify-commit", "HEAD"])
        .output()
        .expect("run git verify-commit");
    assert!(
        verify.status.success(),
        "commit signature rejected: {}",
        String::from_utf8_lossy(&verify.stderr)
    );
    let status = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["status", "--porcelain"])
        .output()
        .expect("run git status");
    assert!(status.status.success());
    assert!(
        String::from_utf8_lossy(&status.stdout).trim().is_empty(),
        "worktree not clean after commit: {}",
        String::from_utf8_lossy(&status.stdout)
    );
}

fn mcp_document(result: CallToolResult) -> DocumentView {
    assert!(
        result.is_error != Some(true),
        "MCP call refused: {:?}",
        result.structured_content
    );
    serde_json::from_value(result.structured_content.expect("structured MCP content"))
        .expect("document view")
}

fn mcp_commit(
    server: &TeffMcpServer,
    repo: &Path,
    expected_head: Option<String>,
    token: &str,
    message: &str,
) -> String {
    let result = server.git_commit_signed(Parameters(GitCommitParams {
        repo_path: repo.to_str().expect("UTF-8 repo path").to_owned(),
        expected_head,
        message: message.to_owned(),
        documents: vec![CommitDocumentParam {
            path: "docs/doc.md".to_owned(),
            content_token: token.to_owned(),
        }],
    }));
    assert!(
        result.is_error != Some(true),
        "MCP commit refused: {:?}",
        result.structured_content
    );
    result
        .structured_content
        .expect("structured commit content")["commit"]
        .as_str()
        .expect("commit SHA")
        .to_owned()
}

fn view(path: &Path) -> DocumentView {
    TeffService::open_document(path).expect("open document view")
}

/// Registers aliases for per-channel generated event IDs so references such as
/// `seen_replies` compare equal across the UI and MCP copies.
fn alias_dynamic_event_ids(
    comparison: &mut IdComparison,
    mcp: &DocumentView,
    desktop: &DocumentView,
) {
    for mcp_discussion in &mcp.discussions {
        let desktop_discussion = desktop.discussions.iter().find(|candidate| {
            candidate.id == mcp_discussion.id
                || comparison
                    .aliases
                    .get(&candidate.id)
                    .is_some_and(|id| id == &mcp_discussion.id)
        });
        let Some(desktop_discussion) = desktop_discussion else {
            continue;
        };
        for mcp_event in &mcp_discussion.events {
            if let Some(desktop_event) = desktop_discussion.events.iter().find(|candidate| {
                candidate.id != mcp_event.id
                    && candidate.kind == mcp_event.kind
                    && candidate.actor == mcp_event.actor
                    && candidate.text == mcp_event.text
                    && candidate.decision == mcp_event.decision
            }) {
                comparison
                    .aliases
                    .insert(desktop_event.id.clone(), mcp_event.id.clone());
            }
        }
    }
}

fn write_repo_doc_bytes(repo: &Path, bytes: &[u8]) -> PathBuf {
    let path = repo.join("docs/doc.md");
    fs::create_dir_all(path.parent().expect("document parent")).expect("create docs dir");
    fs::write(&path, bytes).expect("write repo fixture");
    path
}

fn write_repo_doc(repo: &Path) -> PathBuf {
    write_repo_doc_bytes(repo, common::VALID)
}

#[test]
fn a25_real_ui_paired_comment_reply_accept_apply_matches_mcp() {
    if std::env::var("TEFF_A25_UI").ok().as_deref() != Some("1") {
        eprintln!(
            "skipping real-UI A25 test; set TEFF_A25_UI=1 and follow crates/teff-scenarios/README.md"
        );
        return;
    }
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf();

    let ui_temp = tempdir().expect("UI tempdir");
    let (ui_repo, _ui_key, _ui_allowed) = common::init_signed_repo(&ui_temp, "ui-repo");
    let ui_doc = write_repo_doc(&ui_repo);

    let mcp_temp = tempdir().expect("MCP tempdir");
    let (mcp_repo, _mcp_key, _mcp_allowed) = common::init_signed_repo(&mcp_temp, "mcp-repo");
    let mcp_doc = write_repo_doc(&mcp_repo);
    let mcp_path = mcp_doc.to_str().expect("UTF-8 MCP path").to_owned();

    let server = TeffMcpServer::new();
    let mcp_initial = mcp_document(server.open(Parameters(DocumentParams {
        path: mcp_path.clone(),
    })));

    let ui = Ui::launch(&workspace_root);
    ui.open_folder(&ui_repo);

    // Stage 1: paired comment on body bytes [0, 1) by `paired-author`.
    ui.set_identity("paired-author");
    let editor = ui.wait_find("editor", "css selector", "div.ProseMirror.teff-editor");
    ui.click_what("editor", &editor);
    sleep_millis(150);
    ui.send_keys(&editor, &format!("{CTRL}{HOME}"));
    sleep_millis(100);
    ui.send_keys(&editor, &format!("{SHIFT}{ARROW_RIGHT}"));
    ui.wait_js(
        "first-character selection",
        r#"return window.getSelection().toString() === "F""#,
    );
    ui.send_keys(&editor, &format!("{CTRL}{ALT}m"));
    let comment_box = ui.wait_find(
        "new comment composer",
        "css selector",
        r#"textarea[aria-label="New comment"]"#,
    );
    sleep_millis(300);
    ui.send_keys(&comment_box, "Paired comment");
    sleep_millis(150);
    ui.send_keys(&comment_box, &format!("{CTRL}{ENTER}"));
    ui.wait_js(
        "comment rendered",
        r#"return document.body.innerText.includes("Paired comment") && document.body.innerText.includes("paired-author")"#,
    );
    let mcp_comment = mcp_document(server.add_comment(Parameters(AddCommentParams {
        path: mcp_path.clone(),
        content_token: mcp_initial.content_token.as_str().to_owned(),
        actor: "paired-author".to_owned(),
        start: 0,
        end: 1,
        text: "Paired comment".to_owned(),
    })));
    let ui_comment = view(&ui_doc);
    let mut comparison = comment_comparison(&mcp_initial, &mcp_comment, &ui_comment);
    assert_domain_pair(&mcp_comment, &ui_comment, &comparison);

    const MESSAGE: &str = "paired channel commit";
    let ui_head = ui.save_snapshot(&ui_repo, MESSAGE);
    assert_committed_cleanly(&ui_repo, &ui_head);
    let mcp_head = mcp_commit(
        &server,
        &mcp_repo,
        None,
        mcp_comment.content_token.as_str(),
        MESSAGE,
    );
    assert_committed_cleanly(&mcp_repo, &mcp_head);

    // Stage 2: paired reply on the A1 proposal thread by `paired-replier`.
    ui.set_identity("paired-replier");
    let card_author = ui.wait_find(
        "A1 card",
        "css selector",
        r#"[data-card-discussion-id="0190a5e0-0000-7000-8000-0000000000a1"] .author-name"#,
    );
    ui.click_what("A1 card header", &card_author);
    let reply_box = ui.wait_find(
        "reply box",
        "css selector",
        r#"[data-card-discussion-id="0190a5e0-0000-7000-8000-0000000000a1"] textarea[aria-label="Reply"]"#,
    );
    // Let the margin reflow before WebDriver focuses the freshly mounted field.
    sleep_millis(400);
    ui.send_keys(&reply_box, "Paired reply");
    sleep_millis(200);
    let reply_text = ui.js(
        r#"const t = document.querySelector('[data-card-discussion-id="0190a5e0-0000-7000-8000-0000000000a1"] textarea[aria-label="Reply"]'); return t ? t.value : null"#,
    );
    assert_eq!(
        reply_text, "Paired reply",
        "reply text did not reach the reply field"
    );
    ui.send_keys(&reply_box, &format!("{CTRL}{ENTER}"));
    ui.wait_js(
        "reply rendered",
        r#"return document.querySelector('[data-card-discussion-id="0190a5e0-0000-7000-8000-0000000000a1"]').innerText.includes("Paired reply")"#,
    );
    let mcp_reply = mcp_document(server.reply(Parameters(ReplyParams {
        path: mcp_path.clone(),
        content_token: mcp_comment.content_token.as_str().to_owned(),
        actor: "paired-replier".to_owned(),
        discussion_id: A1.to_owned(),
        body: "Paired reply".to_owned(),
    })));
    comparison.dynamic_roots.insert(A1.to_owned());
    let ui_reply = view(&ui_doc);
    alias_dynamic_event_ids(&mut comparison, &mcp_reply, &ui_reply);
    assert_domain_pair(&mcp_reply, &ui_reply, &comparison);

    let ui_head = ui.save_snapshot(&ui_repo, MESSAGE);
    assert_committed_cleanly(&ui_repo, &ui_head);
    let mcp_head = mcp_commit(
        &server,
        &mcp_repo,
        Some(mcp_head),
        mcp_reply.content_token.as_str(),
        MESSAGE,
    );
    assert_committed_cleanly(&mcp_repo, &mcp_head);

    // Stage 3: accept the A1 proposal by `paired-decider`. The desktop Accept
    // button performs the review-accept step (decide + apply + auto-resolve) in
    // one action; the MCP side mirrors that with decide + apply + resolve.
    ui.set_identity("paired-decider");
    let card_author = ui.wait_find(
        "A1 card",
        "css selector",
        r#"[data-card-discussion-id="0190a5e0-0000-7000-8000-0000000000a1"] .author-name"#,
    );
    ui.click_what("A1 card header", &card_author);
    sleep_millis(300);
    let accept = ui.wait_find(
        "accept button",
        "xpath",
        r#"//*[@data-card-discussion-id="0190a5e0-0000-7000-8000-0000000000a1"]//button[normalize-space(.)="Accept"]"#,
    );
    ui.click_what("accept button", &accept);
    ui.wait_js(
        "accepted and applied body",
        r#"return document.querySelector("div.ProseMirror.teff-editor").innerText.includes("Keep Café wording")"#,
    );
    let mcp_accept = mcp_document(server.decide(Parameters(DecideParams {
        path: mcp_path.clone(),
        content_token: mcp_reply.content_token.as_str().to_owned(),
        actor: "paired-decider".to_owned(),
        discussion_id: A1.to_owned(),
        version_id: A1_VERSION.to_owned(),
        decision: DecisionParam::Accept,
        seen_versions: Some(Vec::new()),
    })));
    let mcp_apply = mcp_document(server.apply_accepted(Parameters(ApplyAcceptedParams {
        path: mcp_path.clone(),
        content_token: mcp_accept.content_token.as_str().to_owned(),
        discussion_id: A1.to_owned(),
    })));
    let mcp_resolved = mcp_document(server.resolve(Parameters(ResolveParams {
        path: mcp_path,
        content_token: mcp_apply.content_token.as_str().to_owned(),
        actor: "paired-decider".to_owned(),
        discussion_id: A1.to_owned(),
    })));
    let ui_accept = view(&ui_doc);
    alias_dynamic_event_ids(&mut comparison, &mcp_resolved, &ui_accept);
    assert_domain_pair(&mcp_resolved, &ui_accept, &comparison);

    let ui_head = ui.save_snapshot(&ui_repo, MESSAGE);
    assert_committed_cleanly(&ui_repo, &ui_head);
    let mcp_head = mcp_commit(
        &server,
        &mcp_repo,
        Some(mcp_head),
        mcp_resolved.content_token.as_str(),
        MESSAGE,
    );
    assert_committed_cleanly(&mcp_repo, &mcp_head);
}

fn skip_unless_real_ui(test: &str) -> bool {
    if std::env::var("TEFF_A25_UI").ok().as_deref() != Some("1") {
        eprintln!(
            "skipping real-UI {test}; set TEFF_A25_UI=1 and follow crates/teff-scenarios/README.md"
        );
        return true;
    }
    false
}

#[test]
fn a25_real_ui_corrupt_target_refusal_matches_mcp() {
    if skip_unless_real_ui("corrupt-target test") {
        return;
    }
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf();

    let ui_temp = tempdir().expect("UI tempdir");
    let (ui_repo, _ui_key, _ui_allowed) = common::init_signed_repo(&ui_temp, "ui-corrupt");
    let ui_doc = write_repo_doc_bytes(&ui_repo, common::ROOT_MISMATCH);

    let mcp_temp = tempdir().expect("MCP tempdir");
    let (mcp_repo, _mcp_key, _mcp_allowed) = common::init_signed_repo(&mcp_temp, "mcp-corrupt");
    let mcp_doc = write_repo_doc_bytes(&mcp_repo, common::ROOT_MISMATCH);
    let mcp_path = mcp_doc.to_str().expect("UTF-8 MCP path").to_owned();

    let server = TeffMcpServer::new();
    let mcp_open = mcp_document(server.open(Parameters(DocumentParams {
        path: mcp_path.clone(),
    })));
    assert!(!mcp_open.valid, "root-mismatch fixture must be invalid");

    let ui = Ui::launch(&workspace_root);
    ui.open_folder(&ui_repo);
    ui.wait_js(
        "corrupt document banner",
        r#"return document.body.innerText.includes("Some comments could not be read. Repair the file before you sync.")"#,
    );

    let ui_before = fs::read(&ui_doc).expect("read UI fixture");
    let mcp_before = fs::read(&mcp_doc).expect("read MCP fixture");

    // UI: a commit through Save Snapshot must be refused and change nothing.
    let sync = ui.wait_find("sync button", "css selector", ".sync-btn");
    ui.click_what("sync button", &sync);
    let input = ui.wait_find(
        "commit message input",
        "css selector",
        r#"section[aria-label="Git sync and signed snapshots"] input[placeholder^="Summary of changes"]"#,
    );
    ui.clear(&input);
    ui.send_keys(&input, "corrupt commit must fail");
    sleep_millis(200);
    let save = ui.wait_find(
        "save snapshot button",
        "xpath",
        r#"//section[@aria-label="Git sync and signed snapshots"]//button[.//span[normalize-space(.)="Save Snapshot"]]"#,
    );
    ui.click_what("save snapshot button", &save);
    ui.wait_js(
        "commit refusal toast",
        r#"return !!document.querySelector(".toast-error")"#,
    );
    assert_eq!(git_head(&ui_repo), None, "corrupt document must not commit");
    assert_eq!(
        fs::read(&ui_doc).expect("read UI fixture"),
        ui_before,
        "refused UI commit must leave bytes unchanged"
    );
    let close = ui.wait_find(
        "close sync popover",
        "xpath",
        r#"//section[@aria-label="Git sync and signed snapshots"]//button[@title="Close"]"#,
    );
    ui.click_what("close sync popover", &close);

    // MCP: reply and commit must be refused with typed codes and no mutation.
    let mcp_reply = server.reply(Parameters(ReplyParams {
        path: mcp_path.clone(),
        content_token: mcp_open.content_token.as_str().to_owned(),
        actor: "paired-replier".to_owned(),
        discussion_id: mcp_open.discussions[0].id.clone(),
        body: "must be refused".to_owned(),
    }));
    assert_eq!(mcp_reply.is_error, Some(true), "corrupt reply must refuse");
    let reply_error = mcp_reply.structured_content.expect("MCP error content");
    assert_eq!(reply_error["error"]["code"], "domain_refusal");
    let mcp_commit = server.git_commit_signed(Parameters(GitCommitParams {
        repo_path: mcp_repo.to_str().expect("UTF-8 MCP repo").to_owned(),
        expected_head: None,
        message: "corrupt commit must fail".to_owned(),
        documents: vec![CommitDocumentParam {
            path: "docs/doc.md".to_owned(),
            content_token: mcp_open.content_token.as_str().to_owned(),
        }],
    }));
    assert_eq!(
        mcp_commit.is_error,
        Some(true),
        "corrupt commit must refuse"
    );
    let commit_error = mcp_commit.structured_content.expect("MCP error content");
    assert_eq!(commit_error["error"]["code"], "validation_error");
    assert_eq!(
        git_head(&mcp_repo),
        None,
        "corrupt MCP document must not commit"
    );
    assert_eq!(
        fs::read(&mcp_doc).expect("read MCP fixture"),
        mcp_before,
        "refused MCP mutations must leave bytes unchanged"
    );
}

#[test]
fn a25_real_ui_direct_edit_anchor_matches_documented_exception() {
    if skip_unless_real_ui("direct-edit anchor test") {
        return;
    }
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf();

    let ui_temp = tempdir().expect("UI tempdir");
    let (ui_repo, _ui_key, _ui_allowed) = common::init_signed_repo(&ui_temp, "ui-direct");
    let ui_doc = write_repo_doc_bytes(&ui_repo, b"Hello world\n");

    let mcp_temp = tempdir().expect("MCP tempdir");
    let (mcp_repo, _mcp_key, _mcp_allowed) = common::init_signed_repo(&mcp_temp, "mcp-direct");
    let mcp_doc = write_repo_doc_bytes(&mcp_repo, b"Hello world\n");
    let mcp_path = mcp_doc.to_str().expect("UTF-8 MCP path").to_owned();

    let server = TeffMcpServer::new();
    let mcp_initial = mcp_document(server.open(Parameters(DocumentParams {
        path: mcp_path.clone(),
    })));
    assert_eq!(mcp_initial.body, "Hello world\n");

    let ui = Ui::launch(&workspace_root);
    ui.open_folder(&ui_repo);

    // Paired comment over body bytes [0, 11) ("Hello world").
    ui.set_identity("anchor-author");
    let editor = ui.wait_find("editor", "css selector", "div.ProseMirror.teff-editor");
    ui.click_what("editor", &editor);
    sleep_millis(150);
    ui.send_keys(&editor, &format!("{CTRL}{HOME}"));
    sleep_millis(100);
    ui.send_keys(&editor, &format!("{SHIFT}{END}"));
    // `END` selects the first line, exactly "Hello world".
    ui.wait_js(
        "first-line selection",
        r#"return window.getSelection().toString() === "Hello world""#,
    );
    ui.send_keys(&editor, &format!("{CTRL}{ALT}m"));
    let comment_box = ui.wait_find(
        "new comment composer",
        "css selector",
        r#"textarea[aria-label="New comment"]"#,
    );
    sleep_millis(300);
    ui.send_keys(&comment_box, "Anchor note");
    sleep_millis(150);
    ui.send_keys(&comment_box, &format!("{CTRL}{ENTER}"));
    ui.wait_js(
        "comment rendered",
        r#"return document.body.innerText.includes("Anchor note") && document.body.innerText.includes("anchor-author")"#,
    );
    let mcp_comment = mcp_document(server.add_comment(Parameters(AddCommentParams {
        path: mcp_path.clone(),
        content_token: mcp_initial.content_token.as_str().to_owned(),
        actor: "anchor-author".to_owned(),
        start: 0,
        end: 11,
        text: "Anchor note".to_owned(),
    })));
    let ui_comment = view(&ui_doc);
    assert_eq!(ui_comment.body, mcp_comment.body);
    let ui_discussion = ui_comment.discussions[0].id.clone();
    let mcp_discussion = mcp_comment.discussions[0].id.clone();

    // Direct edit inside the comment target: replace byte 2 ("l") with "LL".
    ui.click_what("editor", &editor);
    sleep_millis(150);
    ui.send_keys(&editor, &format!("{CTRL}{HOME}"));
    sleep_millis(100);
    ui.send_keys(&editor, &format!("{ARROW_RIGHT}{ARROW_RIGHT}"));
    sleep_millis(100);
    ui.send_keys(&editor, &format!("{SHIFT}{ARROW_RIGHT}"));
    ui.wait_js(
        "third character selection",
        r#"return window.getSelection().toString() === "l""#,
    );
    ui.send_keys(&editor, "LL");
    let start = Instant::now();
    loop {
        let current = view(&ui_doc);
        if current.body == "HeLLlo world\n" && current.discussions[0].synced {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "UI direct edit did not settle; body: {:?}, synced: {}",
            current.body,
            current.discussions[0].synced
        );
        sleep_millis(150);
    }
    let mcp_edited = mcp_document(server.direct_edit(Parameters(DirectEditParams {
        path: mcp_path,
        content_token: mcp_comment.content_token.as_str().to_owned(),
        edits: vec![BodyEditParam {
            start: 2,
            end: 3,
            replacement: "LL".to_owned(),
        }],
    })));
    let ui_edited = view(&ui_doc);
    assert_eq!(
        ui_edited.body, mcp_edited.body,
        "bodies must match after the same direct edit"
    );
    let ui_after = ui_edited
        .discussions
        .iter()
        .find(|discussion| discussion.id == ui_discussion)
        .expect("UI discussion");
    let mcp_after = mcp_edited
        .discussions
        .iter()
        .find(|discussion| discussion.id == mcp_discussion)
        .expect("MCP discussion");
    assert!(
        ui_after.synced,
        "desktop direct edit keeps the anchor synchronized"
    );
    assert_eq!(ui_after.health, "clean");
    assert!(
        !mcp_after.synced,
        "MCP direct edit desyncs the anchor as documented"
    );
    assert_eq!(mcp_after.health, "desync");
}

#[test]
fn a25_real_ui_reloads_external_change_and_never_reuses_a_stale_token() {
    if skip_unless_real_ui("external-change reload test") {
        return;
    }
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf();

    let ui_temp = tempdir().expect("UI tempdir");
    let (ui_repo, _ui_key, _ui_allowed) = common::init_signed_repo(&ui_temp, "ui-stale");
    let ui_doc = write_repo_doc_bytes(&ui_repo, b"Hello world\n");
    let doc_path = ui_doc.to_str().expect("UTF-8 doc path").to_owned();

    let ui = Ui::launch(&workspace_root);
    ui.open_folder(&ui_repo);
    let ui_initial = view(&ui_doc);

    // An external MCP mutation changes the token while the UI holds the document open.
    let server = TeffMcpServer::new();
    let mcp_initial = mcp_document(server.open(Parameters(DocumentParams {
        path: doc_path.clone(),
    })));
    assert_eq!(
        ui_initial.content_token, mcp_initial.content_token,
        "UI and MCP must open the same revision"
    );
    let mcp_comment = mcp_document(server.add_comment(Parameters(AddCommentParams {
        path: doc_path.clone(),
        content_token: mcp_initial.content_token.as_str().to_owned(),
        actor: "external-agent".to_owned(),
        start: 0,
        end: 5,
        text: "External note".to_owned(),
    })));

    // The desktop watcher reloads the external change, so the UI never reuses the old token.
    ui.wait_js(
        "external change reloaded",
        r#"return document.body.innerText.includes("External note")"#,
    );
    let reloaded = view(&ui_doc);
    assert_eq!(reloaded.content_token, mcp_comment.content_token);

    // The stale token is still refused at the MCP boundary with no bytes changed.
    let before = fs::read(&ui_doc).expect("read document");
    let stale = server.reply(Parameters(ReplyParams {
        path: doc_path,
        content_token: mcp_initial.content_token.as_str().to_owned(),
        actor: "paired-replier".to_owned(),
        discussion_id: mcp_comment.discussions[0].id.clone(),
        body: "stale revision".to_owned(),
    }));
    assert_eq!(stale.is_error, Some(true), "stale reply must refuse");
    let stale_error = stale.structured_content.expect("MCP error content");
    assert_eq!(stale_error["error"]["code"], "stale_content_token");
    assert_eq!(
        fs::read(&ui_doc).expect("read document"),
        before,
        "refused stale reply must leave bytes unchanged"
    );

    // A UI action after the reload succeeds, proving it uses the refreshed token.
    ui.set_identity("paired-replier");
    let editor = ui.wait_find("editor", "css selector", "div.ProseMirror.teff-editor");
    ui.click_what("editor", &editor);
    sleep_millis(150);
    ui.send_keys(&editor, &format!("{CTRL}{HOME}"));
    sleep_millis(100);
    ui.send_keys(&editor, &format!("{SHIFT}{ARROW_RIGHT}"));
    ui.wait_js(
        "first-character selection",
        r#"return window.getSelection().toString() === "H""#,
    );
    ui.send_keys(&editor, &format!("{CTRL}{ALT}m"));
    let comment_box = ui.wait_find(
        "new comment composer",
        "css selector",
        r#"textarea[aria-label="New comment"]"#,
    );
    sleep_millis(300);
    ui.send_keys(&comment_box, "After reload");
    sleep_millis(150);
    ui.send_keys(&comment_box, &format!("{CTRL}{ENTER}"));
    ui.wait_js(
        "post-reload comment rendered",
        r#"return document.body.innerText.includes("After reload")"#,
    );
    let after = view(&ui_doc);
    assert_eq!(
        after.discussions.len(),
        2,
        "UI comment must apply against the reloaded revision"
    );
}
