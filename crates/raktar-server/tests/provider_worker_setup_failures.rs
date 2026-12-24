mod common;
mod provider_worker_support;

use provider_worker_support::*;
use raktar_messages::{PermissionMode, TurnStartReply, TurnStartRequest, WorkStyle};
use raktar_server::provider_worker::ProviderTurnStatus;

const SET_CONFIG_LINE: &str = "session/set_config_option";
const PROMPT_LINE: &str = "session/prompt";

fn setup_request(rig: &WorkerRig, thread_id: &str, model: &str, id: &str) -> TurnStartRequest {
    let mut request = turn_request(
        thread_id,
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    request.run_id = format!("run-{id}");
    request.attempt_id = format!("attempt-{id}");
    request.model = model.to_owned();
    request
}

fn line_count(path: &str, line: &str) -> usize {
    std::fs::read_to_string(path)
        .map(|text| text.lines().filter(|entry| *entry == line).count())
        .unwrap_or(0)
}

async fn assert_live_setup_failure(
    name: &str,
    failure_flag: &str,
    expected_tag: &str,
    expected_message: &str,
) {
    let rig = start_rig(name, fast_config()).await;
    let request_log = rig.home.path.join("requests-setup.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    let run_counter = rig.home.path.join("runs-setup.txt");
    let counter_text = run_counter.to_string_lossy().into_owned();
    save_agent(
        &rig,
        "cmd-agent",
        agent_settings(
            &fake_agent_path(),
            &args(&[
                "--turn-script",
                "end-turn",
                "--models",
                "a=Alpha,b=Beta,c=Gamma",
                failure_flag,
                "2",
                "--request-log",
                &log_text,
                "--run-counter",
                &counter_text,
            ]),
        ),
    )
    .await;
    let thread_id = "thread-live-setup";
    let first = setup_request(&rig, thread_id, "b", "first");
    let (status, error, _items) = simple_turn(&rig, first).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let second = setup_request(&rig, thread_id, "c", "second");
    rig.system
        .handle()
        .seed_test_turn(&second.thread_id, &second.run_id, &second.attempt_id)
        .await
        .expect("seed second turn");
    match rig.workers.start_turn(second).await {
        TurnStartReply::Failed { error } => {
            assert_eq!(error.tag, expected_tag);
            assert!(
                error.message.contains(expected_message),
                "message: {}",
                error.message
            );
        }
        other => panic!("setup failure must fail the turn: {other:?}"),
    }
    assert_eq!(line_count(&log_text, SET_CONFIG_LINE), 2);
    assert_eq!(line_count(&log_text, PROMPT_LINE), 1);
    assert_eq!(counter_lines(&run_counter), 1);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A38 and B128. An agent error during setup fails a running worker turn at once.
async fn spec05_a38_b128_live_worker_setup_error_fails_turn_at_once() {
    assert_live_setup_failure(
        "worker-setup-error",
        "--fail-set-config-on",
        "model-not-advertised",
        "another model",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A38 and B128. An agent exit during setup fails a running worker turn at once.
async fn spec05_a38_b128_live_worker_setup_exit_fails_turn_at_once() {
    assert_live_setup_failure(
        "worker-setup-exit",
        "--exit-on-set-config",
        "transport-closed",
        "closed",
    )
    .await;
}
