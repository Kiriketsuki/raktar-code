//! Typed rename and delete thread calls against the real server.

mod common;

use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::{
    HOST, block_on, fake_agent_path, peek_request_line, read_http_request, reply_for,
    spawn_scripted, start_client, start_real_client, wait_connected, wait_provider_status,
    write_http,
};
use raktar_client::{
    AnswerApprovalRequestInput, ApprovalDecision, CatalogStreamEvent, ClientError,
    ConnectionClient, CreateProjectInput, CreateThreadInput, DeleteThreadInput,
    LocalAgentSettingsUpdate, MessageDelivery, PermissionMode, ProviderStatus, RenameThreadInput,
    SendMessageInput, Subscription, ThreadStreamEvent, WorkStyle,
};
use raktar_server::command_task::CommandSystem;
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::runtime::RuntimeState;
use raktar_server::state_home;
use raktar_server::timestamp::{Clock, ClockError, ServerTime};
use raktar_store::Store;
use raktar_wire::{
    CATALOG_CHANGE_THREAD_CHANGED, CATALOG_CHANGE_THREAD_REMOVED, CATALOG_ROW_ID_FIELD,
    ErrorReason, ErrorTag, RUN_CREATED_EVENT, RUN_UPDATED_EVENT, Scope, THREAD_DELETED_EVENT,
    THREAD_RENAMED_EVENT,
};
use serde_json::{Value, json};

const SERVER_LABEL: &str = "typed-thread-actions";
const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const LOCAL_PROVIDER_ID: &str = "local-acp";
const MODEL: &str = "default";
const WAIT_LIMIT: Duration = Duration::from_secs(15);
const STATUS_RUNNING: &str = "running";
const SECRET_TITLE: &str = "secret-thread-title";
const REDACTED_MARKER: &str = "[redacted]";
const MISSING_THREAD_ID: &str = "missing-thread";
const MAX_TITLE_CHARS: usize = 1_000;
const APPROVAL_PENDING_EVENT: &str = "approval_request.pending";
const RO_SESSION_TOKEN: &str = "ro-session-token";
const RO_CLOCK_SECONDS: i64 = 1_800_000_000;
const RO_EXPIRY_SECONDS: i64 = 1_800_003_600;
const RO_EXPIRY_TEXT: &str = "2027-01-01T01:00:00Z";
const RO_SECRET: &str = "scope-test-secret-0123456789abcdef";

fn workspace_folder(server: &common::RunningServer, name: &str) -> String {
    let folder = server.home().join(name);
    std::fs::create_dir_all(&folder).expect("create workspace folder");
    folder.to_string_lossy().into_owned()
}

fn setup_thread_with(
    server: &common::RunningServer,
    client: &ConnectionClient,
    turn_script: &str,
    permission_mode: PermissionMode,
) {
    let root = workspace_folder(server, "workspace");
    let binary = fake_agent_path().to_string_lossy().into_owned();
    block_on(client.update_local_agent_settings(
        "cmd-agent",
        LocalAgentSettingsUpdate {
            enabled: true,
            display_name: Some("Local Agent".to_string()),
            executable: binary,
            arguments: vec![
                "--turn-script".to_string(),
                turn_script.to_string(),
                "--models".to_string(),
                "default=Default".to_string(),
            ],
            environment_variables: Vec::new(),
        },
    ))
    .expect("save local agent");
    wait_provider_status(client, ProviderStatus::Ready);
    block_on(client.create_project(
        "cmd-project",
        CreateProjectInput {
            project_id: PROJECT_ID.to_string(),
            title: "Project".to_string(),
            workspace_root: root,
            create_folder: false,
        },
    ))
    .expect("create project");
    block_on(client.create_thread(
        "cmd-thread",
        CreateThreadInput {
            thread_id: Some(THREAD_ID.to_string()),
            project_id: PROJECT_ID.to_string(),
            title: "Original".to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            model: MODEL.to_string(),
            permission_mode,
            work_style: WorkStyle::NormalWork,
            first_message: None,
        },
    ))
    .expect("create thread");
}

fn setup_thread(server: &common::RunningServer, client: &ConnectionClient) {
    setup_thread_with(server, client, "wait-cancel", PermissionMode::Unrestricted);
}

fn rename_input(thread_id: &str, title: &str) -> RenameThreadInput {
    RenameThreadInput {
        thread_id: thread_id.to_string(),
        title: title.to_string(),
    }
}

fn delete_input(thread_id: &str) -> DeleteThreadInput {
    DeleteThreadInput {
        thread_id: thread_id.to_string(),
    }
}

fn assert_refusal(error: &ClientError, tag: ErrorTag, reason: ErrorReason) {
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, tag);
    assert_eq!(refusal.reason, Some(reason));
}

fn next_thread_event(
    subscription: &mut Subscription<ThreadStreamEvent>,
    deadline: Instant,
) -> ThreadStreamEvent {
    let remaining = deadline.saturating_duration_since(Instant::now());
    assert!(!remaining.is_zero(), "timed out waiting for thread event");
    block_on(async {
        tokio::time::timeout(remaining, subscription.next())
            .await
            .expect("thread event wait")
            .expect("thread event")
    })
}

fn next_catalog_event(
    subscription: &mut Subscription<CatalogStreamEvent>,
    deadline: Instant,
) -> CatalogStreamEvent {
    let remaining = deadline.saturating_duration_since(Instant::now());
    assert!(!remaining.is_zero(), "timed out waiting for catalog event");
    block_on(async {
        tokio::time::timeout(remaining, subscription.next())
            .await
            .expect("catalog event wait")
            .expect("catalog event")
    })
}

fn matching_run_status(run: &Value, message_id: &str, status: &str) -> bool {
    run["user_message_id"] == message_id && run["status"] == status
}

fn wait_running(subscription: &mut Subscription<ThreadStreamEvent>, message_id: &str) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        match next_thread_event(subscription, deadline) {
            ThreadStreamEvent::Snapshot(snapshot) => {
                if snapshot.projection["runs"].as_array().is_some_and(|runs| {
                    runs.iter()
                        .any(|run| matching_run_status(run, message_id, STATUS_RUNNING))
                }) {
                    return;
                }
            }
            ThreadStreamEvent::Update(update) => {
                if let Some(event) = &update.event
                    && (event["type"] == RUN_CREATED_EVENT || event["type"] == RUN_UPDATED_EVENT)
                    && matching_run_status(&event["payload"], message_id, STATUS_RUNNING)
                {
                    return;
                }
            }
            ThreadStreamEvent::Error(payload) => panic!("thread stream error: {}", payload.message),
            ThreadStreamEvent::Closed => panic!("thread stream closed"),
            ThreadStreamEvent::Failed(error) => panic!("thread stream failed: {error}"),
            ThreadStreamEvent::Marker => {}
        }
    }
}

fn wait_thread_title(subscription: &mut Subscription<ThreadStreamEvent>, expected: &str) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        match next_thread_event(subscription, deadline) {
            ThreadStreamEvent::Update(update) => {
                if let Some(event) = &update.event
                    && event["type"] == THREAD_RENAMED_EVENT
                    && event["payload"]["title"] == expected
                {
                    return;
                }
            }
            ThreadStreamEvent::Snapshot(snapshot) => {
                if snapshot.projection["thread"]["title"] == expected {
                    return;
                }
            }
            ThreadStreamEvent::Error(payload) => panic!("thread stream error: {}", payload.message),
            ThreadStreamEvent::Closed => panic!("thread stream closed"),
            ThreadStreamEvent::Failed(error) => panic!("thread stream failed: {error}"),
            ThreadStreamEvent::Marker => {}
        }
    }
}

fn wait_thread_deleted(subscription: &mut Subscription<ThreadStreamEvent>) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        match next_thread_event(subscription, deadline) {
            ThreadStreamEvent::Update(update) => {
                if let Some(event) = &update.event
                    && event["type"] == THREAD_DELETED_EVENT
                {
                    return;
                }
            }
            ThreadStreamEvent::Closed => return,
            ThreadStreamEvent::Error(payload) => panic!("thread stream error: {}", payload.message),
            ThreadStreamEvent::Failed(error) => panic!("thread stream failed: {error}"),
            ThreadStreamEvent::Snapshot(_) | ThreadStreamEvent::Marker => {}
        }
    }
}

fn wait_catalog_title(
    subscription: &mut Subscription<CatalogStreamEvent>,
    thread_id: &str,
    expected: &str,
) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        match next_catalog_event(subscription, deadline) {
            CatalogStreamEvent::Update(update) => {
                if let Some(change) = update.change
                    && change.change_type == CATALOG_CHANGE_THREAD_CHANGED
                    && change.record.as_ref().is_some_and(|row| {
                        row[CATALOG_ROW_ID_FIELD] == thread_id && row["title"] == expected
                    })
                {
                    return;
                }
            }
            CatalogStreamEvent::Snapshot(snapshot) => {
                let matched = snapshot
                    .threads
                    .iter()
                    .any(|row| row[CATALOG_ROW_ID_FIELD] == thread_id && row["title"] == expected);
                if matched {
                    return;
                }
            }
            CatalogStreamEvent::Error(payload) => {
                panic!("catalog stream error: {}", payload.message);
            }
            CatalogStreamEvent::Closed => panic!("catalog stream closed"),
            CatalogStreamEvent::Failed(error) => panic!("catalog stream failed: {error}"),
            CatalogStreamEvent::Marker(_) => {}
        }
    }
}

fn wait_catalog_removed(subscription: &mut Subscription<CatalogStreamEvent>, thread_id: &str) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        match next_catalog_event(subscription, deadline) {
            CatalogStreamEvent::Update(update) => {
                if let Some(change) = update.change
                    && change.change_type == CATALOG_CHANGE_THREAD_REMOVED
                    && change.id.as_deref() == Some(thread_id)
                {
                    return;
                }
            }
            CatalogStreamEvent::Error(payload) => {
                panic!("catalog stream error: {}", payload.message);
            }
            CatalogStreamEvent::Closed => panic!("catalog stream closed"),
            CatalogStreamEvent::Failed(error) => panic!("catalog stream failed: {error}"),
            CatalogStreamEvent::Snapshot(_) | CatalogStreamEvent::Marker(_) => {}
        }
    }
}

fn check_rename_validation_and_limits(
    client: &ConnectionClient,
    thread_sub: &mut Subscription<ThreadStreamEvent>,
    catalog_sub: &mut Subscription<CatalogStreamEvent>,
) {
    let renamed = block_on(client.rename_thread("cmd-rename-1", rename_input(THREAD_ID, "Active")))
        .expect("rename during active run");
    assert!(renamed.cursor > 0);
    let repeated =
        block_on(client.rename_thread("cmd-rename-1", rename_input(THREAD_ID, "Ignored repeat")))
            .expect("repeat rename");
    assert_eq!(repeated.cursor, renamed.cursor);
    wait_thread_title(thread_sub, "Active");
    wait_catalog_title(catalog_sub, THREAD_ID, "Active");

    let max_title = "a".repeat(MAX_TITLE_CHARS);
    let max_reply =
        block_on(client.rename_thread("cmd-rename-max", rename_input(THREAD_ID, &max_title)))
            .expect("1000 character title passes");
    assert!(max_reply.cursor > renamed.cursor);

    let over_title = "b".repeat(MAX_TITLE_CHARS + 1);
    let over_err =
        block_on(client.rename_thread("cmd-rename-over", rename_input(THREAD_ID, &over_title)))
            .expect_err("1001 character title must fail");
    assert_refusal(
        &over_err,
        ErrorTag::InvalidRequest,
        ErrorReason::InvalidRequest,
    );

    let blank_err =
        block_on(client.rename_thread("cmd-rename-blank", rename_input(THREAD_ID, "   ")))
            .expect_err("blank title must fail");
    assert_refusal(
        &blank_err,
        ErrorTag::InvalidRequest,
        ErrorReason::InvalidRequest,
    );

    let missing_err =
        block_on(client.rename_thread("cmd-rename-missing", rename_input(MISSING_THREAD_ID, "X")))
            .expect_err("unknown thread rename must fail");
    assert_refusal(&missing_err, ErrorTag::NotFound, ErrorReason::UnknownThread);
}

fn check_delete_calls(
    client: &ConnectionClient,
    thread_sub: &mut Subscription<ThreadStreamEvent>,
    catalog_sub: &mut Subscription<CatalogStreamEvent>,
) {
    let missing_err =
        block_on(client.delete_thread("cmd-delete-missing", delete_input(MISSING_THREAD_ID)))
            .expect_err("unknown thread delete must fail");
    assert_refusal(&missing_err, ErrorTag::NotFound, ErrorReason::UnknownThread);

    let deleted = block_on(client.delete_thread("cmd-delete-1", delete_input(THREAD_ID)))
        .expect("delete running thread");
    assert!(deleted.cursor > 0);
    let repeated = block_on(client.delete_thread("cmd-delete-1", delete_input(THREAD_ID)))
        .expect("repeat delete");
    assert_eq!(repeated.cursor, deleted.cursor);

    wait_thread_deleted(thread_sub);
    wait_catalog_removed(catalog_sub, THREAD_ID);

    let after_delete_err =
        block_on(client.rename_thread("cmd-rename-after-delete", rename_input(THREAD_ID, "Late")))
            .expect_err("rename after delete must fail");
    assert_refusal(
        &after_delete_err,
        ErrorTag::NotFound,
        ErrorReason::UnknownThread,
    );
}

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Result<ServerTime, ClockError> {
        Ok(ServerTime {
            unix_seconds: RO_CLOCK_SECONDS,
            unix_millis: RO_CLOCK_SECONDS * 1_000,
            timestamp: "2027-01-01T00:00:00Z".to_string(),
        })
    }
}

struct ScopeTempHome(PathBuf);

impl ScopeTempHome {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("raktar-{label}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).expect("create temp home");
        Self(path)
    }
}

impl Drop for ScopeTempHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn read_raw_http_request(stream: &mut TcpStream) -> (String, Vec<u8>) {
    let mut raw = Vec::new();
    let mut buf = [0_u8; 1024];
    let head_end = loop {
        let n = stream.read(&mut buf).expect("read http head");
        assert!(n > 0, "http request ended early");
        raw.extend_from_slice(&buf[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let head = String::from_utf8(raw[..head_end].to_vec()).expect("http head utf8");
    let len = head
        .split("\r\n")
        .filter_map(|line| line.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse::<usize>().ok())
        .unwrap_or(0);
    while raw.len() < head_end + len {
        let n = stream.read(&mut buf).expect("read http body");
        assert!(n > 0, "http body ended early");
        raw.extend_from_slice(&buf[..n]);
    }
    (head, raw[head_end..head_end + len].to_vec())
}

fn forward_one_http(mut client: TcpStream, real_port: u16) {
    let (head, body) = read_raw_http_request(&mut client);
    let mut rebuilt = String::new();
    for line in head.split("\r\n") {
        if line.is_empty() {
            break;
        }
        let is_conn = line
            .split_once(':')
            .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("connection"));
        if !is_conn {
            rebuilt.push_str(line);
            rebuilt.push_str("\r\n");
        }
    }
    rebuilt.push_str("Connection: close\r\n\r\n");
    let mut upstream = TcpStream::connect((HOST, real_port)).expect("connect real server");
    upstream.write_all(rebuilt.as_bytes()).expect("write head");
    upstream.write_all(&body).expect("write body");
    upstream.flush().expect("flush upstream");
    let mut resp = Vec::new();
    upstream.read_to_end(&mut resp).expect("read upstream");
    client.write_all(&resp).expect("write client");
    client.flush().expect("flush client");
}

fn tunnel_socket(mut client: TcpStream, real_port: u16) {
    let mut upstream = TcpStream::connect((HOST, real_port)).expect("connect real ws");
    let mut c_read = client.try_clone().expect("clone client");
    let mut u_write = upstream.try_clone().expect("clone upstream");
    let worker = std::thread::spawn(move || {
        let _ = std::io::copy(&mut c_read, &mut u_write);
        let _ = u_write.shutdown(Shutdown::Write);
    });
    let _ = std::io::copy(&mut upstream, &mut client);
    let _ = client.shutdown(Shutdown::Write);
    let _ = worker.join();
}

fn handle_ro_session_proxy(mut stream: TcpStream, real_port: u16) {
    let line = peek_request_line(&stream);
    if line.starts_with("GET /v1/socket") {
        tunnel_socket(stream, real_port);
        return;
    }
    if line.starts_with("POST /v1/session/start") {
        let request = read_http_request(&mut stream);
        let body = reply_for(
            &request,
            json!({
                "session_token": RO_SESSION_TOKEN,
                "scopes": ["state-read"],
                "expires_at": RO_EXPIRY_TEXT,
            }),
        );
        write_http(&mut stream, &body);
        return;
    }
    forward_one_http(stream, real_port);
}

fn wait_pending_approval_id(subscription: &mut Subscription<ThreadStreamEvent>) -> String {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        match next_thread_event(subscription, deadline) {
            ThreadStreamEvent::Snapshot(snapshot) => {
                if let Some(id) = snapshot.projection["pending_requests"]
                    .as_array()
                    .and_then(|items| items.first())
                    .and_then(|item| item["body"]["request_id"].as_str())
                {
                    return id.to_string();
                }
            }
            ThreadStreamEvent::Update(update) => {
                if let Some(event) = &update.event
                    && event["type"] == APPROVAL_PENDING_EVENT
                    && let Some(id) = event["payload"]["request_id"].as_str()
                {
                    return id.to_string();
                }
            }
            ThreadStreamEvent::Error(payload) => panic!("thread stream error: {}", payload.message),
            ThreadStreamEvent::Closed => panic!("thread stream closed"),
            ThreadStreamEvent::Failed(error) => panic!("thread stream failed: {error}"),
            ThreadStreamEvent::Marker => {}
        }
    }
}

#[test]
fn j8_real_server_scope_denied_for_rename_and_delete() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("server runtime");
    let home = ScopeTempHome::new("j8-scope");
    let (real_port, mut server, mut system) = rt.block_on(async {
        let identity = load_or_create_environment_identity(&home.0).expect("identity");
        let store = Store::open(state_home::database_path(&home.0)).expect("open store");
        let system = CommandSystem::start(store, identity.clone()).expect("command system");
        let state = HttpState::new(
            home.0.clone(),
            identity,
            RuntimeState::new(RO_SECRET.to_string()),
            Arc::new(FixedClock),
        );
        state.mark_ready(system.handle());
        state
            .install_test_session(RO_SESSION_TOKEN, &["state-read"], RO_EXPIRY_SECONDS)
            .await;
        let listener = tokio::net::TcpListener::bind((HOST, 0))
            .await
            .expect("bind real server");
        let port = listener.local_addr().expect("local addr").port();
        let server = HttpServer::spawn(listener, state);
        (port, server, system)
    });
    let base = spawn_scripted(move |stream| handle_ro_session_proxy(stream, real_port));
    let (client, updates) = start_client(base);
    wait_connected(&updates);

    let rename_err = block_on(client.rename_thread("cmd-rn-scope", rename_input(THREAD_ID, "New")))
        .expect_err("rename without state-operate must fail on real server");
    let rename_refusal = rename_err.refusal().expect("rename refusal");
    assert_eq!(rename_refusal.tag, ErrorTag::ScopeDenied);
    assert_eq!(rename_refusal.required_scope, Some(Scope::StateOperate));

    let delete_err = block_on(client.delete_thread("cmd-dl-scope", delete_input(THREAD_ID)))
        .expect_err("delete without state-operate must fail on real server");
    let delete_refusal = delete_err.refusal().expect("delete refusal");
    assert_eq!(delete_refusal.tag, ErrorTag::ScopeDenied);
    assert_eq!(delete_refusal.required_scope, Some(Scope::StateOperate));

    client.shutdown().expect("shutdown client");
    rt.block_on(async {
        server.shutdown().await;
        system.shutdown().await;
    });
}

#[test]
fn j8_real_server_delete_thread_with_waiting_approval() {
    let (server, client) = start_real_client("typed-delete-approval");
    setup_thread_with(&server, &client, "ask-then-end", PermissionMode::AskFirst);
    let mut catalog_sub = client.subscribe_catalog(None).expect("subscribe catalog");
    let mut thread_sub = client
        .subscribe_thread(THREAD_ID, None, false)
        .expect("subscribe thread");
    block_on(client.send_message(
        "cmd-send-approval",
        SendMessageInput {
            thread_id: THREAD_ID.to_string(),
            message_id: "msg-approval".to_string(),
            text: "Ask permission".to_string(),
            delivery: MessageDelivery::Automatic,
        },
    ))
    .expect("send message");
    let request_id = wait_pending_approval_id(&mut thread_sub);
    let deleted = block_on(client.delete_thread("cmd-delete-approval", delete_input(THREAD_ID)))
        .expect("delete thread with waiting approval");
    assert!(deleted.cursor > 0);
    wait_thread_deleted(&mut thread_sub);
    wait_catalog_removed(&mut catalog_sub, THREAD_ID);

    let late_answer = block_on(client.answer_approval_request(
        "cmd-late-approval",
        AnswerApprovalRequestInput {
            thread_id: THREAD_ID.to_string(),
            request_id,
            decision: ApprovalDecision::Approve,
        },
    ))
    .expect_err("answering approval after delete must fail");
    assert_refusal(&late_answer, ErrorTag::NotFound, ErrorReason::UnknownThread);
    client.shutdown().expect("shutdown client");
}

#[test]
fn rename_input_debug_redacts_title() {
    let input = rename_input(THREAD_ID, SECRET_TITLE);
    let formatted = format!("{input:?}");
    assert!(!formatted.contains(SECRET_TITLE));
    assert!(formatted.contains(REDACTED_MARKER));
}

#[test]
fn a15_a16_a19_a21_b21_b22_b26_b30_rename_and_delete_against_real_server() {
    let (server, client) = start_real_client(SERVER_LABEL);
    setup_thread(&server, &client);
    let mut catalog_sub = client.subscribe_catalog(None).expect("subscribe catalog");
    let mut thread_sub = client
        .subscribe_thread(THREAD_ID, None, false)
        .expect("subscribe thread");
    block_on(client.send_message(
        "cmd-send-1",
        SendMessageInput {
            thread_id: THREAD_ID.to_string(),
            message_id: "msg-1".to_string(),
            text: "Start active run".to_string(),
            delivery: MessageDelivery::Automatic,
        },
    ))
    .expect("send message");
    wait_running(&mut thread_sub, "msg-1");
    check_rename_validation_and_limits(&client, &mut thread_sub, &mut catalog_sub);
    check_delete_calls(&client, &mut thread_sub, &mut catalog_sub);
}
