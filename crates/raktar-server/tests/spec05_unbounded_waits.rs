mod common;
mod provider_worker_support;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, log_lines, save_agent,
    start_accepted, start_rig, stop_rig, turn_request, wait_turn_end,
};
use raktar_messages::{PermissionMode, TurnStartReply, TurnStartRequest, WorkStyle};
use raktar_server::provider_worker::{ProviderEvent, ProviderTurnStatus, ProviderWorkerConfig};
use tokio::sync::broadcast::{self, error::TryRecvError};
use tokio::task::JoinHandle;

const SAFE_STARTUP_TIMEOUT: Duration = Duration::from_millis(2_000);
const SHORT_LIMIT: Duration = Duration::from_millis(250);
const HOLD_PAST_LIMIT: Duration = Duration::from_millis(2_300);
const FILE_POLL: Duration = Duration::from_millis(5);
const WAIT: Duration = provider_worker_support::WAIT;
const SET_CONFIG_METHOD: &str = "session/set_config_option";
const SET_MODE_METHOD: &str = "session/set_mode";
const PROMPT_METHOD: &str = "session/prompt";
const TURN_SCRIPT_END_TURN: &str = "end-turn";
const MODELS_ARG: &str = "model-a=Alpha,model-b=Beta";
const TARGET_MODEL: &str = "model-b";
const MODES_ARG: &str = "code:code=Code,plan=Plan";
const ARRIVED_FILE: &str = "arrived.marker";
const RELEASE_FILE: &str = "release.go";
const REQUEST_LOG_FILE: &str = "requests.log";
const RELEASE_BYTES: &[u8] = b"go";
const SAVE_CMD_ID: &str = "cmd-save-agent";
const THREAD_SET_CONFIG: &str = "thread-set-config";
const THREAD_SET_MODE: &str = "thread-set-mode";
const THREAD_PROMPT: &str = "thread-prompt";

struct GatePaths {
    arrived: PathBuf,
    release: PathBuf,
    log: PathBuf,
}

impl GatePaths {
    fn in_home(home: &Path) -> Self {
        Self {
            arrived: home.join(ARRIVED_FILE),
            release: home.join(RELEASE_FILE),
            log: home.join(REQUEST_LOG_FILE),
        }
    }
}

fn short_wait_config() -> ProviderWorkerConfig {
    let mut config = fast_config();
    config.startup_timeout = SAFE_STARTUP_TIMEOUT;
    config.stop_confirmation_timeout = SHORT_LIMIT;
    config.close_session_timeout = SHORT_LIMIT;
    config
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

async fn wait_for_file(path: &Path) {
    let deadline = Instant::now() + WAIT;
    loop {
        if path.is_file() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for marker {}",
            path.display()
        );
        tokio::time::sleep(FILE_POLL).await;
    }
}

fn drain_turn_ended(events: &mut broadcast::Receiver<ProviderEvent>) -> Option<ProviderTurnStatus> {
    loop {
        match events.try_recv() {
            Ok(ProviderEvent::TurnEnded { status, .. }) => return Some(status),
            Ok(_) | Err(TryRecvError::Lagged(_)) => {}
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Closed) => panic!("provider event channel closed"),
        }
    }
}

fn assert_method_before(lines: &[String], first: &str, second: &str) {
    let first_pos = lines
        .iter()
        .position(|line| line == first)
        .unwrap_or_else(|| panic!("missing method {first} in {lines:?}"));
    let second_pos = lines
        .iter()
        .position(|line| line == second)
        .unwrap_or_else(|| panic!("missing method {second} in {lines:?}"));
    assert!(
        first_pos < second_pos,
        "expected {first} before {second}, got {lines:?}"
    );
}

async fn seed_and_spawn_start(
    rig: &WorkerRig,
    request: TurnStartRequest,
) -> JoinHandle<TurnStartReply> {
    rig.system
        .handle()
        .seed_test_turn(&request.thread_id, &request.run_id, &request.attempt_id)
        .await
        .expect("seed test turn");
    let workers = rig.workers.clone();
    tokio::spawn(async move { workers.start_turn(request).await })
}

async fn hold_setup_and_finish(
    events: &mut broadcast::Receiver<ProviderEvent>,
    start_task: JoinHandle<TurnStartReply>,
    paths: &GatePaths,
    expected_method: &str,
) {
    wait_for_file(&paths.arrived).await;
    tokio::time::sleep(HOLD_PAST_LIMIT).await;
    assert!(!start_task.is_finished(), "setup ended before release");
    assert!(
        drain_turn_ended(events).is_none(),
        "turn ended before setup release"
    );
    assert!(
        !log_lines(&paths.log)
            .iter()
            .any(|line| line == PROMPT_METHOD),
        "prompt ran before setup release"
    );
    fs::write(&paths.release, RELEASE_BYTES).expect("write release marker");
    let reply = tokio::time::timeout(WAIT, start_task)
        .await
        .expect("start turn join timeout")
        .expect("start turn task panicked");
    let turn_id = match reply {
        TurnStartReply::Accepted { turn_id, .. } => turn_id,
        TurnStartReply::Failed { error } => panic!("turn start failed: {error:?}"),
    };
    let (status, error, _) = wait_turn_end(events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none(), "unexpected turn error: {error:?}");
    assert_method_before(&log_lines(&paths.log), expected_method, PROMPT_METHOD);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A38, B126: set_config_option setup wait has no time limit.
async fn spec05_a38_b126_server_set_config_option_setup_has_no_time_limit() {
    let rig = start_rig("spec05-set-config-wait", short_wait_config()).await;
    let paths = GatePaths::in_home(&rig.home.path);
    let arrived = path_text(&paths.arrived);
    let release = path_text(&paths.release);
    let log = path_text(&paths.log);
    let settings = agent_settings(
        &fake_agent_path(),
        &args(&[
            "--turn-script",
            TURN_SCRIPT_END_TURN,
            "--models",
            MODELS_ARG,
            "--set-config-arrived",
            &arrived,
            "--set-config-wait-for",
            &release,
            "--request-log",
            &log,
        ]),
    );
    save_agent(&rig, SAVE_CMD_ID, settings).await;
    let mut events = rig.workers.subscribe();
    let mut request = turn_request(
        THREAD_SET_CONFIG,
        &rig.workspace,
        PermissionMode::Unrestricted,
        WorkStyle::Normal,
    );
    request.model = TARGET_MODEL.to_string();
    let start_task = seed_and_spawn_start(&rig, request).await;
    hold_setup_and_finish(&mut events, start_task, &paths, SET_CONFIG_METHOD).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A38, B126: set_mode setup wait has no time limit.
async fn spec05_a38_b126_server_set_mode_setup_has_no_time_limit() {
    let rig = start_rig("spec05-set-mode-wait", short_wait_config()).await;
    let paths = GatePaths::in_home(&rig.home.path);
    let arrived = path_text(&paths.arrived);
    let release = path_text(&paths.release);
    let log = path_text(&paths.log);
    let settings = agent_settings(
        &fake_agent_path(),
        &args(&[
            "--turn-script",
            TURN_SCRIPT_END_TURN,
            "--modes",
            MODES_ARG,
            "--set-mode-arrived",
            &arrived,
            "--set-mode-wait-for",
            &release,
            "--request-log",
            &log,
        ]),
    );
    save_agent(&rig, SAVE_CMD_ID, settings).await;
    let mut events = rig.workers.subscribe();
    let request = turn_request(
        THREAD_SET_MODE,
        &rig.workspace,
        PermissionMode::Unrestricted,
        WorkStyle::PlanOnly,
    );
    let start_task = seed_and_spawn_start(&rig, request).await;
    hold_setup_and_finish(&mut events, start_task, &paths, SET_MODE_METHOD).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A49, B157: prompt reply wait has no time limit.
async fn spec05_a49_b157_server_prompt_reply_has_no_time_limit() {
    let rig = start_rig("spec05-prompt-wait", short_wait_config()).await;
    let paths = GatePaths::in_home(&rig.home.path);
    let arrived = path_text(&paths.arrived);
    let release = path_text(&paths.release);
    let settings = agent_settings(
        &fake_agent_path(),
        &args(&[
            "--turn-script",
            TURN_SCRIPT_END_TURN,
            "--prompt-arrived",
            &arrived,
            "--prompt-wait-for",
            &release,
        ]),
    );
    save_agent(&rig, SAVE_CMD_ID, settings).await;
    let mut events = rig.workers.subscribe();
    let request = turn_request(
        THREAD_PROMPT,
        &rig.workspace,
        PermissionMode::Unrestricted,
        WorkStyle::Normal,
    );
    let (turn_id, _) = start_accepted(&rig, &mut events, request).await;
    wait_for_file(&paths.arrived).await;
    tokio::time::sleep(HOLD_PAST_LIMIT).await;
    let running = rig
        .workers
        .snapshot()
        .turns
        .iter()
        .any(|turn| turn.id == turn_id && turn.status == ProviderTurnStatus::Running);
    assert!(running, "turn did not stay running past short limits");
    assert!(
        drain_turn_ended(&mut events).is_none(),
        "turn ended before prompt release"
    );
    fs::write(&paths.release, RELEASE_BYTES).expect("write release marker");
    let (status, error, _) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none(), "unexpected turn error: {error:?}");
    stop_rig(rig).await;
}
