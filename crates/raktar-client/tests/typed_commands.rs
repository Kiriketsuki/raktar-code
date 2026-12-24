//! Typed command calls against the real server on loopback. Issue #471.

mod common;

use std::time::{Duration, Instant};

use common::{block_on, fake_agent_path, start_real_client, wait_provider_status};
use raktar_client::{
    AnswerApprovalRequestInput, AnswerApprovalRequestReply, ApprovalDecision, CheckRequestInput,
    ConnectionClient, CreateProjectInput, CreateThreadInput, CreateThreadReply, EmergencyStopInput,
    EmergencyStopOutcome, EmergencyStopReply, LocalAgentSettingsUpdate, LocalAgentVariable,
    MessageDelivery, PermissionMode, ProviderStatus, SendMessageInput,
    SetThreadPermissionModeInput, SetThreadPermissionModeReply, StopThreadInput, Subscription,
    ThreadStreamEvent, WorkStyle,
};
use raktar_wire::{ErrorReason, ErrorTag};

const LOCAL_PROVIDER_ID: &str = "local-acp";
const MODEL: &str = "default";
const THREAD_INPUT_LIMIT_MESSAGE: &str = "thread input is outside its limit";
const MESSAGE_ID_CONFLICT_MESSAGE: &str = "the message id already exists";
const UNKNOWN_REQUEST_MESSAGE: &str = "the approval request was not found";
const REQUEST_ENDED_MESSAGE: &str = "the approval request has ended";
const APPROVAL_WAIT: Duration = Duration::from_secs(15);

fn workspace_folder(server: &common::RunningServer, name: &str) -> String {
    let folder = server.home().join(name);
    std::fs::create_dir_all(&folder).expect("create workspace folder");
    folder.to_string_lossy().into_owned()
}

fn project_input(project_id: &str, title: &str, root: &str) -> CreateProjectInput {
    CreateProjectInput {
        project_id: project_id.to_string(),
        title: title.to_string(),
        workspace_root: root.to_string(),
        create_folder: false,
    }
}

fn create_project(client: &ConnectionClient, root: &str) {
    block_on(client.create_project("cmd-project", project_input("project-1", "Project", root)))
        .expect("create project");
}

fn thread_input(project_id: &str, thread_id: &str, title: &str) -> CreateThreadInput {
    CreateThreadInput {
        thread_id: Some(thread_id.to_string()),
        project_id: project_id.to_string(),
        title: title.to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        model: MODEL.to_string(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::NormalWork,
        first_message: None,
    }
}

fn create_thread(client: &ConnectionClient, thread_id: &str) {
    let command_id = format!("cmd-thread-{thread_id}");
    block_on(client.create_thread(&command_id, thread_input("project-1", thread_id, thread_id)))
        .expect("create thread");
}

#[test]
fn project_create_call_creates_and_refuses_a_duplicate_id() {
    let (server, client) = start_real_client("typed-project");
    let root = workspace_folder(&server, "workspace");
    let other = workspace_folder(&server, "other");
    let created = block_on(
        client.create_project("cmd-project", project_input("project-1", "  Work  ", &root)),
    )
    .expect("create project");
    assert!(created.cursor > 0);
    assert_eq!(created.project.project_id, "project-1");
    assert_eq!(created.project.title, "Work");
    assert_eq!(created.project.workspace_root, root);
    assert!(created.project.deleted_at.is_none());

    let repeated =
        block_on(client.create_project("cmd-project", project_input("project-1", "Other", &other)))
            .expect("repeat project create");
    assert_eq!(repeated, created);

    let error = block_on(client.create_project(
        "cmd-project-duplicate",
        project_input("project-1", "Duplicate", &other),
    ))
    .expect_err("duplicate project id must be refused");
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::Conflict);
    assert_eq!(refusal.reason, Some(ErrorReason::ProjectExists));
    client.shutdown().expect("shutdown");
}

#[test]
fn create_thread_call_creates_repeats_and_maps_refusals() {
    let (server, client) = start_real_client("typed-thread");
    let root = workspace_folder(&server, "workspace");
    create_project(&client, &root);
    let created: CreateThreadReply = block_on(client.create_thread(
        "cmd-thread-1",
        thread_input("project-1", "thread-1", "First thread"),
    ))
    .expect("create thread");
    assert!(created.cursor > 0);
    assert_eq!(created.thread_id, "thread-1");
    assert!(!created.repeat);
    assert_eq!(created.projection["thread"]["thread_id"], "thread-1");

    let repeated = block_on(client.create_thread(
        "cmd-thread-1",
        thread_input("project-1", "thread-1", "Other"),
    ))
    .expect("repeat create thread");
    assert!(repeated.repeat);
    assert_eq!(repeated.thread_id, "thread-1");
    assert_eq!(repeated.projection, created.projection);

    let error = block_on(client.create_thread(
        "cmd-thread-bad-project",
        thread_input("missing-project", "thread-bad-project", "Bad"),
    ))
    .expect_err("unknown project must be refused");
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::NotFound);
    assert_eq!(refusal.reason, Some(ErrorReason::UnknownProject));

    let first_error = block_on(client.create_thread(
        "cmd-thread-refused",
        thread_input("project-1", "thread-refused", "   "),
    ))
    .expect_err("blank title must be refused");
    let first_refusal = first_error.refusal().expect("server refusal");
    assert_eq!(first_refusal.tag, ErrorTag::InvalidRequest);
    assert_eq!(first_refusal.reason, Some(ErrorReason::InvalidRequest));
    assert_eq!(first_error.message(), THREAD_INPUT_LIMIT_MESSAGE);
    let repeated_error = block_on(client.create_thread(
        "cmd-thread-refused",
        thread_input("project-1", "thread-refused", "Valid title"),
    ))
    .expect_err("repeat refused thread command");
    assert_eq!(repeated_error.message(), first_error.message());
    assert_eq!(repeated_error.refusal(), Some(first_refusal));

    let disabled = block_on(client.update_local_agent_settings(
        "cmd-disable-agent",
        LocalAgentSettingsUpdate {
            enabled: false,
            display_name: None,
            executable: String::new(),
            arguments: Vec::new(),
            environment_variables: Vec::new(),
        },
    ))
    .expect("disable local agent");
    assert!(!disabled.settings.enabled);
    wait_provider_status(&client, ProviderStatus::Disabled);
    let error = block_on(client.create_thread(
        "cmd-thread-disabled",
        thread_input("project-1", "thread-disabled", "Disabled"),
    ))
    .expect_err("disabled provider must be refused");
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::Conflict);
    assert_eq!(refusal.reason, Some(ErrorReason::ProviderDisabled));
    client.shutdown().expect("shutdown");
}

#[test]
fn send_message_and_stop_thread_calls_use_delivery_and_map_refusals() {
    let (server, client) = start_real_client("typed-message");
    let root = workspace_folder(&server, "workspace");
    create_project(&client, &root);
    create_thread(&client, "thread-1");
    create_thread(&client, "thread-2");
    create_thread(&client, "thread-3");
    let deliveries = [
        (
            "cmd-send-auto",
            "message-auto",
            "thread-1",
            MessageDelivery::Automatic,
        ),
        (
            "cmd-send-queue",
            "message-queue",
            "thread-2",
            MessageDelivery::Queue,
        ),
        (
            "cmd-send-steer",
            "message-steer",
            "thread-3",
            MessageDelivery::Steer,
        ),
    ];
    for (command_id, message_id, thread_id, delivery) in deliveries {
        let reply = block_on(client.send_message(
            command_id,
            SendMessageInput {
                thread_id: thread_id.to_string(),
                message_id: message_id.to_string(),
                text: "Hello".to_string(),
                delivery,
            },
        ))
        .expect("send message");
        assert!(reply.cursor > 0);
    }
    let stopped = block_on(client.stop_thread(
        "cmd-stop",
        StopThreadInput {
            thread_id: "thread-1".to_string(),
        },
    ))
    .expect("stop thread");
    assert!(stopped.cursor > 0);

    let error = block_on(client.send_message(
        "cmd-send-unknown",
        SendMessageInput {
            thread_id: "missing-thread".to_string(),
            message_id: "message-missing".to_string(),
            text: "Hello".to_string(),
            delivery: MessageDelivery::Automatic,
        },
    ))
    .expect_err("unknown thread must be refused");
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::NotFound);
    assert_eq!(refusal.reason, Some(ErrorReason::UnknownThread));

    let too_long = "a".repeat(120_001);
    let error = block_on(client.send_message(
        "cmd-send-long",
        SendMessageInput {
            thread_id: "thread-1".to_string(),
            message_id: "message-long".to_string(),
            text: too_long,
            delivery: MessageDelivery::Automatic,
        },
    ))
    .expect_err("text over the limit must be refused");
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::InvalidRequest);
    assert_eq!(refusal.reason, Some(ErrorReason::InvalidRequest));
    let repeated_error = block_on(client.send_message(
        "cmd-send-long",
        SendMessageInput {
            thread_id: "thread-1".to_string(),
            message_id: "message-long".to_string(),
            text: "Other text".to_string(),
            delivery: MessageDelivery::Queue,
        },
    ))
    .expect_err("repeat refused send message");
    assert_eq!(repeated_error.message(), error.message());
    assert_eq!(repeated_error.refusal(), Some(refusal));

    let error = block_on(client.stop_thread(
        "cmd-stop-unknown",
        StopThreadInput {
            thread_id: "missing-thread".to_string(),
        },
    ))
    .expect_err("unknown thread stop must be refused");
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::NotFound);
    assert_eq!(refusal.reason, Some(ErrorReason::UnknownThread));
    client.shutdown().expect("shutdown");
}

#[test]
fn b27_b45_e8_emergency_stop_call_returns_released_and_refuses_superseded() {
    let (server, client) = start_real_client("typed-emergency-stop");
    let root = workspace_folder(&server, "workspace");
    create_project(&client, &root);
    create_thread(&client, "thread-1");
    let reply: EmergencyStopReply = block_on(client.emergency_stop(
        "cmd-emergency",
        EmergencyStopInput {
            thread_id: "thread-1".to_string(),
            run_id: None,
        },
    ))
    .expect("emergency stop");
    assert!(reply.cursor > 0);
    assert_eq!(reply.outcome, EmergencyStopOutcome::Released);
    assert!(reply.shared_thread_ids.is_empty());

    let error = block_on(client.emergency_stop(
        "cmd-emergency-superseded",
        EmergencyStopInput {
            thread_id: "thread-1".to_string(),
            run_id: Some("missing-run".to_string()),
        },
    ))
    .expect_err("run id that is not the target must be refused");
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::Conflict);
    assert_eq!(
        refusal.reason,
        Some(ErrorReason::Other("superseded".to_string()))
    );
    client.shutdown().expect("shutdown");
}

#[test]
fn send_message_with_existing_id_maps_conflict_reason() {
    let (server, client) = start_real_client("typed-message-conflict");
    let root = workspace_folder(&server, "workspace");
    create_project(&client, &root);
    create_thread(&client, "thread-1");
    block_on(client.send_message(
        "cmd-send-first",
        SendMessageInput {
            thread_id: "thread-1".to_string(),
            message_id: "message-1".to_string(),
            text: "Hello".to_string(),
            delivery: MessageDelivery::Automatic,
        },
    ))
    .expect("first message");
    let error = block_on(client.send_message(
        "cmd-send-duplicate",
        SendMessageInput {
            thread_id: "thread-1".to_string(),
            message_id: "message-1".to_string(),
            text: "Again".to_string(),
            delivery: MessageDelivery::Queue,
        },
    ))
    .expect_err("duplicate message id must be refused");
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::Conflict);
    assert_eq!(refusal.reason, Some(ErrorReason::Conflict));
    assert_eq!(error.message(), MESSAGE_ID_CONFLICT_MESSAGE);
    client.shutdown().expect("shutdown");
}

#[test]
fn b125_b122_set_thread_permission_mode_call_sets_and_refuses_unknown_thread() {
    let (server, client) = start_real_client("typed-permission-mode");
    let root = workspace_folder(&server, "workspace");
    create_project(&client, &root);
    create_thread(&client, "thread-1");
    let reply: SetThreadPermissionModeReply = block_on(client.set_thread_permission_mode(
        "cmd-mode",
        SetThreadPermissionModeInput {
            thread_id: "thread-1".to_string(),
            permission_mode: PermissionMode::AskFirst,
        },
    ))
    .expect("set thread permission mode");
    assert!(reply.cursor > 0);

    let error = block_on(client.set_thread_permission_mode(
        "cmd-mode-missing",
        SetThreadPermissionModeInput {
            thread_id: "missing-thread".to_string(),
            permission_mode: PermissionMode::Unrestricted,
        },
    ))
    .expect_err("unknown thread must be refused");
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::NotFound);
    assert_eq!(refusal.reason, Some(ErrorReason::UnknownThread));
    client.shutdown().expect("shutdown");
}

#[test]
fn answer_approval_request_maps_unknown_request_reason() {
    let (server, client) = start_real_client("typed-answer-unknown");
    let root = workspace_folder(&server, "workspace");
    create_project(&client, &root);
    create_thread(&client, "thread-1");
    let error = block_on(client.answer_approval_request(
        "cmd-answer-unknown",
        AnswerApprovalRequestInput {
            thread_id: "thread-1".to_string(),
            request_id: "missing-request".to_string(),
            decision: ApprovalDecision::Approve,
        },
    ))
    .expect_err("unknown request must be refused");
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::NotFound);
    assert_eq!(refusal.reason, Some(ErrorReason::UnknownRequest));
    assert_eq!(error.message(), UNKNOWN_REQUEST_MESSAGE);
    client.shutdown().expect("shutdown");
}

#[test]
fn local_agent_settings_call_redacts_sensitive_values_and_refuses_bad_names() {
    let (_server, client) = start_real_client("typed-settings");
    let secret = "typed-settings-secret-value";
    let saved = block_on(client.update_local_agent_settings(
        "cmd-settings",
        LocalAgentSettingsUpdate {
            enabled: true,
            display_name: Some("Local Agent".to_string()),
            executable: String::new(),
            arguments: Vec::new(),
            environment_variables: vec![
                LocalAgentVariable::plain("MODE", "work"),
                LocalAgentVariable::sensitive("API_TOKEN", secret),
            ],
        },
    ))
    .expect("save settings");
    assert!(saved.cursor > 0);
    assert_eq!(saved.settings.provider_id, LOCAL_PROVIDER_ID);
    let plain = saved
        .settings
        .environment_variables
        .first()
        .expect("plain variable");
    assert_eq!(plain.name, "MODE");
    assert_eq!(plain.value.as_deref(), Some("work"));
    assert!(!plain.sensitive);
    assert!(!plain.redacted);
    let sensitive = saved
        .settings
        .environment_variables
        .get(1)
        .expect("sensitive variable");
    assert_eq!(sensitive.name, "API_TOKEN");
    assert_eq!(sensitive.value, None);
    assert!(sensitive.sensitive);
    assert!(sensitive.redacted);
    let reply_text = serde_json::to_string(&saved).expect("reply JSON");
    assert!(!reply_text.contains(secret));

    let redacted = block_on(client.update_local_agent_settings(
        "cmd-settings-redacted",
        LocalAgentSettingsUpdate {
            enabled: true,
            display_name: Some("Local Agent".to_string()),
            executable: String::new(),
            arguments: Vec::new(),
            environment_variables: vec![LocalAgentVariable::redacted("API_TOKEN")],
        },
    ))
    .expect("save redacted variable");
    let kept = redacted
        .settings
        .environment_variables
        .first()
        .expect("redacted variable");
    assert_eq!(kept.name, "API_TOKEN");
    assert_eq!(kept.value, None);
    assert!(kept.sensitive);
    assert!(kept.redacted);
    assert!(
        !serde_json::to_string(&redacted)
            .expect("reply JSON")
            .contains(secret)
    );

    let error = block_on(client.update_local_agent_settings(
        "cmd-settings-bad",
        LocalAgentSettingsUpdate {
            enabled: true,
            display_name: None,
            executable: String::new(),
            arguments: Vec::new(),
            environment_variables: vec![LocalAgentVariable::plain("1BAD", "value")],
        },
    ))
    .expect_err("bad variable name must be refused");
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::InvalidRequest);
    assert_eq!(refusal.reason, Some(ErrorReason::InvalidLocalAgentSettings));
    client.shutdown().expect("shutdown");
}

#[test]
fn check_request_call_sends_with_and_without_provider_id() {
    let (_server, client) = start_real_client("typed-check");
    let without_id =
        block_on(client.check_request("cmd-check", CheckRequestInput { provider_id: None }))
            .expect("check request without provider id");
    assert!(without_id.cursor > 0);
    let record = without_id
        .provider_records
        .first()
        .expect("provider record");
    assert_eq!(record.provider_id, LOCAL_PROVIDER_ID);

    let with_id = block_on(client.check_request(
        "cmd-check-local",
        CheckRequestInput {
            provider_id: Some(LOCAL_PROVIDER_ID.to_string()),
        },
    ))
    .expect("check request with provider id");
    assert_eq!(with_id.provider_records.len(), 1);

    let error = block_on(client.check_request(
        "cmd-check-unknown",
        CheckRequestInput {
            provider_id: Some("other-provider".to_string()),
        },
    ))
    .expect_err("unknown provider must be refused");
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::NotFound);
    assert_eq!(refusal.reason, Some(ErrorReason::UnknownProvider));
    client.shutdown().expect("shutdown");
}

#[test]
fn local_agent_settings_request_debug_hides_every_value() {
    let secret = "debug-secret-value";
    let plain_value = "debug-plain-value";
    let request = LocalAgentSettingsUpdate {
        enabled: true,
        display_name: Some("Local Agent".to_string()),
        executable: "agent-binary".to_string(),
        arguments: Vec::new(),
        environment_variables: vec![
            LocalAgentVariable::sensitive("API_TOKEN", secret),
            LocalAgentVariable::plain("MODE", plain_value),
            LocalAgentVariable::redacted("KEEP_TOKEN"),
        ],
    };
    let text = format!("{request:?}");
    assert!(!text.contains(secret));
    assert!(!text.contains(plain_value));
    assert!(text.contains("[redacted]"));
}

fn wait_pending_request(subscription: &mut Subscription<ThreadStreamEvent>) -> String {
    let deadline = Instant::now() + APPROVAL_WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for approval request"
        );
        let event = block_on(async {
            tokio::time::timeout(remaining, subscription.next())
                .await
                .expect("approval request wait")
                .expect("thread event")
        });
        match event {
            ThreadStreamEvent::Snapshot(snapshot) => {
                if let Some(request_id) = snapshot.projection["pending_requests"]
                    .as_array()
                    .and_then(|requests| requests.first())
                    .and_then(|request| request["request_id"].as_str())
                {
                    return request_id.to_string();
                }
            }
            ThreadStreamEvent::Update(update) => {
                if let Some(event) = &update.event
                    && event["type"] == "approval_request.pending"
                {
                    return event["payload"]["request_id"]
                        .as_str()
                        .expect("pending request id")
                        .to_string();
                }
            }
            ThreadStreamEvent::Error(payload) => {
                panic!("thread stream error: {}", payload.message);
            }
            ThreadStreamEvent::Closed => panic!("thread stream closed"),
            ThreadStreamEvent::Failed(error) => panic!("thread stream failed: {error}"),
            ThreadStreamEvent::Marker => {}
        }
    }
}

#[test]
fn answer_approval_request_call_answers_and_maps_refusals() {
    let (server, client) = start_real_client("typed-approval");
    let root = workspace_folder(&server, "workspace");
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let saved = block_on(client.update_local_agent_settings(
        "cmd-agent",
        LocalAgentSettingsUpdate {
            enabled: true,
            display_name: Some("Local Agent".to_string()),
            executable: binary,
            arguments: vec![
                "--turn-script".to_string(),
                "full".to_string(),
                "--models".to_string(),
                "default=Default".to_string(),
            ],
            environment_variables: Vec::new(),
        },
    ))
    .expect("save local agent");
    assert!(saved.cursor > 0);
    wait_provider_status(&client, ProviderStatus::Ready);
    create_project(&client, &root);
    let created = block_on(client.create_thread(
        "cmd-thread",
        CreateThreadInput {
            thread_id: Some("thread-1".to_string()),
            project_id: "project-1".to_string(),
            title: "Approval".to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            model: MODEL.to_string(),
            permission_mode: PermissionMode::AskFirst,
            work_style: WorkStyle::NormalWork,
            first_message: None,
        },
    ))
    .expect("create thread");
    assert_eq!(created.thread_id, "thread-1");
    let mut subscription = client
        .subscribe_thread("thread-1", None, false)
        .expect("subscribe thread");
    let sent = block_on(client.send_message(
        "cmd-send",
        SendMessageInput {
            thread_id: "thread-1".to_string(),
            message_id: "message-1".to_string(),
            text: "Run the scripted tool".to_string(),
            delivery: MessageDelivery::Automatic,
        },
    ))
    .expect("send message");
    assert!(sent.cursor > 0);
    let request_id = wait_pending_request(&mut subscription);
    let answered: AnswerApprovalRequestReply = block_on(client.answer_approval_request(
        "cmd-answer",
        AnswerApprovalRequestInput {
            thread_id: "thread-1".to_string(),
            request_id: request_id.clone(),
            decision: ApprovalDecision::Approve,
        },
    ))
    .expect("answer approval request");
    assert!(answered.cursor > 0);
    let error = block_on(client.answer_approval_request(
        "cmd-answer-again",
        AnswerApprovalRequestInput {
            thread_id: "thread-1".to_string(),
            request_id,
            decision: ApprovalDecision::Decline,
        },
    ))
    .expect_err("ended approval request must be refused");
    assert_eq!(error.message(), REQUEST_ENDED_MESSAGE);
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::Conflict);
    assert_eq!(refusal.reason, Some(ErrorReason::RequestEnded));
    assert_eq!(refusal.required_scope, None);
    client.shutdown().expect("shutdown");
}
