//! Typed rename and delete thread calls against the real server.

mod common;

use std::io::Write;
use std::net::TcpStream;
use std::time::{Duration, Instant};

use common::{
    PASS_TEXT, SESSION_TEXT, TIMESTAMP_TEXT, accept_environment_handshake, accept_websocket,
    answer_environment_card, block_on, fake_agent_path, peek_request_line, read_http_request,
    reply_for, spawn_scripted, start_client, start_real_client, wait_connected,
    wait_provider_status, write_http,
};
use raktar_client::{
    CatalogStreamEvent, ClientError, ConnectionClient, CreateProjectInput, CreateThreadInput,
    DeleteThreadInput, LocalAgentSettingsUpdate, MessageDelivery, PermissionMode, ProviderStatus,
    RenameThreadInput, SendMessageInput, Subscription, ThreadStreamEvent, WorkStyle,
};
use raktar_wire::{
    CATALOG_CHANGE_THREAD_CHANGED, CATALOG_CHANGE_THREAD_REMOVED, CATALOG_ROW_ID_FIELD, Envelope,
    EnvelopeKind, ErrorPayload, ErrorReason, ErrorTag, PAYLOAD_FIELD_REQUIRED_SCOPE,
    RUN_CREATED_EVENT, RUN_UPDATED_EVENT, Scope, THREAD_DELETED_EVENT, THREAD_RENAMED_EVENT,
    encode_http,
};
use serde_json::{Map, Value, json};
use tokio_tungstenite::tungstenite::Message;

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

fn workspace_folder(server: &common::RunningServer, name: &str) -> String {
    let folder = server.home().join(name);
    std::fs::create_dir_all(&folder).expect("create workspace folder");
    folder.to_string_lossy().into_owned()
}

fn setup_thread(server: &common::RunningServer, client: &ConnectionClient) {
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
                "wait-cancel".to_string(),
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
            permission_mode: PermissionMode::Unrestricted,
            work_style: WorkStyle::NormalWork,
            first_message: None,
        },
    ))
    .expect("create thread");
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

fn write_forbidden_scope(stream: &mut TcpStream, request: &Envelope) {
    let mut details = Map::new();
    details.insert(
        PAYLOAD_FIELD_REQUIRED_SCOPE.to_string(),
        Value::String("state-operate".to_string()),
    );
    let payload = ErrorPayload::new(
        ErrorTag::ScopeDenied,
        "the session lacks the required scope",
    )
    .with_details(details);
    let envelope = Envelope::new(
        EnvelopeKind::Error,
        request.id.clone(),
        request.name.clone(),
        serde_json::to_value(payload).expect("scope payload"),
    )
    .expect("error envelope");
    let body = encode_http(&envelope).expect("encode error");
    let head = format!(
        "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).expect("write head");
    stream.write_all(&body).expect("write body");
    stream.flush().expect("flush body");
}

fn handle_read_only_stream(mut stream: TcpStream) {
    let line = peek_request_line(&stream);
    if line.starts_with("GET /v1/socket") {
        let mut ws = accept_websocket(stream);
        let _ = accept_environment_handshake(&mut ws);
        while let Ok(frame) = ws.read() {
            if matches!(frame, Message::Close(_)) {
                break;
            }
        }
        return;
    }
    if answer_environment_card(&mut stream, common::CARD_IDENTITY) {
        return;
    }
    let request = read_http_request(&mut stream);
    match request.name.as_str() {
        "session-start" => {
            let body = reply_for(
                &request,
                json!({
                    "session_token": SESSION_TEXT,
                    "scopes": ["state-read"],
                    "expires_at": TIMESTAMP_TEXT,
                }),
            );
            write_http(&mut stream, &body);
        }
        "connection-pass" => {
            let body = reply_for(
                &request,
                json!({"pass": PASS_TEXT, "expires_at": TIMESTAMP_TEXT}),
            );
            write_http(&mut stream, &body);
        }
        _ => write_forbidden_scope(&mut stream, &request),
    }
}

#[test]
fn d14_scope_denied_maps_to_error_tag_for_rename_and_delete() {
    let base = spawn_scripted(handle_read_only_stream);
    let (client, updates) = start_client(base);
    wait_connected(&updates);

    let rename_err = block_on(client.rename_thread("cmd-rn-scope", rename_input(THREAD_ID, "New")))
        .expect_err("rename without state-operate must fail");
    let rename_refusal = rename_err.refusal().expect("rename refusal");
    assert_eq!(rename_refusal.tag, ErrorTag::ScopeDenied);
    assert_eq!(rename_refusal.required_scope, Some(Scope::StateOperate));

    let delete_err = block_on(client.delete_thread("cmd-dl-scope", delete_input(THREAD_ID)))
        .expect_err("delete without state-operate must fail");
    let delete_refusal = delete_err.refusal().expect("delete refusal");
    assert_eq!(delete_refusal.tag, ErrorTag::ScopeDenied);
    assert_eq!(delete_refusal.required_scope, Some(Scope::StateOperate));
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
