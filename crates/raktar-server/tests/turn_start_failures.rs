mod common;
mod provider_worker_support;
mod turn_support;

use std::fs;
use std::time::Duration;

use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
};
use raktar_core::{ACTIVITY_ITEM_TYPE_ERROR, DeliveryChoice, THREAD_STATUS_FAILED};

const TAG_FIELD: &str = "tag";
const MESSAGE_FIELD: &str = "message";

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
