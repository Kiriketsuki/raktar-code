mod common;
mod engine_support;

use engine_support::{
    BASE_SECONDS, assert_error, command_payload, command_response, expect_frame, open_socket,
    project_payload, record_provider, rig_session, seed_provider, send_payload, spawn_rig,
    subscribe, thread_payload, wait_for_update, workspace_folder,
};
use raktar_core::{LOCAL_PROVIDER_ID, ProviderCheckResult, THREAD_STATUS_IDLE};
use raktar_wire::{
    CREATE_THREAD, EnvelopeKind, MARK_THREAD_UNREAD, PROJECT_CREATE, SEND_MESSAGE, STOP_THREAD,
    VISIT_THREAD,
};
use serde_json::json;

const STATE_OPERATE_SCOPE: &str = "state-operate";

fn scope_denied_scope(response: &common::http::Response) -> String {
    let envelope = assert_error(response, 403, "scope-denied");
    envelope["payload"]["details"]["required_scope"]
        .as_str()
        .expect("required scope")
        .to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b24_b25_scopes_are_checked_before_project_thread_message_and_stop_commands() {
    let rig = spawn_rig("engine-scopes").await;
    seed_provider(rig.system.handle()).await;
    let root = workspace_folder(&rig.home);
    let session = "read-only";
    rig.state
        .install_test_session(session, &["state-read"], BASE_SECONDS + 1_000)
        .await;
    let before = rig
        .system
        .handle()
        .decision_state()
        .await
        .expect("before state");
    let cases = [
        (
            "cmd-project-denied",
            PROJECT_CREATE,
            project_payload("project-denied", "Denied", &root),
        ),
        (
            "cmd-thread-denied",
            CREATE_THREAD,
            thread_payload("project-1", "thread-denied", "Denied"),
        ),
        (
            "cmd-send-denied",
            SEND_MESSAGE,
            send_payload("thread-1", "msg-denied", "Denied", "automatic"),
        ),
        (
            "cmd-stop-denied",
            STOP_THREAD,
            json!({"thread_id": "thread-1"}),
        ),
        (
            "cmd-visit-denied",
            VISIT_THREAD,
            json!({"thread_id": "thread-1", "visit_time": "2027-01-01T00:00:10Z"}),
        ),
        (
            "cmd-unread-denied",
            MARK_THREAD_UNREAD,
            json!({"thread_id": "thread-1"}),
        ),
    ];
    for (command_id, name, payload) in cases {
        let response = command_response(rig.port, session, command_id, name, payload);
        assert_eq!(scope_denied_scope(&response), STATE_OPERATE_SCOPE, "{name}");
    }
    let after = rig
        .system
        .handle()
        .decision_state()
        .await
        .expect("after state");
    assert_eq!(after, before);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a1_project_create_returns_record_catalog_entry_and_errors() {
    let rig = spawn_rig("engine-project").await;
    seed_provider(rig.system.handle()).await;
    let root = workspace_folder(&rig.home);
    let second_root = rig.home.path.join("second");
    std::fs::create_dir_all(&second_root).expect("create second folder");
    let second_root_text = second_root.to_string_lossy().into_owned();
    let session = rig_session(rig.port);
    let payload = command_payload(
        rig.port,
        &session,
        "cmd-project-1",
        PROJECT_CREATE,
        project_payload("project-1", "  Work Folder  ", &root),
    );
    assert!(payload["cursor"].as_i64().is_some_and(|cursor| cursor > 0));
    assert_eq!(payload["project"]["project_id"], "project-1");
    assert_eq!(payload["project"]["title"], "Work Folder");
    assert_eq!(payload["project"]["workspace_root"], root);
    assert!(payload["project"]["created_at"].is_string());
    assert!(payload["project"]["updated_at"].is_string());
    assert!(payload["project"]["deleted_at"].is_null());

    let mut client = open_socket(rig.port, &session);
    subscribe(&mut client, "catalog-sub", "catalog", json!({}));
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    let projects = snapshot.payload["projects"].as_array().expect("projects");
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0]["id"], "project-1");
    assert_eq!(projects[0]["title"], "Work Folder");

    let repeated = command_response(
        rig.port,
        &session,
        "cmd-project-1",
        PROJECT_CREATE,
        project_payload("project-1", "Other", &second_root_text),
    );
    assert_eq!(repeated.status, 200);
    assert_eq!(repeated.json()["payload"], payload);

    let too_long = "a".repeat(raktar_core::PROJECT_TITLE_MAX_CHARS + 1);
    let refused = command_response(
        rig.port,
        &session,
        "cmd-title-long",
        PROJECT_CREATE,
        project_payload("project-long", &too_long, &root),
    );
    assert_error(&refused, 400, "invalid-request");

    let taken = command_response(
        rig.port,
        &session,
        "cmd-root-taken",
        PROJECT_CREATE,
        project_payload("project-2", "Second", &root),
    );
    let taken_envelope = assert_error(&taken, 409, "conflict");
    assert_eq!(
        taken_envelope["payload"]["details"]["reason"],
        "project-workspace-root-taken"
    );

    let duplicate = command_response(
        rig.port,
        &session,
        "cmd-duplicate",
        PROJECT_CREATE,
        project_payload("project-1", "Duplicate", &second_root_text),
    );
    let duplicate_envelope = assert_error(&duplicate, 409, "conflict");
    assert!(
        duplicate_envelope["payload"]["details"]["reason"]
            .as_str()
            .is_some_and(|reason| !reason.is_empty())
    );
    let repeated = command_response(
        rig.port,
        &session,
        "cmd-duplicate",
        PROJECT_CREATE,
        project_payload("project-1", "Other", &second_root_text),
    );
    assert_eq!(repeated.status, duplicate.status);
    assert_eq!(repeated.json(), duplicate.json());

    let state = rig.system.handle().decision_state().await.expect("state");
    assert_eq!(state.projects().len(), 1);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a1_create_thread_reply_and_errors_map_to_wire_answers() {
    let rig = spawn_rig("engine-thread").await;
    seed_provider(rig.system.handle()).await;
    let root = workspace_folder(&rig.home);
    let session = rig_session(rig.port);
    command_payload(
        rig.port,
        &session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload("project-1", "Project", &root),
    );
    let payload = command_payload(
        rig.port,
        &session,
        "cmd-thread",
        CREATE_THREAD,
        thread_payload("project-1", "thread-1", "  First thread  "),
    );
    assert_eq!(payload["thread_id"], "thread-1");
    assert_eq!(payload["repeat"], false);
    assert!(payload["cursor"].as_i64().is_some_and(|cursor| cursor > 0));
    assert_eq!(payload["projection"]["thread"]["thread_id"], "thread-1");
    assert_eq!(payload["projection"]["thread"]["title"], "First thread");
    assert_eq!(
        payload["projection"]["thread"]["status"],
        THREAD_STATUS_IDLE
    );
    assert_eq!(
        payload["projection"]["thread"]["provider"],
        LOCAL_PROVIDER_ID
    );
    assert_eq!(payload["projection"]["runs"], json!([]));
    assert_eq!(payload["projection"]["items"], json!([]));

    let repeated = command_payload(
        rig.port,
        &session,
        "cmd-thread",
        CREATE_THREAD,
        thread_payload("project-1", "thread-1", "Other"),
    );
    assert_eq!(repeated["thread_id"], "thread-1");
    assert_eq!(repeated["repeat"], true);

    let generated = command_payload(
        rig.port,
        &session,
        "cmd-thread-generated",
        CREATE_THREAD,
        json!({
            "project_id": "project-1",
            "title": "Generated",
            "provider_id": LOCAL_PROVIDER_ID,
            "model": "default",
            "permission_mode": "unrestricted",
            "work_style": "normal_work",
        }),
    );
    assert!(
        generated["thread_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
    );

    let bad_project = command_response(
        rig.port,
        &session,
        "cmd-bad-project",
        CREATE_THREAD,
        thread_payload("missing-project", "thread-bad-project", "Bad"),
    );
    let bad_project_envelope = assert_error(&bad_project, 404, "not-found");
    assert_eq!(
        bad_project_envelope["payload"]["details"]["reason"],
        "unknown-project"
    );

    let duplicate = command_response(
        rig.port,
        &session,
        "cmd-duplicate",
        CREATE_THREAD,
        thread_payload("project-1", "thread-1", "Duplicate"),
    );
    let duplicate_envelope = assert_error(&duplicate, 409, "conflict");
    assert_eq!(
        duplicate_envelope["payload"]["details"]["reason"],
        "thread-exists"
    );

    let blank_title = command_response(
        rig.port,
        &session,
        "cmd-blank",
        CREATE_THREAD,
        thread_payload("project-1", "thread-blank", "   "),
    );
    assert_error(&blank_title, 400, "invalid-request");

    let unknown_provider = command_response(
        rig.port,
        &session,
        "cmd-unknown-provider",
        CREATE_THREAD,
        json!({
            "project_id": "project-1",
            "title": "Unknown provider",
            "provider_id": "missing-provider",
            "model": "default",
            "permission_mode": "unrestricted",
            "work_style": "normal_work",
        }),
    );
    let unknown_envelope = assert_error(&unknown_provider, 404, "not-found");
    assert_eq!(
        unknown_envelope["payload"]["details"]["reason"],
        "unknown-provider"
    );

    let state = rig
        .system
        .handle()
        .decision_state()
        .await
        .expect("state before disable");
    assert_eq!(state.threads().count(), 2);
    let deleted = rig
        .system
        .handle()
        .delete_thread("cmd-delete-thread", "thread-1")
        .await
        .expect("delete thread");
    assert!(matches!(
        deleted.outcome,
        raktar_server::command_task::CommandOutcome::Accepted { .. }
    ));
    let deleted_duplicate = command_response(
        rig.port,
        &session,
        "cmd-deleted-thread",
        CREATE_THREAD,
        thread_payload("project-1", "thread-1", "Deleted duplicate"),
    );
    let deleted_envelope = assert_error(&deleted_duplicate, 409, "conflict");
    assert_eq!(
        deleted_envelope["payload"]["details"]["reason"],
        "thread-exists"
    );
    record_provider(
        rig.system.handle(),
        "cmd-disabled-provider",
        ProviderCheckResult::Disabled,
    )
    .await;
    let disabled = command_response(
        rig.port,
        &session,
        "cmd-disabled",
        CREATE_THREAD,
        thread_payload("project-1", "thread-disabled", "Disabled provider"),
    );
    let disabled_envelope = assert_error(&disabled, 409, "conflict");
    assert_eq!(
        disabled_envelope["payload"]["details"]["reason"],
        "provider-disabled"
    );
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a3_send_message_reply_limits_two_unit_characters_and_errors() {
    let rig = spawn_rig("engine-send").await;
    seed_provider(rig.system.handle()).await;
    let root = workspace_folder(&rig.home);
    let session = rig_session(rig.port);
    command_payload(
        rig.port,
        &session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload("project-1", "Project", &root),
    );
    for (command_id, thread_id) in [
        ("cmd-thread-1", "thread-1"),
        ("cmd-thread-2", "thread-2"),
        ("cmd-thread-3", "thread-3"),
    ] {
        command_payload(
            rig.port,
            &session,
            command_id,
            CREATE_THREAD,
            thread_payload("project-1", thread_id, thread_id),
        );
    }
    let too_long = "a".repeat(120_001);
    let overlong = command_response(
        rig.port,
        &session,
        "cmd-too-long",
        SEND_MESSAGE,
        send_payload("thread-1", "msg-too-long", &too_long, "automatic"),
    );
    assert_error(&overlong, 400, "invalid-request");
    let state = rig.system.handle().decision_state().await.expect("state");
    assert_eq!(
        state
            .runs()
            .filter(|run| run.thread_id == "thread-1")
            .count(),
        0
    );

    let at_limit = "a".repeat(120_000);
    let sent = command_payload(
        rig.port,
        &session,
        "cmd-send-limit",
        SEND_MESSAGE,
        send_payload("thread-1", "msg-limit", &at_limit, "automatic"),
    );
    assert!(sent["cursor"].as_i64().is_some());
    assert_eq!(sent.as_object().map(|object| object.len()), Some(1));

    let emoji = "😀".repeat(60_000);
    let two_units = command_payload(
        rig.port,
        &session,
        "cmd-send-emoji",
        SEND_MESSAGE,
        send_payload("thread-2", "msg-emoji", &emoji, "automatic"),
    );
    assert!(two_units["cursor"].as_i64().is_some());
    let emoji_over = format!("{}a", "😀".repeat(60_000));
    let refused_emoji = command_response(
        rig.port,
        &session,
        "cmd-send-emoji-over",
        SEND_MESSAGE,
        send_payload("thread-2", "msg-emoji-over", &emoji_over, "automatic"),
    );
    assert_error(&refused_emoji, 400, "invalid-request");

    let missing_thread = command_response(
        rig.port,
        &session,
        "cmd-send-missing",
        SEND_MESSAGE,
        send_payload("missing-thread", "msg-missing", "Hello", "automatic"),
    );
    let missing_envelope = assert_error(&missing_thread, 404, "not-found");
    assert_eq!(
        missing_envelope["payload"]["details"]["reason"],
        "unknown-thread"
    );

    let repeated_id = command_response(
        rig.port,
        &session,
        "cmd-send-again",
        SEND_MESSAGE,
        send_payload("thread-3", "msg-limit", "Other", "automatic"),
    );
    let repeated_envelope = assert_error(&repeated_id, 409, "conflict");
    assert_eq!(
        repeated_envelope["payload"]["details"]["reason"],
        "conflict"
    );

    let repeat = command_payload(
        rig.port,
        &session,
        "cmd-send-limit",
        SEND_MESSAGE,
        send_payload("thread-1", "msg-limit", "ignored", "queue"),
    );
    assert_eq!(repeat, sent);

    let bad_delivery = command_response(
        rig.port,
        &session,
        "cmd-send-bad-delivery",
        SEND_MESSAGE,
        send_payload("thread-3", "msg-bad-delivery", "Hello", "later"),
    );
    assert_error(&bad_delivery, 400, "invalid-request");
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a3_create_thread_with_first_message_and_overlong_creates_no_thread() {
    let rig = spawn_rig("engine-first-message").await;
    seed_provider(rig.system.handle()).await;
    let root = workspace_folder(&rig.home);
    let session = rig_session(rig.port);
    command_payload(
        rig.port,
        &session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload("project-1", "Project", &root),
    );
    let mut payload = thread_payload("project-1", "thread-first", "First thread");
    payload["first_message"] = json!({
        "text": "Hello first",
        "message_id": "first-message",
    });
    let created = command_payload(
        rig.port,
        &session,
        "cmd-first",
        CREATE_THREAD,
        payload.clone(),
    );
    assert_eq!(created["thread_id"], "thread-first");
    assert_eq!(created["projection"]["thread"]["status"], "starting");
    let runs = created["projection"]["runs"].as_array().expect("runs");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["status"], "starting");
    let items = created["projection"]["items"].as_array().expect("items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["item_id"], "first-message");
    assert_eq!(items[0]["body"]["text"], "Hello first");

    let repeated = command_payload(rig.port, &session, "cmd-first", CREATE_THREAD, payload);
    assert_eq!(repeated["repeat"], true);
    assert_eq!(repeated["thread_id"], "thread-first");

    let mut overlong_payload = thread_payload("project-1", "thread-overlong", "Overlong");
    overlong_payload["first_message"] = json!({
        "text": "a".repeat(120_001),
        "message_id": "overlong-message",
    });
    let refused = command_response(
        rig.port,
        &session,
        "cmd-overlong",
        CREATE_THREAD,
        overlong_payload,
    );
    assert_error(&refused, 400, "invalid-request");
    let mut client = open_socket(rig.port, &session);
    subscribe(&mut client, "catalog-sub", "catalog", json!({}));
    let snapshot = expect_frame(&mut client);
    let threads = snapshot.payload["threads"].as_array().expect("threads");
    let ids: Vec<&str> = threads
        .iter()
        .filter_map(|row| row["id"].as_str())
        .collect();
    assert_eq!(ids, vec!["thread-first"]);

    let mut used_id_payload = thread_payload("project-1", "thread-used-message", "Used message");
    used_id_payload["first_message"] = json!({
        "text": "Hello again",
        "message_id": "first-message",
    });
    let used = command_response(
        rig.port,
        &session,
        "cmd-used-message",
        CREATE_THREAD,
        used_id_payload,
    );
    assert_error(&used, 409, "conflict");
    let state = rig.system.handle().decision_state().await.expect("state");
    assert!(state.thread("thread-overlong").is_none());
    assert!(state.thread("thread-used-message").is_none());
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a7_stop_thread_with_and_without_scope_and_with_no_active_run() {
    let rig = spawn_rig("engine-stop").await;
    seed_provider(rig.system.handle()).await;
    let root = workspace_folder(&rig.home);
    let session = rig_session(rig.port);
    command_payload(
        rig.port,
        &session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload("project-1", "Project", &root),
    );
    command_payload(
        rig.port,
        &session,
        "cmd-thread",
        CREATE_THREAD,
        thread_payload("project-1", "thread-1", "Thread"),
    );
    rig.state
        .install_test_session("read-only", &["state-read"], BASE_SECONDS + 1_000)
        .await;
    let denied = command_response(
        rig.port,
        "read-only",
        "cmd-stop-denied",
        STOP_THREAD,
        json!({"thread_id": "thread-1"}),
    );
    assert_eq!(scope_denied_scope(&denied), STATE_OPERATE_SCOPE);
    let session = rig_session(rig.port);

    let before = rig.system.handle().decision_state().await.expect("before");
    let payload = command_payload(
        rig.port,
        &session,
        "cmd-stop-idle",
        STOP_THREAD,
        json!({"thread_id": "thread-1"}),
    );
    assert!(payload["cursor"].as_i64().is_some());
    assert_eq!(payload.as_object().map(|object| object.len()), Some(1));
    let after = rig.system.handle().decision_state().await.expect("after");
    assert_eq!(after.runs().count(), before.runs().count());
    assert_eq!(
        after
            .thread("thread-1")
            .map(|thread| thread.status.as_str()),
        Some(THREAD_STATUS_IDLE)
    );

    let missing = command_response(
        rig.port,
        &session,
        "cmd-stop-missing",
        STOP_THREAD,
        json!({"thread_id": "missing-thread"}),
    );
    let missing_envelope = assert_error(&missing, 404, "not-found");
    assert_eq!(
        missing_envelope["payload"]["details"]["reason"],
        "unknown-thread"
    );
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b210_a47_catalog_update_location_is_retired_then_active_after_message() {
    let rig = spawn_rig("engine-catalog-location").await;
    seed_provider(rig.system.handle()).await;
    let root = workspace_folder(&rig.home);
    let session = rig_session(rig.port);
    command_payload(
        rig.port,
        &session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload("project-1", "Project", &root),
    );
    command_payload(
        rig.port,
        &session,
        "cmd-thread",
        CREATE_THREAD,
        thread_payload("project-1", "thread-1", "Thread"),
    );
    let mut client = open_socket(rig.port, &session);
    subscribe(&mut client, "catalog-sub", "catalog", json!({}));
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    assert_eq!(snapshot.payload["threads"][0]["id"], "thread-1");

    let replied = rig
        .system
        .handle()
        .retire_thread("cmd-retire", "thread-1")
        .await
        .expect("retire");
    assert!(matches!(
        replied.outcome,
        raktar_server::command_task::CommandOutcome::Accepted { .. }
    ));
    let retired = wait_for_update(&mut client, "catalog", |payload| {
        payload["change"]["location"] == "retired"
    });
    assert_eq!(retired.payload["change"]["location"], "retired");
    assert_eq!(retired.payload["change"]["record"]["id"], "thread-1");
    assert_eq!(retired.payload["change"]["record"]["retired"], true);

    let renamed = rig
        .system
        .handle()
        .rename_thread("cmd-rename", "thread-1", "Renamed retired")
        .await
        .expect("rename");
    assert!(matches!(
        renamed.outcome,
        raktar_server::command_task::CommandOutcome::Accepted { .. }
    ));
    let renamed_update = wait_for_update(&mut client, "catalog", |payload| {
        payload["change"]["location"] == "retired"
            && payload["change"]["record"]["title"] == "Renamed retired"
    });
    assert_eq!(renamed_update.payload["change"]["location"], "retired");

    let sent = command_payload(
        rig.port,
        &session,
        "cmd-send",
        SEND_MESSAGE,
        send_payload("thread-1", "msg-1", "Back again", "automatic"),
    );
    assert!(sent["cursor"].as_i64().is_some());
    let active = wait_for_update(&mut client, "catalog", |payload| {
        payload["change"]["location"] == "active"
    });
    assert_eq!(active.payload["change"]["location"], "active");
    assert_eq!(active.payload["change"]["record"]["id"], "thread-1");
    assert_eq!(active.payload["change"]["record"]["retired"], false);
    rig.shutdown().await;
}
