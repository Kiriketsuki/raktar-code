mod common;
mod provider_worker_support;
mod turn_support;

use std::fs;
use std::path::Path;
use std::time::Duration;

use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
    wait_log_line,
};
use raktar_core::{
    ACTIVITY_ITEM_TYPE_ERROR, DeliveryChoice, THREAD_STATUS_CANCELLED, THREAD_STATUS_COMPLETED,
    THREAD_STATUS_FAILED,
};
use raktar_server::command_task::{CommandSystem, RunCommandOutcome};
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_server::thread_parts::ThreadProjection;
use raktar_store::Store;

const TAG_FIELD: &str = "tag";
const MESSAGE_FIELD: &str = "message";
const MODEL_NOT_ADVERTISED_TAG: &str = "model-not-advertised";
const UNSTARTED_MODEL_B_MESSAGE: &str = "The agent does not offer model b. Choose another model.";
const HOLD_STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
const AGENT_REFUSED_DATA: &str = "model refused";
const SECRET_MODEL_ID: &str = "m-514 sk-sec514 Bearer tok514 https://u:p@h.test/m?q#f";
const SECRET_TOKENS: [&str; 6] = ["sk-sec514", "tok514", "u:p", "?q", "#f", AGENT_REFUSED_DATA];

async fn failed_turn_error(
    rig: &WorkerRig,
    command_id: &str,
    message_id: &str,
    text: &str,
) -> (String, String, Option<String>) {
    let handle = rig.system.handle();
    let run_id = turn_support::send_run_id(
        &handle,
        command_id,
        "thread-1",
        message_id,
        text,
        DeliveryChoice::Automatic,
    )
    .await;
    let projection =
        turn_support::wait_run_status(rig, "thread-1", &run_id, THREAD_STATUS_FAILED).await;
    let run = projection
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .expect("failed run");
    assert_eq!(run.status, THREAD_STATUS_FAILED);
    assert_eq!(projection.thread.status, THREAD_STATUS_FAILED);
    let item = projection
        .items
        .iter()
        .find(|item| {
            item.item_type == ACTIVITY_ITEM_TYPE_ERROR
                && item.run_id.as_deref() == Some(run_id.as_str())
        })
        .expect("error item");
    let tag = turn_support::body_text(item, TAG_FIELD)
        .expect("error tag")
        .to_owned();
    let message = turn_support::body_text(item, MESSAGE_FIELD)
        .expect("error message")
        .to_owned();
    let code = turn_support::body_text(item, "code").map(str::to_owned);
    (tag, message, code)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A3 and E2. A missing agent program gives the thread an error item with a reason.
async fn spec05_a3_e2_missing_agent_program_fails_turn_with_reason() {
    let rig = start_rig("turn-missing-agent", fast_config()).await;
    let missing = rig.workspace.join("missing-agent.exe");
    save_agent(&rig, "cmd-agent", agent_settings(&missing, &args(&[]))).await;
    turn_support::seed_ready(&rig, "project-1", "thread-1").await;
    let (tag, message, _) = failed_turn_error(&rig, "cmd-send-1", "message-1", "First turn").await;
    assert_eq!(tag, "agent-start-failed");
    assert!(message.contains("executable"), "reason: {message}");
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A3 and E2. An agent program that does not start gives the thread an error item.
async fn spec05_a3_e2_unrunnable_agent_program_fails_turn_with_reason() {
    let rig = start_rig("turn-unrunnable-agent", fast_config()).await;
    let program = rig.workspace.join("not-runnable.txt");
    fs::write(&program, "not a program").expect("write test program");
    save_agent(&rig, "cmd-agent", agent_settings(&program, &args(&[]))).await;
    turn_support::seed_ready(&rig, "project-1", "thread-1").await;
    let (tag, message, _) = failed_turn_error(&rig, "cmd-send-1", "message-1", "First turn").await;
    assert_eq!(tag, "agent-start-failed");
    assert!(message.contains("runnable"), "reason: {message}");
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A3 and E2. An agent program that cannot spawn gives the thread an error item.
async fn spec05_a3_e2_broken_agent_program_fails_turn_with_reason() {
    let rig = start_rig("turn-broken-agent", fast_config()).await;
    let program = rig.workspace.join("broken-agent.exe");
    fs::write(&program, "not a program").expect("write broken program");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(&program)
            .expect("program metadata")
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&program, permissions).expect("mark program executable");
    }
    save_agent(&rig, "cmd-agent", agent_settings(&program, &args(&[]))).await;
    turn_support::seed_ready(&rig, "project-1", "thread-1").await;
    let (tag, message, code) =
        failed_turn_error(&rig, "cmd-send-1", "message-1", "First turn").await;
    #[cfg(target_os = "macos")]
    {
        assert_eq!(tag, "conversation-open-failed");
        assert!(message.contains("open"), "reason: {message}");
        assert!(message.contains("try again"), "reason: {message}");
        let exit_code = code.expect("exit code");
        assert_ne!(exit_code, "0");
        assert!(message.contains(&exit_code), "reason: {message}");
    }
    #[cfg(not(target_os = "macos"))]
    {
        assert_eq!(tag, "agent-start-failed");
        assert!(message.contains("start"), "reason: {message}");
        assert!(code.is_none());
    }
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A3, B81 and E3. A slow initialize gives the thread an error item.
async fn spec05_a3_e3_slow_start_gives_thread_error_item() {
    let mut config = fast_config();
    config.startup_timeout = Duration::from_millis(200);
    let rig = start_rig("turn-slow-start", config).await;
    let binary = fake_agent_path();
    let request_log = turn_support::request_log(&rig, "requests-slow-start.txt");
    save_agent(
        &rig,
        "cmd-agent",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--slow-handshake-ms",
                "5000",
                "--request-log",
                &request_log,
            ]),
        ),
    )
    .await;
    turn_support::seed_ready(&rig, "project-1", "thread-1").await;
    let (tag, message, _) = failed_turn_error(&rig, "cmd-send-1", "message-1", "Slow start").await;
    assert_eq!(tag, "startup-timeout");
    assert!(message.contains("initialize"), "reason: {message}");
    assert!(!turn_support::has_log_line(&request_log, "session/prompt"));
    stop_rig(rig).await;
}

async fn assert_setup_failure_error_item(
    name: &str,
    failure_flag: &str,
    expected_tag: &str,
    expected_message: &str,
) {
    let rig = start_rig(name, fast_config()).await;
    let request_log = turn_support::request_log(&rig, "requests-setup.txt");
    save_agent(
        &rig,
        "cmd-agent",
        agent_settings(
            &fake_agent_path(),
            &args(&[
                "--turn-script",
                "end-turn",
                "--models",
                "a=Alpha,b=Beta",
                failure_flag,
                "1",
                "--request-log",
                &request_log,
            ]),
        ),
    )
    .await;
    turn_support::seed_ready_with_model(&rig, "project-1", "thread-1", "b").await;
    let (tag, message, _) = failed_turn_error(&rig, "cmd-send-1", "message-1", "Setup turn").await;
    assert_eq!(tag, expected_tag);
    assert!(message.contains(expected_message), "reason: {message}");
    assert!(!turn_support::has_log_line(&request_log, "session/prompt"));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A38 and B128. A setup error answer gives the thread an error item and no prompt.
async fn spec05_a38_b128_setup_error_gives_thread_error_item() {
    assert_setup_failure_error_item(
        "turn-setup-error",
        "--fail-set-config-on",
        "model-not-advertised",
        "another model",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A38 and B128. An agent exit during setup gives the thread an error item and no prompt.
async fn spec05_a38_b128_setup_exit_gives_thread_error_item() {
    assert_setup_failure_error_item(
        "turn-setup-exit",
        "--exit-on-set-config",
        "transport-closed",
        "closed",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b204_sign_in_error_keeps_sign_in_words_when_agent_exits() {
    let rig = start_rig("turn-sign-in-exit", fast_config()).await;
    save_agent(
        &rig,
        "cmd-agent",
        agent_settings(
            &fake_agent_path(),
            &args(&[
                "--turn-script",
                "end-turn",
                "--require-sign-in",
                "Sign in with device code",
                "--exit-on-sign-in",
                "1",
            ]),
        ),
    )
    .await;
    turn_support::seed_ready(&rig, "project-1", "thread-1").await;
    let (tag, message, _) = failed_turn_error(&rig, "cmd-send-1", "message-1", "First turn").await;
    assert_eq!(tag, "sign-in-required");
    assert!(message.contains("sign-in"), "reason: {message}");
    stop_rig(rig).await;
}

fn log_line_count(path: &str, line: &str) -> usize {
    fs::read_to_string(path)
        .map(|text| text.lines().filter(|entry| *entry == line).count())
        .unwrap_or(0)
}

async fn complete_first_turn(rig: &WorkerRig) {
    let handle = rig.system.handle();
    let run_id = turn_support::send_run_id(
        &handle,
        "cmd-send-1",
        "thread-1",
        "message-1",
        "First turn",
        DeliveryChoice::Automatic,
    )
    .await;
    let projection =
        turn_support::wait_run_status(rig, "thread-1", &run_id, THREAD_STATUS_COMPLETED).await;
    assert_eq!(projection.thread.status, THREAD_STATUS_COMPLETED);
}

fn assert_no_secrets_or_agent_data(message: &str) {
    for forbidden in SECRET_TOKENS {
        assert!(
            !message.contains(forbidden),
            "error item must not hold {forbidden}: {message}"
        );
    }
}

async fn save_model_agent(rig: &WorkerRig, command_id: &str, models: &str, extra_args: &[&str]) {
    let mut flags = vec!["--turn-script", "end-turn", "--models", models];
    flags.extend_from_slice(extra_args);
    save_agent(
        rig,
        command_id,
        agent_settings(&fake_agent_path(), &args(&flags)),
    )
    .await;
}

fn assert_started_model_error(message: &str, model_marker: &str) {
    assert!(message.contains(model_marker), "message: {message}");
    assert!(
        message.contains("Start a new thread with another model"),
        "message: {message}"
    );
    assert!(
        message.contains("set the agent that offers this model"),
        "message: {message}"
    );
    assert_no_secrets_or_agent_data(message);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 E20, B130 and B131. A started thread whose model is gone tells the person what to do.
async fn spec05_e20_b130_b131_started_thread_unknown_model_tells_person_what_to_do() {
    let rig = start_rig("turn-e20-started", fast_config()).await;
    let request_log = turn_support::request_log(&rig, "requests-e20-started.txt");
    save_model_agent(
        &rig,
        "cmd-agent-1",
        "a=Alpha,b=Beta",
        &["--load-session", "--request-log", &request_log],
    )
    .await;
    turn_support::seed_ready_with_model(&rig, "project-1", "thread-1", "b").await;
    complete_first_turn(&rig).await;
    save_model_agent(
        &rig,
        "cmd-agent-2",
        "a=Alpha",
        &["--load-session", "--request-log", &request_log],
    )
    .await;
    let (tag, message, code) =
        failed_turn_error(&rig, "cmd-send-2", "message-2", "Second turn").await;
    assert_eq!(tag, MODEL_NOT_ADVERTISED_TAG);
    assert!(code.is_none());
    assert_started_model_error(&message, "model b");
    assert_eq!(log_line_count(&request_log, "session/prompt"), 1);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 E20, B130 and B131. A thread with no turn yet keeps the existing model error text.
async fn spec05_e20_b130_b131_unstarted_thread_unknown_model_keeps_existing_text() {
    let rig = start_rig("turn-e20-unstarted", fast_config()).await;
    let request_log = turn_support::request_log(&rig, "requests-e20-unstarted.txt");
    save_model_agent(
        &rig,
        "cmd-agent",
        "a=Alpha",
        &["--request-log", &request_log],
    )
    .await;
    turn_support::seed_ready_with_model(&rig, "project-1", "thread-1", "b").await;
    let (tag, message, code) =
        failed_turn_error(&rig, "cmd-send-1", "message-1", "First turn").await;
    assert_eq!(tag, MODEL_NOT_ADVERTISED_TAG);
    assert!(code.is_none());
    assert_eq!(
        message,
        "The agent does not offer model b. Choose another model."
    );
    assert!(!message.contains("new thread"), "message: {message}");
    assert_no_secrets_or_agent_data(&message);
    assert!(!turn_support::has_log_line(&request_log, "session/prompt"));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 E20, B130 and B131. Unstarted model refusal holds no secret and no agent data.
async fn spec05_e20_b130_b131_unstarted_model_error_holds_no_secret_or_agent_data() {
    let models_arg = format!("a=Alpha,{SECRET_MODEL_ID}=Beta");
    let rig = start_rig("turn-e20-secret-unstarted", fast_config()).await;
    save_model_agent(&rig, "cmd-agent", &models_arg, &["--fail-set-config"]).await;
    turn_support::seed_ready_with_model(&rig, "project-1", "thread-1", SECRET_MODEL_ID).await;
    let (tag, message, code) =
        failed_turn_error(&rig, "cmd-send-1", "message-1", "First turn").await;
    assert_eq!(tag, MODEL_NOT_ADVERTISED_TAG);
    assert!(code.is_none());
    assert!(message.contains("m-514"), "message: {message}");
    assert!(message.contains("https://h.test/m"), "message: {message}");
    assert!(
        message.contains("Choose another model."),
        "message: {message}"
    );
    assert!(!message.contains("new thread"), "message: {message}");
    assert_no_secrets_or_agent_data(&message);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 E20, B130 and B131. Started model refusal holds no secret and no agent data.
async fn spec05_e20_b130_b131_started_model_error_holds_no_secret_or_agent_data() {
    let models_arg = format!("a=Alpha,{SECRET_MODEL_ID}=Beta");
    let rig = start_rig("turn-e20-secret-started", fast_config()).await;
    save_model_agent(&rig, "cmd-agent-1", &models_arg, &["--load-session"]).await;
    turn_support::seed_ready_with_model(&rig, "project-1", "thread-1", SECRET_MODEL_ID).await;
    complete_first_turn(&rig).await;
    save_model_agent(
        &rig,
        "cmd-agent-2",
        &models_arg,
        &["--load-session", "--fail-set-config"],
    )
    .await;
    let (tag, message, code) =
        failed_turn_error(&rig, "cmd-send-2", "message-2", "Second turn").await;
    assert_eq!(tag, MODEL_NOT_ADVERTISED_TAG);
    assert!(code.is_none());
    assert!(message.contains("https://h.test/m"), "message: {message}");
    assert_started_model_error(&message, "m-514");
    stop_rig(rig).await;
}

fn error_item_for_run(
    projection: &ThreadProjection,
    run_id: &str,
) -> (String, String, Option<String>) {
    let item = projection
        .items
        .iter()
        .find(|item| {
            item.item_type == ACTIVITY_ITEM_TYPE_ERROR && item.run_id.as_deref() == Some(run_id)
        })
        .expect("error item");
    let tag = turn_support::body_text(item, TAG_FIELD)
        .expect("error tag")
        .to_owned();
    let message = turn_support::body_text(item, MESSAGE_FIELD)
        .expect("error message")
        .to_owned();
    let code = turn_support::body_text(item, "code").map(str::to_owned);
    (tag, message, code)
}

fn assert_unstarted_model_b_error(projection: &ThreadProjection, run_id: &str) {
    let (tag, message, code) = error_item_for_run(projection, run_id);
    assert_eq!(tag, MODEL_NOT_ADVERTISED_TAG);
    assert!(code.is_none());
    assert_eq!(message, UNSTARTED_MODEL_B_MESSAGE);
    assert!(!message.contains("new thread"), "message: {message}");
    assert_no_secrets_or_agent_data(&message);
}

async fn start_gated_unstarted_rig(name: &str) -> (WorkerRig, String, String, String) {
    let mut config = fast_config();
    config.startup_timeout = HOLD_STARTUP_TIMEOUT;
    let rig = start_rig(name, config).await;
    let request_log = turn_support::request_log(&rig, "requests-gated.txt");
    let gate = turn_support::request_log(&rig, "handshake-gate.txt");
    save_model_agent(
        &rig,
        "cmd-agent",
        "a=Alpha",
        &["--handshake-wait-for", &gate, "--request-log", &request_log],
    )
    .await;
    turn_support::seed_ready_with_model(&rig, "project-1", "thread-1", "b").await;
    let handle = rig.system.handle();
    let first_run = turn_support::send_run_id(
        &handle,
        "cmd-send-1",
        "thread-1",
        "message-1",
        "First turn",
        DeliveryChoice::Automatic,
    )
    .await;
    wait_log_line(Path::new(&request_log), "initialize").await;
    (rig, first_run, gate, request_log)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 E20, B130 and B131. A removed queued run leaves the thread unstarted.
async fn spec05_e20_b130_b131_removed_queued_run_keeps_unstarted_model_text() {
    let (rig, first_run, gate, request_log) = start_gated_unstarted_rig("turn-e20-removed").await;
    let handle = rig.system.handle();
    let queued_run = turn_support::send_run_id(
        &handle,
        "cmd-send-2",
        "thread-1",
        "message-2",
        "Queued turn",
        DeliveryChoice::Queue,
    )
    .await;
    let reply = handle
        .remove_queued_message("cmd-remove", "thread-1", &queued_run)
        .await
        .expect("remove queued message");
    assert!(matches!(reply.outcome, RunCommandOutcome::Accepted { .. }));
    fs::write(&gate, b"go").expect("release handshake gate");
    let projection =
        turn_support::wait_run_status(&rig, "thread-1", &first_run, THREAD_STATUS_FAILED).await;
    let removed = projection
        .runs
        .iter()
        .find(|run| run.run_id == queued_run)
        .expect("removed queued run");
    assert_eq!(removed.status, THREAD_STATUS_CANCELLED);
    assert!(removed.started_at.is_none());
    assert!(removed.completed_at.is_some());
    assert_unstarted_model_b_error(&projection, &first_run);
    assert!(!turn_support::has_log_line(&request_log, "session/prompt"));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 E20, B130 and B131. A failed first start with a queued run leaves the thread unstarted.
async fn spec05_e20_b130_b131_failed_first_start_with_queued_run_keeps_unstarted_model_text() {
    let (rig, first_run, gate, request_log) =
        start_gated_unstarted_rig("turn-e20-failed-queue").await;
    let handle = rig.system.handle();
    let queued_run = turn_support::send_run_id(
        &handle,
        "cmd-send-2",
        "thread-1",
        "message-2",
        "Queued turn",
        DeliveryChoice::Queue,
    )
    .await;
    fs::write(&gate, b"go").expect("release handshake gate");
    let projection =
        turn_support::wait_run_status(&rig, "thread-1", &queued_run, THREAD_STATUS_FAILED).await;
    let first = projection
        .runs
        .iter()
        .find(|run| run.run_id == first_run)
        .expect("first failed run");
    assert_eq!(first.status, THREAD_STATUS_FAILED);
    assert!(first.started_at.is_none());
    assert!(first.completed_at.is_some());
    assert_unstarted_model_b_error(&projection, &first_run);
    assert_unstarted_model_b_error(&projection, &queued_run);
    assert!(!turn_support::has_log_line(&request_log, "session/prompt"));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 E20, B130 and B131. A restart during the first start leaves the thread unstarted.
async fn spec05_e20_b130_b131_restart_during_first_start_keeps_unstarted_model_text() {
    let (mut first_rig, first_run, gate, request_log) =
        start_gated_unstarted_rig("turn-e20-restart").await;
    first_rig.system.shutdown().await;
    let WorkerRig {
        home, workspace, ..
    } = first_rig;
    fs::write(&gate, b"go").expect("release handshake gate");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("reopen store");
    let mut system =
        CommandSystem::start_with_follow_up(store, identity, FollowUpConfig::default())
            .expect("restart command system");
    let workers = system.start_provider_workers(fast_config());
    let rig = WorkerRig {
        home,
        system,
        workers,
        workspace,
    };
    let before = turn_support::projection_of(&rig, "thread-1")
        .await
        .expect("thread projection after restart");
    let cleared = before
        .runs
        .iter()
        .find(|run| run.run_id == first_run)
        .expect("cleared first run");
    assert_eq!(cleared.status, THREAD_STATUS_FAILED);
    assert!(cleared.started_at.is_none());
    assert!(cleared.completed_at.is_some());
    let (tag, message, code) =
        failed_turn_error(&rig, "cmd-send-2", "message-2", "Second try").await;
    assert_eq!(tag, MODEL_NOT_ADVERTISED_TAG);
    assert!(code.is_none());
    assert_eq!(message, UNSTARTED_MODEL_B_MESSAGE);
    assert!(!message.contains("new thread"), "message: {message}");
    assert_no_secrets_or_agent_data(&message);
    assert!(!turn_support::has_log_line(&request_log, "session/prompt"));
    stop_rig(rig).await;
}
