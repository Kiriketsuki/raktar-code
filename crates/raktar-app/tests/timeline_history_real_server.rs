//! End-to-end older history load through the real local server and GPUI main window.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px, size,
};
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::route_view::Route;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::timeline_history::{HistoryLoadPort, HistoryLoadRequest, HistoryPhase};
use raktar_app::timeline_history_texts as texts;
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
const PROJECT_ID: &str = "project-history-real";
const THREAD_ID: &str = "thread-history-real";
const MESSAGE_COUNT: usize = 12;
const WINDOW_WIDTH: f32 = 1000.0;
const WINDOW_HEIGHT: f32 = 640.0;
const SCROLL_POINT_X: f32 = 580.0;
const SCROLL_POINT_Y: f32 = 260.0;

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-history-real-{name}-{}-{id}",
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

#[derive(Clone)]
struct SharedShell {
    inner: Arc<Mutex<Option<ShellHandle>>>,
}

impl SharedShell {
    fn new(handle: ShellHandle) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Some(handle))),
        }
    }

    fn with<R>(&self, action: impl FnOnce(&ShellHandle) -> R) -> R {
        let guard = self.inner.lock().expect("shell lock");
        let handle = guard.as_ref().expect("shell still running");
        action(handle)
    }

    fn shutdown(&self) {
        let handle = self.inner.lock().expect("shell lock").take();
        if let Some(handle) = handle {
            handle.shutdown().expect("shutdown shell");
        }
    }
}

impl HistoryLoadPort for SharedShell {
    fn start_history_load(&mut self, request: HistoryLoadRequest) -> Result<(), String> {
        self.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .start_history_page_read(request.request_id, request.thread_id, request.token)
                .map_err(|error| error.message().to_string())
        })
    }
}

struct ShellGuard {
    shell: SharedShell,
}

impl Drop for ShellGuard {
    fn drop(&mut self) {
        self.shell.shutdown();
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
        assert!(
            Instant::now() < deadline,
            "the real server event did not arrive"
        );
        thread::sleep(POLL_STEP);
    }
}

fn configure_fake_agent(shell: &ShellHandle, events: &mut Vec<ShellEvent>) -> String {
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
                arguments: vec!["--turn-script".to_string(), "end-turn".to_string()],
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
                title: "History project".to_string(),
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
                title: "Paged history".to_string(),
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

fn send_completed_turns(shell: &ShellHandle, events: &mut Vec<ShellEvent>, count: usize) {
    for index in 1..=count {
        shell
            .for_identity(shell.live_connection().1)
            .start_send_message(
                format!("cmd-send-{index}"),
                SendMessageInput {
                    thread_id: THREAD_ID.to_string(),
                    message_id: format!("message-{index}"),
                    text: format!("History message {index}"),
                    delivery: MessageDelivery::Automatic,
                },
            )
            .expect("send message");
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            events.extend(shell.drain_events());
            let completed = events.iter().rev().find_map(|event| {
                let ShellEvent::Thread(Some(data)) = event else {
                    return None;
                };
                if data.thread_id != THREAD_ID {
                    return None;
                }
                let runs = data.content()?.get("runs")?.as_array()?;
                let ready = runs.len() == index
                    && runs
                        .iter()
                        .all(|run| run.get("status").and_then(Value::as_str) == Some("completed"));
                Some(ready)
            });
            if completed == Some(true) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for completed run {index}"
            );
            thread::sleep(POLL_STEP);
        }
    }
}

fn seed_paginated_thread(home: &Path) {
    let (shell, _env, mut events) = spawn_real_shell(home);
    let model = configure_fake_agent(&shell, &mut events);
    create_project_and_thread(&shell, &mut events, &home.join("workspace"), model);
    send_completed_turns(&shell, &mut events, MESSAGE_COUNT);
    shell.shutdown().expect("shutdown seeding shell");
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
    composer::with_main_view(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (window, visual)
}

fn pump_shell(
    shell: &SharedShell,
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    now: Duration,
) {
    let events = shell.with(ShellHandle::drain_events);
    composer::with_main_view(visual, window, |view, _window, cx| {
        for event in events {
            view.apply_shell_event(event, now, cx);
        }
        view.poll_at(now, cx);
    });
    support::draw(visual);
}

fn scroll_up_until(visual: &mut VisualTestContext, selector: &str) {
    let position = point(px(SCROLL_POINT_X), px(SCROLL_POINT_Y));
    for _ in 0..40 {
        if support::bounds_of(visual, selector).is_some() {
            return;
        }
        visual.simulate_mouse_move(position, None::<MouseButton>, Modifiers::default());
        visual.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Lines(point(0.0, 12.0)),
            ..Default::default()
        });
        support::draw(visual);
    }
    panic!("selector {selector} did not appear in the view");
}

#[gpui::test]
fn a9_b30_b31_b33_b34_real_server_loads_older_history_page_into_view(cx: &mut TestAppContext) {
    let home = TempHome::new("a9");
    seed_paginated_thread(home.path());

    // Start a fresh server and client on the same state home so MainWindow gets a paginated snapshot.
    let (handle, environment_id, initial_events) = spawn_real_shell(home.path());
    let shell = SharedShell::new(handle);
    let _guard = ShellGuard {
        shell: shell.clone(),
    };

    let (window, mut visual) = open_test_window(cx, home.path());
    let started = Instant::now();
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .set_thread(Some(THREAD_ID.to_string()))
            .expect("subscribe thread");
    });
    composer::with_main_view(&mut visual, window, |view, window, cx| {
        view.set_timeline_history_port(Box::new(shell.clone()), cx);
        for event in initial_events {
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

    // Wait for the real paginated snapshot with has_older_items = true.
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        pump_shell(&shell, &mut visual, window, started.elapsed());
        let ready = composer::with_main_view(&mut visual, window, |view, _window, cx| {
            matches!(view.timeline_history_phase(cx), HistoryPhase::Ready { .. })
        });
        if ready {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for paginated snapshot from real server"
        );
        thread::sleep(POLL_STEP);
    }

    assert!(support::bounds_of(&mut visual, "timeline-row-message-1").is_none());

    // Press the control to load the older page over the real server HTTP history route.
    composer::with_main_view(&mut visual, window, |view, _window, cx| {
        view.press_timeline_load_older_history(cx);
    });
    support::draw(&mut visual);

    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        pump_shell(&shell, &mut visual, window, started.elapsed());
        let done = composer::with_main_view(&mut visual, window, |view, _window, cx| {
            matches!(view.timeline_history_phase(cx), HistoryPhase::Hidden)
        });
        if done {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for older history page from real server"
        );
        thread::sleep(POLL_STEP);
    }

    // Verify the oldest older-page rows actually render in the view in item order.
    scroll_up_until(&mut visual, "timeline-row-message-1");
    let m1 = support::bounds_of(&mut visual, "timeline-row-message-1").expect("message-1 bounds");
    let m2 = support::bounds_of(&mut visual, "timeline-row-message-2").expect("message-2 bounds");
    assert!(m1.top() < m2.top());
    assert!(support::bounds_of(&mut visual, texts::HISTORY_LOAD_CONTROL_ID).is_none());
}
