mod common;
mod provider_worker_support;
mod turn_support;

use std::path::Path;
use std::time::{Duration, Instant};

use common::{TempHome, WAIT_TIMEOUT};
use provider_worker_support::{agent_settings, args, fake_agent_path, fast_config};
use raktar_core::{
    ACTIVITY_ITEM_TYPE_NOTICE, ATTEMPT_STATUS_CANCELLED, DeliveryChoice, LOCAL_PROVIDER_ID,
    PERMISSION_MODE_UNRESTRICTED, ProviderCheckResult, RESTART_NOTICE_TEXT, RecordProviderCheck,
    THREAD_STATUS_CANCELLED, THREAD_STATUS_QUEUED, WORK_STYLE_NORMAL,
};
use raktar_messages::{ActivityItemRecord, Value, record_field};
use raktar_server::command_task::{CommandSystem, CreateThreadInput, SettingsSaveOutcome};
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
const NOTICE_TYPE: &str = ACTIVITY_ITEM_TYPE_NOTICE;
const STATUS_CANCELLED: &str = "cancelled";
const STATUS_PENDING: &str = "pending";
const STATUS_RUNNING: &str = "running";
const STATUS_WAITING: &str = "waiting";

struct OpenItems {
    text: ActivityItemRecord,
    tool: ActivityItemRecord,
    plan: ActivityItemRecord,
    pending_tool: ActivityItemRecord,
    pending_plan: ActivityItemRecord,
}

struct ServerCase {
    home: TempHome,
    workspace: std::path::PathBuf,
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

async fn save_agent(server: &RunningServer, command_id: &str) {
    let settings = agent_settings(&fake_agent_path(), &args(&["--turn-script", "open-items"]));
    let outcome = server
        .system
        .handle()
        .save_local_agent_settings(command_id, settings)
        .await
        .expect("save agent settings");
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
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
    thread_projection(&server.system.store_handle(), thread_id)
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

fn open_item<'a>(
    projection: &'a ThreadProjection,
    run_id: &str,
    item_type: &str,
    status: &str,
    field: &str,
    needle: &str,
) -> Option<&'a ActivityItemRecord> {
    projection.items.iter().find(|item| {
        item.run_id.as_deref() == Some(run_id)
            && item.item_type == item_type
            && item.status == status
            && body_contains(item, field, needle)
    })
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

fn is_open_status(status: &str) -> bool {
    matches!(status, STATUS_PENDING | STATUS_RUNNING | STATUS_WAITING)
}

async fn wait_open_items(server: &RunningServer, thread_id: &str, run_id: &str) -> OpenItems {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let projection = projection_of(server, thread_id).await;
        let text = open_item(
            &projection,
            run_id,
            "message",
            STATUS_RUNNING,
            "text",
            TEXT_MARKER,
        )
        .cloned();
        let tool = open_item(
            &projection,
            run_id,
            "command",
            STATUS_RUNNING,
            "output",
            TOOL_MARKER,
        )
        .cloned();
        let plan = projection
            .items
            .iter()
            .find(|item| {
                item.run_id.as_deref() == Some(run_id)
                    && item.item_type == "plan"
                    && item.status == STATUS_RUNNING
                    && has_plan_steps(item)
            })
            .cloned();
        let pending_tool = open_item(
            &projection,
            run_id,
            "file_read",
            STATUS_PENDING,
            "title",
            PENDING_TOOL_MARKER,
        )
        .cloned();
        let pending_plan = projection
            .items
            .iter()
            .find(|item| {
                item.run_id.as_deref() == Some(run_id)
                    && item.item_type == "plan"
                    && item.status == STATUS_RUNNING
                    && plan_has_step_marker(item, PENDING_PLAN_MARKER)
                    && plan_steps_all_pending(item)
            })
            .cloned();
        if let (Some(text), Some(tool), Some(plan), Some(pending_tool), Some(pending_plan)) =
            (text, tool, plan, pending_tool, pending_plan)
        {
            return OpenItems {
                text,
                tool,
                plan,
                pending_tool,
                pending_plan,
            };
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for open items"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn start_open_items_turn(case: &ServerCase, server: &RunningServer) -> (String, OpenItems) {
    save_agent(server, "cmd-agent").await;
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
        let running = projection
            .runs
            .iter()
            .any(|run| run.run_id == run_id && run.status == STATUS_RUNNING);
        if running {
            break;
        }
        assert!(Instant::now() < deadline, "timed out waiting for run");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let items = wait_open_items(server, THREAD_ID, &run_id).await;
    (run_id, items)
}

async fn assert_cancelled_items(server: &RunningServer, run_id: &str, expected: &OpenItems) {
    let projection = projection_of(server, THREAD_ID).await;
    let run = projection
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .expect("run row");
    assert_eq!(run.status, THREAD_STATUS_CANCELLED);
    let attempt = projection
        .attempts
        .iter()
        .find(|attempt| attempt.run_id == run_id)
        .expect("attempt row");
    assert_eq!(attempt.status, ATTEMPT_STATUS_CANCELLED);
    for expected_item in [
        &expected.text,
        &expected.tool,
        &expected.plan,
        &expected.pending_tool,
        &expected.pending_plan,
    ] {
        let item = projection
            .items
            .iter()
            .find(|item| item.item_id == expected_item.item_id)
            .expect("kept item");
        assert_eq!(item.ordinal, expected_item.ordinal);
        assert_eq!(item.body, expected_item.body);
        assert_eq!(item.status, STATUS_CANCELLED);
        assert_eq!(item.run_id, expected_item.run_id);
        assert_eq!(item.item_type, expected_item.item_type);
    }
    assert!(
        projection.items.iter().all(|item| {
            item.run_id.as_deref() != Some(run_id) || !is_open_status(&item.status)
        })
    );
    let notices: Vec<&ActivityItemRecord> = projection
        .items
        .iter()
        .filter(|item| item.run_id.as_deref() == Some(run_id) && item.item_type == NOTICE_TYPE)
        .collect();
    assert_eq!(notices.len(), 1);
    assert!(body_contains(notices[0], "text", RESTART_NOTICE_TEXT));
    let last = projection
        .items
        .iter()
        .filter(|item| item.run_id.as_deref() == Some(run_id))
        .max_by_key(|item| item.ordinal)
        .expect("last run item");
    assert_eq!(last.item_id, notices[0].item_id);
    let queued = projection
        .runs
        .iter()
        .filter(|run| run.status == THREAD_STATUS_QUEUED)
        .count();
    assert_eq!(queued, 0);
}

#[test]
fn b127_a38_b16_crash_cancels_open_tool_text_and_plan() {
    let case = ServerCase::new("recovery-open-items-crash");
    let (run_id, expected) = {
        let runtime = build_runtime();
        let result = runtime.block_on(async {
            let server = start_server(&case).await;
            let result = start_open_items_turn(&case, &server).await;
            std::mem::forget(server);
            result
        });
        runtime.shutdown_background();
        std::thread::sleep(Duration::from_millis(100));
        result
    };
    let runtime = build_runtime();
    runtime.block_on(async {
        let mut server = start_server(&case).await;
        assert_cancelled_items(&server, &run_id, &expected).await;
        server.system.shutdown().await;
    });
}

#[test]
fn b127_a38_b16_orderly_stop_cancels_open_tool_text_and_plan() {
    let case = ServerCase::new("recovery-open-items-orderly");
    let (run_id, expected) = {
        let runtime = build_runtime();
        runtime.block_on(async {
            let mut server = start_server(&case).await;
            let result = start_open_items_turn(&case, &server).await;
            server.system.shutdown().await;
            result
        })
    };
    let runtime = build_runtime();
    runtime.block_on(async {
        let mut server = start_server(&case).await;
        assert_cancelled_items(&server, &run_id, &expected).await;
        server.system.shutdown().await;
    });
}

fn build_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("build runtime")
}
