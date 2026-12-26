mod common;
mod engine_support;
mod provider_worker_support;
mod turn_support;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

use common::WAIT_TIMEOUT;
use common::catalog::BASE_SECONDS;
use common::http::{Response, send_command, start_session};
use common::rig::{HOST, RIG_SECRET, token_for_seconds};
use engine_support::{
    command_payload, project_payload, seed_provider, thread_payload, workspace_folder,
};
use provider_worker_support::{
    WorkerRig, agent_settings, fake_agent_path, fast_config, next_event, save_agent, start_rig,
    stop_rig,
};
use raktar_core::{
    ATTEMPT_STATUS_INTERRUPTED, THREAD_STATUS_INTERRUPTED, THREAD_VISITED_EVENT, thread_stream,
};
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_worker::{ProviderEvent, ProviderTurnStatus, ProviderWorkerConfig};
use raktar_server::runtime::RuntimeState;
use raktar_server::thread_parts::ThreadProjection;
use raktar_server::timestamp::{Clock, ClockError, ServerTime};
use raktar_store::EventFilter;
use raktar_wire::{EMERGENCY_STOP, PROJECT_CREATE, SEND_MESSAGE, STOP_THREAD, VISIT_THREAD};
use serde_json::{Value, json};

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const PROCESS_POLL: Duration = Duration::from_millis(20);
const PROJECTION_POLL: Duration = Duration::from_millis(10);
const EMERGENCY_WAIT: Duration = Duration::from_secs(3);
const FIRST_CLOCK_TIME: &str = "2027-01-01T00:00:00Z";
const LATER_CLOCK_TIME: &str = "2027-01-01T00:01:00Z";
const LATER_SECONDS: i64 = BASE_SECONDS + 60;
const FIRST_VISIT_TIME: &str = "2027-01-01T00:00:10Z";
const LATER_VISIT_TIME: &str = "2027-01-01T00:00:20Z";
const VISIT_COMMAND_ID: &str = "cmd-visit-repeat";

struct SteppingClock {
    seconds: AtomicI64,
}

impl SteppingClock {
    fn new(seconds: i64) -> Arc<Self> {
        Arc::new(Self {
            seconds: AtomicI64::new(seconds),
        })
    }

    fn set(&self, seconds: i64) {
        self.seconds.store(seconds, Ordering::SeqCst);
    }
}

impl Clock for SteppingClock {
    fn now(&self) -> Result<ServerTime, ClockError> {
        let seconds = self.seconds.load(Ordering::SeqCst);
        let timestamp = if seconds == BASE_SECONDS {
            FIRST_CLOCK_TIME
        } else {
            LATER_CLOCK_TIME
        };
        Ok(ServerTime {
            unix_seconds: seconds,
            unix_millis: seconds * 1_000,
            timestamp: timestamp.to_string(),
        })
    }
}

struct RouteRig {
    workers: WorkerRig,
    server: HttpServer,
    port: u16,
    session: String,
    clock: Arc<SteppingClock>,
}

impl RouteRig {
    fn send(&self, command_id: &str, name: &str, payload: Value) -> Response {
        send_command(self.port, &self.session, command_id, name, payload)
    }

    async fn shutdown(self) {
        let mut server = self.server;
        server.shutdown().await;
        stop_rig(self.workers).await;
    }
}

async fn start_route_rig(name: &str, config: ProviderWorkerConfig) -> RouteRig {
    let workers = start_rig(name, config).await;
    let clock = SteppingClock::new(BASE_SECONDS);
    let identity = load_or_create_environment_identity(&workers.home.path).expect("identity");
    let state = HttpState::new(
        workers.home.path.clone(),
        identity,
        RuntimeState::new(RIG_SECRET.to_string()),
        clock.clone(),
    );
    state.mark_ready(workers.system.handle());
    let listener = tokio::net::TcpListener::bind((HOST, 0))
        .await
        .expect("bind listener");
    let port = listener.local_addr().expect("local addr").port();
    let server = HttpServer::spawn(listener, state);
    let response = start_session(port, &token_for_seconds(BASE_SECONDS));
    assert_eq!(response.status, 200);
    let session = response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    RouteRig {
        workers,
        server,
        port,
        session,
        clock,
    }
}

async fn save_scripted_agent(rig: &WorkerRig, command_id: &str, script_args: &[&str]) {
    let binary = fake_agent_path();
    let request_log = rig.home.path.join(format!("{command_id}-requests.txt"));
    let log_text = request_log.to_string_lossy().into_owned();
    let mut arguments: Vec<String> = script_args.iter().map(|item| (*item).to_string()).collect();
    arguments.push("--request-log".to_string());
    arguments.push(log_text);
    save_agent(rig, command_id, agent_settings(&binary, &arguments)).await;
}

async fn thread_projection(rig: &WorkerRig, thread_id: &str) -> ThreadProjection {
    let store = rig.system.store_handle();
    tokio::time::timeout(
        WAIT_TIMEOUT,
        raktar_server::thread_parts::thread_projection(&store, thread_id),
    )
    .await
    .expect("projection timeout")
    .expect("projection result")
    .expect("projection present")
}

async fn wait_projection<F>(rig: &WorkerRig, thread_id: &str, mut predicate: F) -> ThreadProjection
where
    F: FnMut(&ThreadProjection) -> bool,
{
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        let projection = thread_projection(rig, thread_id).await;
        if predicate(&projection) {
            return projection;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for thread projection"
        );
        tokio::time::sleep(PROJECTION_POLL).await;
    }
}

async fn wait_pid_file(path: &Path) -> u32 {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        if let Ok(text) = std::fs::read_to_string(path)
            && let Ok(pid) = text.trim().parse::<u32>()
        {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for agent pid file"
        );
        tokio::time::sleep(PROCESS_POLL).await;
    }
}

async fn wait_process_ended(pid: u32) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        if !process_alive(pid) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the agent process stayed alive after emergency stop"
        );
        tokio::time::sleep(PROCESS_POLL).await;
    }
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    let filter = format!("PID eq {pid}");
    let output = Command::new("tasklist.exe")
        .args(["/FI", &filter, "/NH", "/FO", "CSV"])
        .output()
        .expect("tasklist runs");
    let text = String::from_utf8_lossy(&output.stdout);
    text.contains(&format!("\"{pid}\""))
}

#[cfg(not(windows))]
fn process_alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

async fn start_stuck_turn(rig: &RouteRig) -> (String, u32) {
    let pid_file = rig.workers.home.path.join("agent-turn-interrupted.pid");
    let pid_text = pid_file.to_string_lossy().into_owned();
    save_scripted_agent(
        &rig.workers,
        "cmd-agent-turn-interrupted",
        &[
            "--turn-script",
            "wait-cancel",
            "--ignore-cancel",
            "--pid-file",
            &pid_text,
        ],
    )
    .await;
    turn_support::seed_ready(&rig.workers, PROJECT_ID, THREAD_ID).await;
    let payload = json!({
        "thread_id": THREAD_ID,
        "message_id": "message-1",
        "text": "Run one turn",
        "delivery": "automatic",
    });
    let sent = rig.send("cmd-send-1", SEND_MESSAGE, payload);
    assert_eq!(sent.status, 200);
    let projection = wait_projection(&rig.workers, THREAD_ID, |projection| {
        projection.runs.iter().any(|run| run.status == "running")
    })
    .await;
    let run_id = projection
        .runs
        .iter()
        .find(|run| run.status == "running")
        .expect("running run")
        .run_id
        .clone();
    let agent_pid = wait_pid_file(&pid_file).await;
    (run_id, agent_pid)
}

async fn assert_interrupted_turn_events(
    provider_events: &mut tokio::sync::broadcast::Receiver<ProviderEvent>,
) -> String {
    let mut changed_record = None;
    loop {
        let event = next_event(provider_events, |event| match event {
            ProviderEvent::TurnChanged(_) => true,
            ProviderEvent::TurnEnded { thread_id, .. } => thread_id == THREAD_ID,
            _ => false,
        })
        .await;
        match event {
            ProviderEvent::TurnChanged(record)
                if record.status == ProviderTurnStatus::Interrupted =>
            {
                assert!(record.completed_at.is_some());
                changed_record = Some(record);
            }
            ProviderEvent::TurnChanged(_) => {}
            ProviderEvent::TurnEnded {
                turn_id,
                status,
                error,
                ..
            } => {
                assert_eq!(status, ProviderTurnStatus::Interrupted);
                assert_eq!(error, None);
                let record = changed_record.expect("interrupted TurnChanged record");
                assert_eq!(record.id, turn_id);
                return turn_id;
            }
            other => panic!("unexpected provider event: {other:?}"),
        }
    }
}

async fn assert_interrupted_projection(rig: &WorkerRig, run_id: &str) {
    let projection = wait_projection(rig, THREAD_ID, |projection| {
        projection
            .runs
            .iter()
            .any(|run| run.run_id == run_id && run.status == THREAD_STATUS_INTERRUPTED)
    })
    .await;
    let run = projection
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .expect("interrupted run");
    let attempt_id = run.current_attempt.as_deref().expect("attempt id");
    let attempt = projection
        .attempts
        .iter()
        .find(|attempt| attempt.attempt_id == attempt_id)
        .expect("interrupted attempt");
    assert_eq!(attempt.status, ATTEMPT_STATUS_INTERRUPTED);
    assert_eq!(projection.thread.status, THREAD_STATUS_INTERRUPTED);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 13 A6, A18, B24: emergency stop ends the provider turn interrupted.
async fn spec13_a6_a18_emergency_stop_ends_provider_turn_interrupted() {
    let mut config = fast_config();
    config.emergency_stop_wait = EMERGENCY_WAIT;
    let rig = start_route_rig("emergency-turn-interrupted", config).await;
    let mut provider_events = rig.workers.workers.subscribe();
    let (run_id, agent_pid) = start_stuck_turn(&rig).await;
    let stopped = rig.send("cmd-stop", STOP_THREAD, json!({"thread_id": THREAD_ID}));
    assert_eq!(stopped.status, 200);
    let emergency = rig.send(
        "cmd-emergency",
        EMERGENCY_STOP,
        json!({"thread_id": THREAD_ID}),
    );
    assert_eq!(emergency.status, 200);
    assert_eq!(emergency.json()["payload"]["outcome"], "released");

    let turn_id = assert_interrupted_turn_events(&mut provider_events).await;
    let snapshot = rig.workers.workers.snapshot();
    assert!(
        snapshot.turns.iter().all(|turn| turn.id != turn_id),
        "finished turn must leave the active turn snapshot"
    );

    assert_interrupted_projection(&rig.workers, &run_id).await;
    wait_process_ended(agent_pid).await;
    rig.shutdown().await;
}

async fn seed_project_and_thread(rig: &RouteRig) {
    seed_provider(rig.workers.system.handle()).await;
    let root = workspace_folder(&rig.workers.home);
    command_payload(
        rig.port,
        &rig.session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload(PROJECT_ID, "Project", &root),
    );
    command_payload(
        rig.port,
        &rig.session,
        "cmd-thread",
        raktar_wire::CREATE_THREAD,
        thread_payload(PROJECT_ID, THREAD_ID, "Thread"),
    );
}

async fn visit_event_command_ids(rig: &RouteRig) -> Vec<Option<String>> {
    let filter = EventFilter {
        start: 0,
        end: None,
        stream: Some(thread_stream(THREAD_ID)),
        event_type: Some(THREAD_VISITED_EVENT.to_string()),
        command_id: None,
        limit: None,
    };
    rig.workers
        .system
        .store_handle()
        .read_events(filter)
        .await
        .expect("read visit events")
        .into_iter()
        .map(|event| event.command_id)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 13 A9, E15: repeated VISIT_THREAD returns stored reply without a second event.
async fn spec13_a9_repeat_visit_thread_command_id_returns_stored_reply() {
    let rig = start_route_rig("visit-repeat-command-id", fast_config()).await;
    seed_project_and_thread(&rig).await;

    let first_reply = command_payload(
        rig.port,
        &rig.session,
        VISIT_COMMAND_ID,
        VISIT_THREAD,
        json!({"thread_id": THREAD_ID, "visit_time": FIRST_VISIT_TIME}),
    );
    assert!(first_reply["cursor"].as_i64().is_some());

    rig.clock.set(LATER_SECONDS);
    let second_reply = command_payload(
        rig.port,
        &rig.session,
        VISIT_COMMAND_ID,
        VISIT_THREAD,
        json!({"thread_id": THREAD_ID, "visit_time": LATER_VISIT_TIME}),
    );
    assert_eq!(second_reply, first_reply);

    let state = rig
        .workers
        .system
        .handle()
        .decision_state()
        .await
        .expect("decision state");
    assert_eq!(
        state
            .thread(THREAD_ID)
            .expect("thread")
            .last_visited_at
            .as_deref(),
        Some(FIRST_VISIT_TIME)
    );
    assert_eq!(
        visit_event_command_ids(&rig).await,
        vec![Some(VISIT_COMMAND_ID.to_string())]
    );
    rig.shutdown().await;
}
