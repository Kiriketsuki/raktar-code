mod common;
mod provider_worker_support;
mod turn_support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{TempHome, WAIT_TIMEOUT};
use provider_worker_support::{agent_settings, args, fake_agent_path, fast_config};
use raktar_core::{
    ATTEMPT_STATUS_INTERRUPTED, DeliveryChoice, EmergencyStopOutcome, LOCAL_PROVIDER_ID,
    PERMISSION_MODE_UNRESTRICTED, ProviderCheckResult, RecordProviderCheck, RunReply,
    THREAD_STATUS_INTERRUPTED, WORK_STYLE_NORMAL,
};
use raktar_messages::{ActivityItemRecord, Value, record_field};
use raktar_server::command_task::{
    CommandSystem, CreateThreadInput, RunCommandOutcome, SettingsSaveOutcome,
};
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_server::thread_parts::{ThreadProjection, thread_projection};
use raktar_store::Store;

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const TIME: &str = "2027-01-01T00:00:00Z";
const WORKSPACE_FOLDER: &str = "workspace";
const TEXT_MARKER: &str = "Growing text.";
const TOOL_MARKER: &str = "partial output";
const PENDING_TOOL_MARKER: &str = "Pending tool call";
const PENDING_PLAN_MARKER: &str = "Pending plan step";
const STATUS_INTERRUPTED: &str = "interrupted";
const STATUS_PENDING: &str = "pending";
const STATUS_RUNNING: &str = "running";
const STATUS_WAITING: &str = "waiting";
const OPEN_ITEM_COUNT: usize = 5;

struct ServerCase {
    home: TempHome,
    workspace: PathBuf,
    identity: String,
}

impl ServerCase {
    fn new(name: &str) -> Self {
        let home = TempHome::new(name);
        let workspace = home.path.join(WORKSPACE_FOLDER);
        std::fs::create_dir_all(&workspace).expect("create workspace");
        let identity = load_or_create_environment_identity(&home.path).expect("identity");
        Self {
            home,
            workspace,
            identity,
        }
    }
}

struct RunningServer {
    system: CommandSystem,
}

async fn start_server(case: &ServerCase) -> RunningServer {
    let store = Store::open(state_home::database_path(&case.home.path)).expect("open store");
    let mut system = CommandSystem::start_with_follow_up(
        store,
        case.identity.clone(),
        FollowUpConfig::default(),
    )
    .expect("start system");
    system.start_provider_workers(fast_config());
    RunningServer { system }
}

async fn seed_ready(server: &RunningServer, workspace: &Path) {
    let handle = server.system.handle();
    handle
        .record_provider_check(RecordProviderCheck {
            command_id: "cmd-provider".to_string(),
            event_id: "evt-provider".to_string(),
            stream: String::new(),
            occurred_at: TIME.to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            checked_at: TIME.to_string(),
            result: ProviderCheckResult::CheckSuccess {
                agent_version: None,
                models: None,
            },
        })
        .await
        .expect("provider check");
    let root = workspace.to_string_lossy().into_owned();
    handle
        .create_project("cmd-project", PROJECT_ID, "Project", &root, false)
        .await
        .expect("create project");
    handle
        .create_thread(CreateThreadInput {
            command_id: "cmd-thread",
            thread_id: Some(THREAD_ID),
            project_id: PROJECT_ID,
            title: "Thread",
            provider: LOCAL_PROVIDER_ID,
            model: "default",
            permission_mode: PERMISSION_MODE_UNRESTRICTED,
            work_style: WORK_STYLE_NORMAL,
        })
        .await
        .expect("create thread");
}

async fn projection_of(server: &RunningServer, thread_id: &str) -> ThreadProjection {
    let store = server.system.store_handle();
    thread_projection(&store, thread_id)
        .await
        .expect("projection")
        .expect("thread")
}

fn body_contains(item: &ActivityItemRecord, field: &str, needle: &str) -> bool {
    match record_field(&item.body, field) {
        Ok(Value::Text(text)) => text.contains(needle),
        _ => false,
    }
}

fn is_open_status(status: &str) -> bool {
    matches!(status, STATUS_PENDING | STATUS_RUNNING | STATUS_WAITING)
}

fn has_plan_steps(item: &ActivityItemRecord) -> bool {
    matches!(record_field(&item.body, "steps"), Ok(Value::List(steps)) if steps.len() == 3)
}

fn plan_has_step_marker(item: &ActivityItemRecord, marker: &str) -> bool {
    let Ok(Value::List(steps)) = record_field(&item.body, "steps") else {
        return false;
    };
    steps.iter().any(
        |step| matches!(record_field(step, "text"), Ok(Value::Text(text)) if text.contains(marker)),
    )
}

fn plan_steps_all_pending(item: &ActivityItemRecord) -> bool {
    let Ok(Value::List(steps)) = record_field(&item.body, "steps") else {
        return false;
    };
    !steps.is_empty()
        && steps.iter().all(|step| {
            matches!(record_field(step, "state"), Ok(Value::Text(state)) if state.as_str() == STATUS_PENDING)
        })
}

async fn wait_open_items(server: &RunningServer, run_id: &str) -> Vec<ActivityItemRecord> {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let projection = projection_of(server, THREAD_ID).await;
        let run_items: Vec<&ActivityItemRecord> = projection
            .items
            .iter()
            .filter(|item| item.run_id.as_deref() == Some(run_id))
            .collect();
        let text = run_items
            .iter()
            .find(|item| item.item_type == "message" && body_contains(item, "text", TEXT_MARKER));
        let tool = run_items.iter().find(|item| {
            item.item_type == "command"
                && item.status == STATUS_RUNNING
                && body_contains(item, "output", TOOL_MARKER)
        });
        let plan = run_items.iter().find(|item| {
            item.item_type == "plan" && item.status == STATUS_RUNNING && has_plan_steps(item)
        });
        let pending_tool = run_items.iter().find(|item| {
            item.item_type == "file_read"
                && item.status == STATUS_PENDING
                && body_contains(item, "title", PENDING_TOOL_MARKER)
        });
        let pending_plan = run_items.iter().find(|item| {
            item.item_type == "plan"
                && item.status == STATUS_RUNNING
                && plan_has_step_marker(item, PENDING_PLAN_MARKER)
                && plan_steps_all_pending(item)
        });
        if text.is_some()
            && tool.is_some()
            && plan.is_some()
            && pending_tool.is_some()
            && pending_plan.is_some()
        {
            let expected: Vec<ActivityItemRecord> = [text, tool, plan, pending_tool, pending_plan]
                .into_iter()
                .flatten()
                .map(|item| (*item).clone())
                .collect();
            assert_eq!(expected.len(), OPEN_ITEM_COUNT);
            return expected;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for open items"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn assert_interrupted_items(
    projection: &ThreadProjection,
    run_id: &str,
    expected: &[ActivityItemRecord],
) {
    let run = projection
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .expect("run row");
    assert_eq!(run.status, THREAD_STATUS_INTERRUPTED);
    let attempt = projection
        .attempts
        .iter()
        .find(|attempt| attempt.run_id == run_id)
        .expect("attempt row");
    assert_eq!(attempt.status, ATTEMPT_STATUS_INTERRUPTED);
    for expected_item in expected {
        let item = projection
            .items
            .iter()
            .find(|item| item.item_id == expected_item.item_id)
            .expect("kept item");
        assert_eq!(item.status, STATUS_INTERRUPTED);
        assert_eq!(item.ordinal, expected_item.ordinal);
        assert_eq!(item.body, expected_item.body);
        assert_eq!(item.run_id, expected_item.run_id);
        assert_eq!(item.item_type, expected_item.item_type);
    }
    assert!(
        projection.items.iter().all(|item| {
            item.run_id.as_deref() != Some(run_id) || !is_open_status(&item.status)
        })
    );
}

async fn emergency_stop(server: &RunningServer) {
    let result = tokio::time::timeout(
        WAIT_TIMEOUT,
        server
            .system
            .handle()
            .emergency_stop("cmd-emergency", THREAD_ID, None),
    )
    .await
    .expect("emergency stop timeout")
    .expect("emergency stop result");
    let RunCommandOutcome::Accepted { reply, .. } = result.outcome else {
        panic!("emergency stop was rejected");
    };
    assert_eq!(
        reply,
        RunReply::ThreadEmergencyStopped {
            outcome: EmergencyStopOutcome::Released
        }
    );
}

async fn start_open_items_turn(
    case: &ServerCase,
    server: &RunningServer,
) -> (String, Vec<ActivityItemRecord>) {
    let outcome = server
        .system
        .handle()
        .save_local_agent_settings(
            "cmd-agent",
            agent_settings(&fake_agent_path(), &args(&["--turn-script", "open-items"])),
        )
        .await
        .expect("save agent settings");
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    seed_ready(server, &case.workspace).await;
    let handle = server.system.handle();
    let run_id = turn_support::send_run_id(
        &handle,
        "cmd-send-1",
        THREAD_ID,
        "message-1",
        "Run open items",
        DeliveryChoice::Automatic,
    )
    .await;
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let projection = projection_of(server, THREAD_ID).await;
        if projection
            .runs
            .iter()
            .any(|run| run.run_id == run_id && run.status == STATUS_RUNNING)
        {
            break;
        }
        assert!(Instant::now() < deadline, "timed out waiting for run");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let items = wait_open_items(server, &run_id).await;
    (run_id, items)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b24_b29_emergency_stop_ends_open_items_as_interrupted_and_keeps_after_restart() {
    let case = ServerCase::new("emergency-open-items");
    let (run_id, expected) = {
        let mut server = start_server(&case).await;
        let result = start_open_items_turn(&case, &server).await;
        emergency_stop(&server).await;
        let projection = projection_of(&server, THREAD_ID).await;
        assert_interrupted_items(&projection, &result.0, &result.1);
        server.system.shutdown().await;
        result
    };
    let mut server = start_server(&case).await;
    let projection = projection_of(&server, THREAD_ID).await;
    assert_interrupted_items(&projection, &run_id, &expected);
    server.system.shutdown().await;
}
