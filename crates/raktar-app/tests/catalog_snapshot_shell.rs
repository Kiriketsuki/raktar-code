//! Shell wiring tests for catalog snapshot stamping of spec 14 B12, B15, A6 and 01 B13.

#[path = "support/scripted_ws.rs"]
mod scripted_ws;

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::{LocalConnectionShell, StreamNotice};
use raktar_client::CatalogPhase;
use raktar_wire::{
    CatalogSnapshot, ENVIRONMENT_CARD_REQUEST, Envelope, EnvelopeKind, EnvironmentPart,
    EnvironmentUpdate, ErrorPayload, ErrorTag, decode_http, encode_http,
};
use scripted_ws::TestSocket;
use serde_json::{Value, json};

const HOST: &str = "127.0.0.1";
const IDENTITY: &str = "env-shell-1";
const FIRST_VERSION: &str = "9.4.1";
const SECOND_VERSION: &str = "9.5.0";
const FIRST_MIGRATION: Option<i64> = Some(7);
const SECOND_MIGRATION: Option<i64> = Some(8);
const FIRST_CURSOR: u64 = 12;
const SECOND_CURSOR: u64 = 20;
const SESSION_TEXT: &str = "shell-session";
const PASS_TEXT: &str = "shell-pass";
const EXPIRY_TEXT: &str = "2026-12-26T00:00:00Z";
const EXAMPLE_EXE_STEM: &str = "launcher_probe_server";
const WAIT_LIMIT: Duration = Duration::from_secs(15);
const POLL_STEP: Duration = Duration::from_millis(15);
const SOCKET_PATH_PREFIX: &str = "GET /v1/socket";
const CARD_PATH_PREFIX: &str = "GET /v1/environment/card";

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
static SHELL_LOCK: Mutex<()> = Mutex::new(());

fn shell_lock() -> MutexGuard<'static, ()> {
    SHELL_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(label: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-catalog-shell-{label}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn helper_binary(home: &TempHome) -> PathBuf {
    if let Ok(server) = find_server_binary()
        && let Some(profile) = server.parent()
    {
        let helper = profile.join("examples").join(format!(
            "{EXAMPLE_EXE_STEM}{}",
            std::env::consts::EXE_SUFFIX
        ));
        if helper.is_file() {
            return helper;
        }
    }
    write_probe_script(home)
}

#[cfg(windows)]
fn write_probe_script(home: &TempHome) -> PathBuf {
    let path = home.path.join("probe.cmd");
    let script = "@echo off\r\nset /p _=\r\necho {\"protocol_version\":1,\"state\":\"ready\"}\r\nset /p _=\r\n";
    fs::write(&path, script).expect("write probe script");
    path
}

#[cfg(unix)]
fn write_probe_script(home: &TempHome) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let path = home.path.join("probe.sh");
    let script = "#!/bin/sh\nIFS= read -r _\nprintf '{\"protocol_version\":1,\"state\":\"ready\"}\\n'\nIFS= read -r _\n";
    fs::write(&path, script).expect("write probe script");
    let mut perms = fs::metadata(&path).expect("probe metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).expect("probe chmod");
    path
}

fn spawn_scripted<F>(handler: F) -> u16
where
    F: Fn(TcpStream) + Send + Sync + 'static,
{
    let listener = TcpListener::bind((HOST, 0)).expect("bind scripted server");
    let port = listener.local_addr().expect("local addr").port();
    let handler = Arc::new(handler);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            let handler = Arc::clone(&handler);
            thread::spawn(move || handler(stream));
        }
    });
    port
}

fn peek_request_line(stream: &TcpStream) -> String {
    let mut buffer = [0_u8; 2048];
    for _ in 0..100 {
        let length = stream.peek(&mut buffer).unwrap_or(0);
        if let Some(end) = buffer[..length].windows(2).position(|pair| pair == b"\r\n") {
            return String::from_utf8_lossy(&buffer[..end]).to_string();
        }
        thread::sleep(Duration::from_millis(5));
    }
    String::new()
}

fn read_http_head(stream: &mut TcpStream) -> String {
    let mut raw = Vec::new();
    let mut buffer = [0_u8; 1024];
    loop {
        let length = stream.read(&mut buffer).expect("read head");
        assert!(length > 0, "request ended early");
        raw.extend_from_slice(&buffer[..length]);
        if raw.windows(4).any(|window| window == b"\r\n\r\n") {
            return String::from_utf8(raw).expect("head utf8");
        }
    }
}

fn read_http_request(stream: &mut TcpStream) -> Envelope {
    let mut raw = Vec::new();
    let mut buffer = [0_u8; 1024];
    let header_end = loop {
        let length = stream.read(&mut buffer).expect("read request");
        assert!(length > 0, "request ended early");
        raw.extend_from_slice(&buffer[..length]);
        if let Some(end) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
            break end + 4;
        }
    };
    let head = String::from_utf8(raw[..header_end].to_vec()).expect("request head");
    let length = head
        .split("\r\n")
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    while raw.len() < header_end + length {
        let count = stream.read(&mut buffer).expect("read body");
        assert!(count > 0, "request body ended early");
        raw.extend_from_slice(&buffer[..count]);
    }
    decode_http(&raw[header_end..header_end + length]).expect("decode request")
}

fn write_http(stream: &mut TcpStream, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).expect("write head");
    stream.write_all(body).expect("write body");
    stream.flush().expect("flush response");
}

fn answer_http(stream: &mut TcpStream) {
    if peek_request_line(stream).starts_with(CARD_PATH_PREFIX) {
        let _ = read_http_head(stream);
        let reply = Envelope::new(
            EnvelopeKind::Reply,
            None,
            ENVIRONMENT_CARD_REQUEST,
            json!({"environment_identity": IDENTITY}),
        )
        .expect("card reply");
        write_http(stream, &encode_http(&reply).expect("encode card"));
        return;
    }
    let request = read_http_request(stream);
    let payload = if request.name == "session-start" {
        json!({
            "session_token": SESSION_TEXT,
            "scopes": ["state-read", "state-operate"],
            "expires_at": EXPIRY_TEXT,
        })
    } else {
        json!({"pass": PASS_TEXT, "expires_at": EXPIRY_TEXT})
    };
    let reply = Envelope::new(
        EnvelopeKind::Reply,
        request.id.clone(),
        request.name.clone(),
        payload,
    )
    .expect("reply envelope");
    write_http(stream, &encode_http(&reply).expect("encode reply"));
}

fn read_envelope(ws: &mut TestSocket) -> Option<Envelope> {
    ws.read_envelope()
}

fn send_envelope(ws: &mut TestSocket, envelope: &Envelope) {
    ws.send_envelope(envelope);
}

fn profile_json(server_version: &str, migration_head: Option<i64>) -> Value {
    let mut profile = json!({
        "environment_identity": IDENTITY,
        "display_name": "Workstation",
        "platform": {"os": "windows", "architecture": "x86_64"},
        "server_version": server_version,
        "protocol_version": 1,
    });
    if let Some(head) = migration_head {
        profile["migration_head"] = json!(head);
    }
    profile
}

fn environment_snapshot(id: &str, version: &str, migration: Option<i64>) -> Envelope {
    Envelope::new(
        EnvelopeKind::Snapshot,
        Some(id.to_string()),
        "environment",
        json!({
            "environment_profile": profile_json(version, migration),
            "server_settings": {"display_name": "Workstation"},
            "keyboard_bindings": {"effective": [], "problems": []},
            "provider_records": [],
            "local_agent_settings": [],
            "startup_report": null,
        }),
    )
    .expect("environment snapshot")
}

fn send_catalog_snapshot_and_marker(ws: &mut TestSocket, sub_id: &str, cursor: u64) {
    let snapshot = CatalogSnapshot {
        cursor,
        projects: vec![json!({"id": "p1", "title": "Work"})],
        threads: vec![json!({"id": "t1", "project_id": "p1", "title": "Alpha"})],
        retired_threads: Vec::new(),
    };
    let snap_frame = Envelope::new(
        EnvelopeKind::Snapshot,
        Some(sub_id.to_string()),
        "catalog",
        serde_json::to_value(snapshot).expect("catalog value"),
    )
    .expect("snapshot frame");
    let marker = Envelope::new(
        EnvelopeKind::Marker,
        Some(sub_id.to_string()),
        "catalog",
        json!({}),
    )
    .expect("marker frame");
    send_envelope(ws, &snap_frame);
    send_envelope(ws, &marker);
}

fn answer_handshake(ws: &mut TestSocket, version: &str, migration: Option<i64>) {
    let subscribe = read_envelope(ws).expect("handshake subscribe");
    assert_eq!(subscribe.kind, EnvelopeKind::Subscribe);
    assert_eq!(subscribe.name, "environment");
    let id = subscribe.id.expect("handshake id");
    send_envelope(ws, &environment_snapshot(&id, version, migration));
    let unsubscribe = read_envelope(ws).expect("handshake unsubscribe");
    assert_eq!(unsubscribe.kind, EnvelopeKind::Unsubscribe);
}

fn subscribe_cursor(envelope: &Envelope) -> Option<u64> {
    envelope.payload.get("cursor").and_then(Value::as_u64)
}

fn start_shell(home: &TempHome, port: u16) -> LocalConnectionShell {
    let mut config = LauncherConfig::new(home.path.clone());
    config.configured_port = Some(port);
    let launcher = LocalServerLauncher::with_binary(config, helper_binary(home)).expect("launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    shell
}

fn step_until(
    shell: &mut LocalConnectionShell,
    label: &str,
    mut done: impl FnMut(&LocalConnectionShell, &[StreamNotice]) -> bool,
) {
    let started = Instant::now();
    let deadline = started + WAIT_LIMIT;
    loop {
        shell.step(started.elapsed()).expect("step shell");
        let notices = shell.take_stream_notices();
        if done(shell, &notices) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        thread::sleep(POLL_STEP);
    }
}

fn run_reconnect_socket(
    stream: TcpStream,
    version: &str,
    migration: Option<i64>,
    cursor_to_send: u64,
    cursor_tx: &mpsc::Sender<Option<u64>>,
    drop_rx: Option<mpsc::Receiver<()>>,
) {
    let mut ws = TestSocket::accept(stream);
    answer_handshake(&mut ws, version, migration);
    while let Some(frame) = read_envelope(&mut ws) {
        if frame.kind == EnvelopeKind::Subscribe && frame.name == "catalog" {
            let _ = cursor_tx.send(subscribe_cursor(&frame));
            let cat_id = frame.id.expect("catalog sub id");
            send_catalog_snapshot_and_marker(&mut ws, &cat_id, cursor_to_send);
            break;
        }
    }
    if let Some(rx) = drop_rx {
        let _ = rx.recv_timeout(WAIT_LIMIT);
        ws.close();
        return;
    }
    while read_envelope(&mut ws).is_some() {}
}

fn spawn_reconnect_server(
    second_version: &'static str,
    second_migration: Option<i64>,
    second_cursor: u64,
) -> (u16, mpsc::Receiver<Option<u64>>, mpsc::Sender<()>) {
    let (cursor_tx, cursor_rx) = mpsc::channel();
    let (drop_tx, drop_rx) = mpsc::channel();
    let drop_slot = Arc::new(Mutex::new(Some(drop_rx)));
    let attempts = Arc::new(AtomicUsize::new(0));
    let port = spawn_scripted(move |mut stream| {
        if !peek_request_line(&stream).starts_with(SOCKET_PATH_PREFIX) {
            answer_http(&mut stream);
            return;
        }
        let count = attempts.fetch_add(1, Ordering::SeqCst);
        if count == 0 {
            let rx = drop_slot.lock().expect("drop lock").take();
            run_reconnect_socket(
                stream,
                FIRST_VERSION,
                FIRST_MIGRATION,
                FIRST_CURSOR,
                &cursor_tx,
                rx,
            );
        } else {
            run_reconnect_socket(
                stream,
                second_version,
                second_migration,
                second_cursor,
                &cursor_tx,
                None,
            );
        }
    });
    (port, cursor_rx, drop_tx)
}

#[test]
fn b12_b15_01_b13_shell_stamps_first_snapshot_at_once_and_reloads_on_profile_change() {
    let _guard = shell_lock();
    assert_ne!(FIRST_VERSION, env!("CARGO_PKG_VERSION"));
    let home = TempHome::new("profile-change");
    let (port, cursor_rx, drop_tx) =
        spawn_reconnect_server(SECOND_VERSION, SECOND_MIGRATION, SECOND_CURSOR);
    let mut shell = start_shell(&home, port);
    step_until(&mut shell, "first catalog live", |s, notices| {
        notices.iter().any(|notice| {
            matches!(notice, StreamNotice::Catalog { data, .. } if data.phase == CatalogPhase::Live)
        }) && s.catalog_stamp().is_some()
    });
    assert_eq!(
        cursor_rx.recv_timeout(WAIT_LIMIT).expect("first cursor"),
        None
    );
    let first_stamp = shell.catalog_stamp().expect("first stamp").clone();
    assert_eq!(first_stamp.server_version, FIRST_VERSION);
    assert_eq!(first_stamp.migration_head, FIRST_MIGRATION);

    drop_tx.send(()).expect("drop first socket");
    step_until(&mut shell, "second catalog stamp", |s, _| {
        s.catalog_stamp()
            .is_some_and(|stamp| stamp.server_version == SECOND_VERSION)
    });
    assert_eq!(
        cursor_rx.recv_timeout(WAIT_LIMIT).expect("second cursor"),
        None
    );
    let second_stamp = shell.catalog_stamp().expect("second stamp");
    assert_eq!(second_stamp.migration_head, SECOND_MIGRATION);
    shell.quit(Duration::from_secs(1)).expect("quit shell");
}

#[test]
fn b15_a6_shell_resumes_catalog_cursor_when_reconnect_profile_matches() {
    let _guard = shell_lock();
    let home = TempHome::new("matching-resume");
    let (port, cursor_rx, drop_tx) =
        spawn_reconnect_server(FIRST_VERSION, FIRST_MIGRATION, FIRST_CURSOR);
    let mut shell = start_shell(&home, port);
    step_until(&mut shell, "first live catalog", |s, notices| {
        notices.iter().any(|notice| {
            matches!(notice, StreamNotice::Catalog { data, .. } if data.phase == CatalogPhase::Live)
        }) && s.catalog_stamp().is_some()
    });
    assert_eq!(
        cursor_rx.recv_timeout(WAIT_LIMIT).expect("first cursor"),
        None
    );

    drop_tx.send(()).expect("drop first socket");
    let mut second_cursor = None;
    step_until(&mut shell, "matching reconnect subscribe", |_, _| {
        if let Ok(cursor) = cursor_rx.try_recv() {
            second_cursor = Some(cursor);
            return true;
        }
        false
    });
    assert_eq!(second_cursor, Some(Some(FIRST_CURSOR)));
    shell.quit(Duration::from_secs(1)).expect("quit shell");
}

fn send_profile_update_and_catalog_error(
    ws: &mut TestSocket,
    env_id: Option<String>,
    cat_id: Option<String>,
) {
    let update = EnvironmentUpdate {
        part: EnvironmentPart::EnvironmentProfile,
        value: profile_json(FIRST_VERSION, SECOND_MIGRATION),
    };
    let update_frame = Envelope::new(
        EnvelopeKind::Update,
        env_id,
        "environment",
        serde_json::to_value(update).expect("env update value"),
    )
    .expect("env update frame");
    send_envelope(ws, &update_frame);
    let window_full = ErrorPayload::new(ErrorTag::InternalError, "window full");
    let err_frame = Envelope::new(
        EnvelopeKind::Error,
        cat_id,
        "catalog",
        serde_json::to_value(window_full).expect("error value"),
    )
    .expect("error frame");
    send_envelope(ws, &err_frame);
}

fn run_live_update_socket(
    stream: TcpStream,
    retry_cursor_tx: &mpsc::Sender<Option<u64>>,
    trigger_rx: mpsc::Receiver<()>,
) {
    let mut ws = TestSocket::accept(stream);
    answer_handshake(&mut ws, FIRST_VERSION, FIRST_MIGRATION);
    let (mut cat_id, mut env_id) = (None, None);
    while cat_id.is_none() || env_id.is_none() {
        let Some(frame) = read_envelope(&mut ws) else {
            return;
        };
        if frame.kind != EnvelopeKind::Subscribe {
            continue;
        }
        if frame.name == "catalog" {
            let id = frame.id.expect("catalog id");
            send_catalog_snapshot_and_marker(&mut ws, &id, FIRST_CURSOR);
            cat_id = Some(id);
        } else if frame.name == "environment" {
            let id = frame.id.expect("environment id");
            send_envelope(
                &mut ws,
                &environment_snapshot(&id, FIRST_VERSION, FIRST_MIGRATION),
            );
            env_id = Some(id);
        }
    }
    let _ = trigger_rx.recv_timeout(WAIT_LIMIT);
    send_profile_update_and_catalog_error(&mut ws, env_id, cat_id);
    while let Some(frame) = read_envelope(&mut ws) {
        if frame.kind == EnvelopeKind::Subscribe && frame.name == "catalog" {
            let _ = retry_cursor_tx.send(subscribe_cursor(&frame));
            let next_id = frame.id.expect("retry catalog id");
            send_catalog_snapshot_and_marker(&mut ws, &next_id, SECOND_CURSOR);
            break;
        }
    }
    while read_envelope(&mut ws).is_some() {}
}

fn wait_catalog_and_environment_live(shell: &mut LocalConnectionShell) {
    let mut catalog_live = false;
    let mut env_live = false;
    step_until(shell, "catalog and environment live", |_, notices| {
        for notice in notices {
            if matches!(notice, StreamNotice::Catalog { data, .. } if data.phase == CatalogPhase::Live)
            {
                catalog_live = true;
            }
            if matches!(
                notice,
                StreamNotice::Environment(EnvironmentViewData::Live(_))
            ) {
                env_live = true;
            }
        }
        catalog_live && env_live
    });
}

#[test]
fn b15_01_b13_shell_live_environment_update_forces_fresh_catalog_retry() {
    let _guard = shell_lock();
    let home = TempHome::new("live-env-update");
    let (retry_cursor_tx, retry_cursor_rx) = mpsc::channel();
    let (trigger_tx, trigger_rx) = mpsc::channel();
    let trigger_slot = Arc::new(Mutex::new(Some(trigger_rx)));
    let port = spawn_scripted(move |mut stream| {
        if !peek_request_line(&stream).starts_with(SOCKET_PATH_PREFIX) {
            answer_http(&mut stream);
            return;
        }
        if let Some(rx) = trigger_slot.lock().expect("trigger lock").take() {
            run_live_update_socket(stream, &retry_cursor_tx, rx);
        }
    });

    let mut shell = start_shell(&home, port);
    wait_catalog_and_environment_live(&mut shell);
    assert_eq!(
        shell.catalog_stamp().expect("initial stamp").migration_head,
        FIRST_MIGRATION
    );

    trigger_tx.send(()).expect("trigger live env update");
    step_until(&mut shell, "fresh retry catalog stamp", |s, _| {
        s.catalog_stamp()
            .is_some_and(|stamp| stamp.migration_head == SECOND_MIGRATION)
    });
    assert_eq!(
        retry_cursor_rx
            .recv_timeout(WAIT_LIMIT)
            .expect("retry cursor"),
        None
    );
    shell.quit(Duration::from_secs(1)).expect("quit shell");
}

fn run_retry_then_drop_socket(stream: TcpStream, trigger_rx: mpsc::Receiver<()>) {
    let mut ws = TestSocket::accept(stream);
    answer_handshake(&mut ws, FIRST_VERSION, FIRST_MIGRATION);
    let (mut cat_id, mut env_live) = (None, false);
    while cat_id.is_none() || !env_live {
        let Some(frame) = read_envelope(&mut ws) else {
            return;
        };
        if frame.kind != EnvelopeKind::Subscribe {
            continue;
        }
        if frame.name == "catalog" {
            let id = frame.id.expect("catalog id");
            send_catalog_snapshot_and_marker(&mut ws, &id, FIRST_CURSOR);
            cat_id = Some(id);
        } else if frame.name == "environment" {
            let id = frame.id.expect("env id");
            send_envelope(
                &mut ws,
                &environment_snapshot(&id, FIRST_VERSION, FIRST_MIGRATION),
            );
            env_live = true;
        }
    }
    let _ = trigger_rx.recv_timeout(WAIT_LIMIT);
    let window_full = ErrorPayload::new(ErrorTag::InternalError, "window full");
    let err_frame = Envelope::new(
        EnvelopeKind::Error,
        cat_id,
        "catalog",
        serde_json::to_value(window_full).expect("error value"),
    )
    .expect("error frame");
    send_envelope(&mut ws, &err_frame);
    while let Some(frame) = read_envelope(&mut ws) {
        if frame.kind == EnvelopeKind::Subscribe && frame.name == "catalog" {
            ws.close();
            return;
        }
    }
}

fn spawn_retry_drop_server() -> (u16, mpsc::Receiver<Option<u64>>, mpsc::Sender<()>) {
    let (trigger_tx, trigger_rx) = mpsc::channel();
    let trigger_slot = Arc::new(Mutex::new(Some(trigger_rx)));
    let (cursor_tx, cursor_rx) = mpsc::channel();
    let attempts = Arc::new(AtomicUsize::new(0));
    let port = spawn_scripted(move |mut stream| {
        if !peek_request_line(&stream).starts_with(SOCKET_PATH_PREFIX) {
            answer_http(&mut stream);
            return;
        }
        if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
            if let Some(rx) = trigger_slot.lock().expect("trigger lock").take() {
                run_retry_then_drop_socket(stream, rx);
            }
        } else {
            run_reconnect_socket(
                stream,
                SECOND_VERSION,
                SECOND_MIGRATION,
                SECOND_CURSOR,
                &cursor_tx,
                None,
            );
        }
    });
    (port, cursor_rx, trigger_tx)
}

#[test]
fn b15_01_b13_shell_stamps_connection_two_snapshot_after_catalog_retry_across_drop() {
    let _guard = shell_lock();
    let home = TempHome::new("retry-across-drop");
    let (port, cursor_rx, trigger_tx) = spawn_retry_drop_server();
    let mut shell = start_shell(&home, port);
    wait_catalog_and_environment_live(&mut shell);
    assert_eq!(
        shell.catalog_stamp().expect("conn1 stamp").server_version,
        FIRST_VERSION
    );

    trigger_tx.send(()).expect("trigger retry across drop");
    step_until(&mut shell, "conn2 catalog stamp", |s, _| {
        s.catalog_stamp()
            .is_some_and(|stamp| stamp.server_version == SECOND_VERSION)
    });
    assert_eq!(
        cursor_rx.recv_timeout(WAIT_LIMIT).expect("conn2 cursor"),
        None
    );
    let stamp = shell.catalog_stamp().expect("conn2 stamp");
    assert_eq!(stamp.server_version, SECOND_VERSION);
    assert_eq!(stamp.migration_head, SECOND_MIGRATION);
    shell.quit(Duration::from_secs(1)).expect("quit shell");
}
