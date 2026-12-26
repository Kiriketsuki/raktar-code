//! Real local server end-to-end test for cross-message timeline selection and copy.
//! Covers spec 11 B62, A14 and strict count row 11-A14-07.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size,
};
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::message_text_model::PARSE_MIN_INTERVAL;
use raktar_app::route_view::Route;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::timeline_selection::BLOCK_SEPARATOR;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{
    CheckRequestInput, ConnectionState, CreateProjectInput, CreateThreadInput,
    LocalAgentSettingsUpdate, MessageDelivery, PermissionMode, SendMessageInput, WorkStyle,
};
use serde_json::Value;
use support::composer;

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const PROVIDER_ID: &str = "local-acp";
const PROJECT_ID: &str = "project-selection-real";
const THREAD_ID: &str = "thread-selection-real";
const WINDOW_WIDTH: f32 = 1000.0;
const WINDOW_HEIGHT: f32 = 760.0;
const INSET_X: f32 = 4.0;
const SETTLE_DRAWS: usize = 6;
const TURN_COUNT: usize = 3;

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

fn copy_shortcut() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "cmd-c"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "ctrl-c"
    }
}

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-selection-real-{name}-{}-{id}",
            std::process::id()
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

struct ShellGuard {
    handle: Option<ShellHandle>,
}

impl Drop for ShellGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.shutdown();
        }
    }
}

fn spawn_real_shell(home: &Path) -> (ShellHandle, String, Vec<ShellEvent>) {
    let binary = find_server_binary().expect("find server binary");
    let launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(home.to_path_buf()), binary)
            .expect("create launcher");
    let mut local_shell = LocalConnectionShell::new(launcher);
    local_shell.start(Duration::ZERO).expect("start shell");
    let shell = ShellHandle::spawn(local_shell, Instant::now()).expect("spawn shell worker");
    let mut events = Vec::new();
    let connected = wait_event(&shell, &mut events, |event| {
        matches!(
            event,
            ShellEvent::Snapshot(snapshot) if snapshot.view.state == ConnectionState::Connected
        )
    });
    let ShellEvent::Snapshot(snapshot) = connected else {
        unreachable!("connected snapshot");
    };
    let environment_id = snapshot
        .view
        .identity
        .clone()
        .expect("environment identity");
    (shell, environment_id, events)
}

fn wait_event(
    shell: &ShellHandle,
    buffer: &mut Vec<ShellEvent>,
    mut done: impl FnMut(&ShellEvent) -> bool,
) -> ShellEvent {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        buffer.extend(shell.drain_events());
        if let Some(event) = buffer.iter().find(|event| done(event)) {
            return event.clone();
        }
        assert!(Instant::now() < deadline, "real server event timed out");
        thread::sleep(POLL_STEP);
    }
}

fn configure_streaming_fake_agent(shell: &ShellHandle, events: &mut Vec<ShellEvent>) -> String {
    let agent_path = support::find_fake_agent_binary()
        .to_string_lossy()
        .into_owned();
    shell
        .for_identity(shell.live_connection().1)
        .start_local_agent_settings_update(
            "cmd-settings".to_string(),
            LocalAgentSettingsUpdate {
                enabled: true,
                display_name: Some("Fake agent".to_string()),
                executable: agent_path,
                arguments: vec![
                    "--turn-script".to_string(),
                    "stream-text".to_string(),
                    "--stream-first-block".to_string(),
                    "--stream-parts".to_string(),
                    "1".to_string(),
                    "--stream-part-bytes".to_string(),
                    "8".to_string(),
                ],
                environment_variables: Vec::new(),
            },
        )
        .expect("start settings update");
    wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::LocalAgentSettingsUpdate { command_id, result }
                if command_id == "cmd-settings" && result.is_ok()
        )
    });
    shell
        .for_identity(shell.live_connection().1)
        .request_check(
            "cmd-check".to_string(),
            CheckRequestInput {
                provider_id: Some(PROVIDER_ID.to_string()),
            },
        )
        .expect("request check");
    let checked = wait_event(shell, events, |event| {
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
    reply
        .provider_records
        .iter()
        .find(|record| record.provider_id == PROVIDER_ID)
        .and_then(|record| record.models.first())
        .map(|model| model.id.clone())
        .unwrap_or_else(|| "default".to_string())
}

fn create_project_and_thread(
    shell: &ShellHandle,
    events: &mut Vec<ShellEvent>,
    workspace: &Path,
    model: String,
) {
    shell
        .for_identity(shell.live_connection().1)
        .start_project_create(
            "cmd-project".to_string(),
            CreateProjectInput {
                project_id: PROJECT_ID.to_string(),
                title: "Selection project".to_string(),
                workspace_root: workspace.to_string_lossy().into_owned(),
                create_folder: true,
            },
        )
        .expect("create project");
    wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::ProjectCreate { command_id, result }
                if command_id == "cmd-project" && result.is_ok()
        )
    });
    shell
        .for_identity(shell.live_connection().1)
        .start_create_thread(
            "cmd-thread".to_string(),
            CreateThreadInput {
                thread_id: Some(THREAD_ID.to_string()),
                project_id: PROJECT_ID.to_string(),
                title: "Three replies".to_string(),
                provider_id: PROVIDER_ID.to_string(),
                model,
                permission_mode: PermissionMode::Unrestricted,
                work_style: WorkStyle::NormalWork,
                first_message: None,
            },
        )
        .expect("create thread");
    wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::CreateThread { command_id, result }
                if command_id == "cmd-thread" && result.is_ok()
        )
    });
    shell
        .for_identity(shell.live_connection().1)
        .set_thread(Some(THREAD_ID.to_string()))
        .expect("subscribe thread");
}

fn send_turns_and_collect_assistant_ids(
    shell: &ShellHandle,
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
) -> Vec<String> {
    let mut assistant_ids = Vec::new();
    for index in 1..=TURN_COUNT {
        shell
            .for_identity(shell.live_connection().1)
            .start_send_message(
                format!("cmd-send-{index}"),
                SendMessageInput {
                    thread_id: THREAD_ID.to_string(),
                    message_id: format!("user-msg-{index}"),
                    text: format!("Prompt {index}"),
                    delivery: MessageDelivery::Automatic,
                },
            )
            .expect("send message");
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            let events = shell.drain_events();
            let now = started.elapsed();
            let mut completed_ids = None;
            composer::with_main_view(visual, window, |view, _window, cx| {
                for event in events {
                    if let ShellEvent::Thread(Some(ref data)) = event
                        && data.thread_id == THREAD_ID
                        && let Some(content) = data.content()
                        && let Some(runs) = content.get("runs").and_then(Value::as_array)
                        && runs.len() == index
                        && runs
                            .iter()
                            .all(|r| r.get("status").and_then(Value::as_str) == Some("completed"))
                    {
                        completed_ids = Some(assistant_item_ids(content));
                    }
                    view.apply_shell_event(event, now, cx);
                }
                view.poll_at(now, cx);
            });
            support::draw(visual);
            if let Some(ids) = completed_ids
                && ids.len() >= index
            {
                assistant_ids = ids;
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for completed agent turn {index}"
            );
            thread::sleep(POLL_STEP);
        }
    }
    assistant_ids
}

fn assistant_item_ids(content: &Value) -> Vec<String> {
    let mut items: Vec<(u64, String)> = content
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let body = item.get("body")?;
            if item.get("type")?.as_str()? != "message"
                || body.get("role")?.as_str()? != "assistant"
            {
                return None;
            }
            Some((
                item.get("ordinal")?.as_u64()?,
                item.get("item_id")?.as_str()?.to_string(),
            ))
        })
        .collect();
    items.sort_by_key(|(ordinal, _)| *ordinal);
    items.into_iter().map(|(_, id)| id).collect()
}

fn open_test_window(
    cx: &mut TestAppContext,
    state_home: &Path,
) -> (AnyWindowHandle, VisualTestContext) {
    let store = FileStateStore::new(state_home);
    let placement = initial_placement(None, None, None, &[]);
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    visual.simulate_resize(size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)));
    support::activate(&mut visual);
    composer::with_main_view(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (window, visual)
}

#[gpui::test]
fn b62_a14_11_a14_07_real_server_select_across_three_agent_messages_and_copy(
    cx: &mut TestAppContext,
) {
    let home = TempHome::new("three-agent");
    let (shell, environment_id, mut events) = spawn_real_shell(home.path());
    let model = configure_streaming_fake_agent(&shell, &mut events);
    create_project_and_thread(&shell, &mut events, &home.path().join("workspace"), model);

    let (window, mut visual) = open_test_window(cx, home.path());
    let started = Instant::now();
    composer::with_main_view(&mut visual, window, |view, window, cx| {
        for event in events {
            view.apply_shell_event(event, started.elapsed(), cx);
        }
        view.open_route(
            Route::Thread {
                environment_id,
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
    });
    support::draw(&mut visual);

    let assistant_ids = send_turns_and_collect_assistant_ids(&shell, &mut visual, window, started);
    let _guard = ShellGuard {
        handle: Some(shell),
    };
    assert_eq!(assistant_ids.len(), TURN_COUNT);
    for _ in 0..SETTLE_DRAWS {
        visual.executor().advance_clock(PARSE_MIN_INTERVAL);
        visual.run_until_parked();
        support::draw(&mut visual);
    }

    let first_selector = format!("timeline-assistant-text-{}", assistant_ids[0]);
    let third_selector = format!("timeline-assistant-text-{}-1", assistant_ids[2]);
    let first_bounds =
        support::bounds_of(&mut visual, &first_selector).expect("first agent message bounds");
    let third_bounds =
        support::bounds_of(&mut visual, &third_selector).expect("third agent message bounds");

    let start = point(first_bounds.origin.x + px(1.0), first_bounds.center().y);
    let end = point(third_bounds.right() - px(INSET_X), third_bounds.center().y);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);

    visual.simulate_keystrokes(copy_shortcut());
    support::draw(&mut visual);
    let copied = visual
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("copied text from real server stream");

    let expected = [
        "Start.", "aaaaaaaa", "Prompt 2", "Start.", "aaaaaaaa", "Prompt 3", "Start.", "aaaaaaaa",
    ]
    .join(BLOCK_SEPARATOR);
    assert_eq!(copied, expected);
}
