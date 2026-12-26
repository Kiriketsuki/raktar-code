mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use raktar_app::agent_notice::AgentNoticeState;
use raktar_app::chooser_model::{
    ChoiceContext, ChooserInput, ComposerTextState, chooser_view_model,
};
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::model_choice::{ProviderView, StoredModelChoice};
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_client::{
    CheckRequestInput, ConnectionState, CreateProjectInput, CreateThreadInput,
    LocalAgentSettingsUpdate, MessageDelivery, PermissionMode, SendMessageInput,
    SetThreadPermissionModeInput, WorkStyle,
};
use serde_json::Value;

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const PROVIDER_ID: &str = "local-acp";
const PROJECT_ID: &str = "project-real";
const THREAD_ID: &str = "thread-real";
const MESSAGE_ID: &str = "message-real";
const MESSAGE_TEXT: &str = "hello real server";

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "raktar-app-chooser-real-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn wait_event(
    handle: &ShellHandle,
    buffer: &mut Vec<ShellEvent>,
    mut done: impl FnMut(&ShellEvent) -> bool,
) -> ShellEvent {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        buffer.extend(handle.drain_events());
        if let Some(event) = buffer.iter().find(|event| done(event)) {
            return event.clone();
        }
        assert!(
            Instant::now() < deadline,
            "the real server event did not arrive"
        );
        std::thread::sleep(POLL_STEP);
    }
}

fn project_has_text(projection: &Value, text: &str) -> bool {
    projection
        .get("items")
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items.iter().any(|item| {
                item.get("body")
                    .and_then(|body| body.get("text"))
                    .and_then(Value::as_str)
                    == Some(text)
            })
        })
}

#[test]
fn real_server_chooser_reads_three_modes_sets_mode_and_sends() {
    let home = TempHome::new();
    let binary = find_server_binary().expect("find server binary");
    let launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(home.path().to_path_buf()), binary)
            .expect("create launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    let handle = ShellHandle::spawn(shell, Instant::now()).expect("spawn shell worker");
    let mut events = Vec::new();
    wait_event(
        &handle,
        &mut events,
        |event| matches!(event, ShellEvent::Snapshot(snapshot) if snapshot.view.state == ConnectionState::Connected),
    );
    let agent = support::find_fake_agent_binary();
    let agent_text = agent.to_string_lossy().into_owned();
    handle
        .for_identity(handle.live_connection().1)
        .start_local_agent_settings_update(
            "cmd-settings".to_string(),
            LocalAgentSettingsUpdate {
                enabled: true,
                display_name: Some("Local agent".to_string()),
                executable: agent_text,
                arguments: vec![
                    "--models".to_string(),
                    "default=Default,other=Other".to_string(),
                    "--strict-ready-check".to_string(),
                    "--turn-script".to_string(),
                    "end-turn".to_string(),
                ],
                environment_variables: Vec::new(),
            },
        )
        .expect("start settings update");
    wait_event(&handle, &mut events, |event| {
        matches!(
            event,
            ShellEvent::LocalAgentSettingsUpdate { command_id, result }
                if command_id == "cmd-settings" && result.is_ok()
        )
    });
    handle
        .for_identity(handle.live_connection().1)
        .request_check(
            "cmd-check".to_string(),
            CheckRequestInput {
                provider_id: Some(PROVIDER_ID.to_string()),
            },
        )
        .expect("request check");
    let checked = wait_event(&handle, &mut events, |event| {
        matches!(
            event,
            ShellEvent::CheckRequest { command_id, result }
                if command_id == "cmd-check" && result.is_ok()
        )
    });
    let ShellEvent::CheckRequest {
        result: Ok(reply), ..
    } = checked
    else {
        unreachable!("check reply");
    };
    let records = reply.provider_records;
    let record = records
        .iter()
        .find(|record| record.provider_id == PROVIDER_ID)
        .expect("local record");
    assert!(record.models.iter().any(|model| model.id == "other"));
    let notices = AgentNoticeState::new();
    let input = ChooserInput {
        providers: ProviderView::new(true, &records, &[]),
        context: ChoiceContext::Draft {
            choice: StoredModelChoice {
                provider_id: Some(PROVIDER_ID.to_string()),
                model: Some("other".to_string()),
            },
            permission_mode: Some("routine_actions".to_string()),
        },
        connected: true,
        can_operate: true,
        check_running: false,
        text: ComposerTextState::Ok,
        has_project: true,
        sending: false,
        promoting: false,
        mode_command_pending: false,
        notice_state: &notices,
    };
    let control = chooser_view_model(input);
    let labels: Vec<&str> = control.mode_rows.iter().map(|row| row.label).collect();
    assert_eq!(labels, vec!["Ask first", "Accept edits", "Unrestricted"]);
    assert_eq!(control.shown_mode, PermissionMode::AskFirst);
    let workspace = home.path().join("workspace");
    handle
        .for_identity(handle.live_connection().1)
        .start_project_create(
            "cmd-project".to_string(),
            CreateProjectInput {
                project_id: PROJECT_ID.to_string(),
                title: "Project".to_string(),
                workspace_root: workspace.to_string_lossy().into_owned(),
                create_folder: true,
            },
        )
        .expect("start project");
    wait_event(&handle, &mut events, |event| {
        matches!(
            event,
            ShellEvent::ProjectCreate { command_id, result }
                if command_id == "cmd-project" && result.is_ok()
        )
    });
    handle
        .for_identity(handle.live_connection().1)
        .start_create_thread(
            "cmd-thread".to_string(),
            CreateThreadInput {
                thread_id: Some(THREAD_ID.to_string()),
                project_id: PROJECT_ID.to_string(),
                title: "Thread".to_string(),
                provider_id: PROVIDER_ID.to_string(),
                model: "other".to_string(),
                permission_mode: PermissionMode::Unrestricted,
                work_style: WorkStyle::NormalWork,
                first_message: None,
            },
        )
        .expect("start thread");
    let created = wait_event(&handle, &mut events, |event| {
        matches!(
            event,
            ShellEvent::CreateThread { command_id, result }
                if command_id == "cmd-thread" && result.is_ok()
        )
    });
    let ShellEvent::CreateThread {
        result: Ok(reply), ..
    } = created
    else {
        unreachable!("thread reply");
    };
    assert_eq!(reply.thread_id, THREAD_ID);
    assert_eq!(reply.projection["thread"]["model"], "other");
    handle
        .for_identity(handle.live_connection().1)
        .set_thread(Some(THREAD_ID.to_string()))
        .expect("subscribe thread");
    wait_event(&handle, &mut events, |event| {
        matches!(
            event,
            ShellEvent::Thread(Some(data))
                if data.thread_id == THREAD_ID
                    && data
                        .content()
                        .is_some_and(|projection| projection["thread"]["permission_mode"] == "unrestricted")
        )
    });
    handle
        .for_identity(handle.live_connection().1)
        .start_set_thread_permission_mode(
            "cmd-mode".to_string(),
            SetThreadPermissionModeInput {
                thread_id: THREAD_ID.to_string(),
                permission_mode: PermissionMode::AskFirst,
            },
        )
        .expect("start mode command");
    let mode_reply = wait_event(&handle, &mut events, |event| {
        matches!(
            event,
            ShellEvent::SetThreadPermissionMode { command_id, result }
                if command_id == "cmd-mode" && result.is_ok()
        )
    });
    let ShellEvent::SetThreadPermissionMode {
        result: Ok(reply), ..
    } = mode_reply
    else {
        unreachable!("mode reply");
    };
    assert!(reply.cursor > 0);
    wait_event(&handle, &mut events, |event| {
        matches!(
            event,
            ShellEvent::Thread(Some(data))
                if data.thread_id == THREAD_ID
                    && data
                        .content()
                        .is_some_and(|projection| projection["thread"]["permission_mode"] == "ask_first")
        )
    });
    handle
        .for_identity(handle.live_connection().1)
        .start_send_message(
            "cmd-send".to_string(),
            SendMessageInput {
                thread_id: THREAD_ID.to_string(),
                message_id: MESSAGE_ID.to_string(),
                text: MESSAGE_TEXT.to_string(),
                delivery: MessageDelivery::Automatic,
            },
        )
        .expect("start send");
    wait_event(&handle, &mut events, |event| {
        matches!(
            event,
            ShellEvent::SendMessage { command_id, result }
                if command_id == "cmd-send" && result.is_ok()
        )
    });
    let sent = wait_event(&handle, &mut events, |event| {
        matches!(
            event,
            ShellEvent::Thread(Some(data))
                if data.thread_id == THREAD_ID
                    && data.content().is_some_and(|projection| project_has_text(projection, MESSAGE_TEXT))
        )
    });
    let ShellEvent::Thread(Some(data)) = sent else {
        unreachable!("thread with message");
    };
    let projection = data.content().expect("projection");
    assert_eq!(projection["thread"]["model"], "other");
    assert_eq!(projection["thread"]["permission_mode"], "ask_first");
    handle.shutdown().expect("shutdown shell");
}
