//! Real-server window test for path references opening the file preview over the real HTTP route.
//! Covers spec 11 B53, B57, B59, A16 and spec 16 B14, B15, B23, E2.

mod support;

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use gpui::{Modifiers, TestAppContext, VisualTestContext};
use raktar_app::file_preview_texts;
use raktar_app::file_preview_view::{FILE_PREVIEW_ERROR_ID, FILE_PREVIEW_LINES_ID};
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{AppRuntime, install_quit_observer, open_main_window};
use raktar_app::route_view::{Route, ThreadData};
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{
    CheckRequestInput, ConnectionState, CreateProjectInput, CreateThreadInput,
    LocalAgentSettingsUpdate, PermissionMode, ThreadPhase, WorkStyle,
};
use serde_json::json;
use support::file_preview::{TempDir, with_main_view};

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const WINDOW_WIDTH: i32 = 1280;
const WINDOW_HEIGHT: i32 = 760;
const PROVIDER_ID: &str = "local-acp";
const PROJECT_ID: &str = "project-links-real";
const THREAD_ID: &str = "thread-links-real";
const MAIN_LINE_COUNT: usize = 20;

fn twenty_line_main_rs() -> String {
    (1..=MAIN_LINE_COUNT)
        .map(|line| format!("// line {line}: fn step_{line}() {{}}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn prepare_workspace(root: &Path) {
    let src = root.join("src");
    fs::create_dir_all(&src).expect("create src");
    fs::write(src.join("main.rs"), twenty_line_main_rs()).expect("write src/main.rs");
    fs::create_dir_all(root.join("subdir")).expect("create subdir");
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

fn start_real_server(home: &Path) -> (ShellHandle, String, Vec<ShellEvent>) {
    let binary = find_server_binary().expect("find server binary");
    let launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(home.to_path_buf()), binary)
            .expect("create launcher");
    let mut local_shell = LocalConnectionShell::new(launcher);
    local_shell.start(Duration::ZERO).expect("start shell");
    let handle = ShellHandle::spawn(local_shell, Instant::now()).expect("spawn shell worker");
    let mut events = Vec::new();
    let connected = wait_event(&handle, &mut events, |event| {
        matches!(
            event,
            ShellEvent::Snapshot(snapshot)
                if snapshot.server_ready && snapshot.view.state == ConnectionState::Connected
        )
    });
    let ShellEvent::Snapshot(snapshot) = connected else {
        unreachable!("connected snapshot");
    };
    let identity = snapshot.view.identity.expect("environment identity");
    (handle, identity, events)
}

fn configure_fake_agent(shell: &ShellHandle, events: &mut Vec<ShellEvent>) -> String {
    let agent_path = support::find_fake_agent_binary()
        .to_string_lossy()
        .into_owned();
    shell
        .start_local_agent_settings_update(
            "cmd-links-settings".to_string(),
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
                if command_id == "cmd-links-settings" && result.is_ok()
        )
    });
    shell
        .request_check(
            "cmd-links-check".to_string(),
            CheckRequestInput {
                provider_id: Some(PROVIDER_ID.to_string()),
            },
        )
        .expect("request check");
    let checked = wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::CheckRequest { command_id, result }
                if command_id == "cmd-links-check" && result.is_ok()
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
        .start_project_create(
            "cmd-links-project".to_string(),
            CreateProjectInput {
                project_id: PROJECT_ID.to_string(),
                title: "Links Real".to_string(),
                workspace_root: workspace.to_string_lossy().into_owned(),
                create_folder: false,
            },
        )
        .expect("start project create");
    wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::ProjectCreate { command_id, result }
                if command_id == "cmd-links-project" && result.is_ok()
        )
    });
    shell
        .start_create_thread(
            "cmd-links-thread".to_string(),
            CreateThreadInput {
                thread_id: Some(THREAD_ID.to_string()),
                project_id: PROJECT_ID.to_string(),
                title: "Real links".to_string(),
                provider_id: PROVIDER_ID.to_string(),
                model,
                permission_mode: PermissionMode::Unrestricted,
                work_style: WorkStyle::NormalWork,
                first_message: None,
            },
        )
        .expect("start create thread");
    wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::CreateThread { command_id, result }
                if command_id == "cmd-links-thread" && result.is_ok()
        )
    });
    shell
        .set_thread(Some(THREAD_ID.to_string()))
        .expect("subscribe thread");
    wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::Thread(Some(thread))
                if thread.thread_id == THREAD_ID && thread.phase == ThreadPhase::Live
        )
    });
}

fn real_server_thread_data() -> ThreadData {
    let text = "Inspect `src/main.rs:12`, missing `src/missing.rs`, and folder `./subdir`.";
    ThreadData {
        thread_id: THREAD_ID.to_string(),
        revision: 99,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Real links".to_string()),
        note: None,
        projection: Some(Arc::new(json!({
            "thread": { "thread_id": THREAD_ID, "title": "Real links" },
            "runs": [
                { "run_id": "r1", "thread_id": THREAD_ID, "ordinal": 1, "status": "completed" }
            ],
            "pending_requests": [],
            "items": [
                {
                    "item_id": "a1",
                    "thread_id": THREAD_ID,
                    "run_id": "r1",
                    "ordinal": 1,
                    "type": "message",
                    "status": "completed",
                    "body": {
                        "role": "assistant",
                        "maker": "agent",
                        "text": text,
                        "created_at": "2026-12-24T10:00:01Z"
                    },
                    "updated_at": "2026-12-24T10:00:02Z"
                }
            ]
        }))),
        item_overrides: None,
    }
}

fn wait_until_pumped(
    visual: &mut VisualTestContext,
    window: gpui::AnyWindowHandle,
    started: Instant,
    label: &str,
    mut condition: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        let now = started.elapsed();
        with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(now, cx);
        });
        support::draw(visual);
        if condition(visual) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        thread::sleep(POLL_STEP);
    }
}

#[gpui::test]
fn b53_b57_b59_a16_e2_real_server_path_reference_opens_preview_and_errors(cx: &mut TestAppContext) {
    let home = TempDir::new("links-real-server");
    let workspace = home.path().join("workspace");
    prepare_workspace(&workspace);

    let (shell, environment_id, mut initial_events) = start_real_server(home.path());
    let model = configure_fake_agent(&shell, &mut initial_events);
    create_project_and_thread(&shell, &mut initial_events, &workspace, model);

    let store = FileStateStore::new(home.path());
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_WIDTH,
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    let started = Instant::now();
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            Some(shell),
            PlacementTracker::new(placement),
            Some(store),
            started,
        ));
        install_quit_observer(app);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    support::draw(&mut visual);

    let route = Route::Thread {
        environment_id: environment_id.clone(),
        thread_id: THREAD_ID.to_string(),
    };
    with_main_view(&mut visual, window, |view, window, cx| {
        view.welcome_start_without_agent(cx);
        for event in initial_events {
            view.apply_shell_event(event, Duration::ZERO, cx);
        }
        view.open_route(route, window, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(real_server_thread_data()), cx);
    });
    for _ in 0..4 {
        support::draw(&mut visual);
    }

    // 1. Press src/main.rs:12 -> real server reads src/main.rs and preview opens at line 12.
    let main_ref = support::bounds_of(&mut visual, "message-text-link-0").expect("main.rs link");
    visual.simulate_click(main_ref.center(), Modifiers::none());
    support::draw(&mut visual);
    wait_until_pumped(
        &mut visual,
        window,
        started,
        "real server file preview",
        |visual| visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_some(),
    );
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    let active = state.active_tab().expect("active preview");
    assert_eq!(active.title(), "main.rs");
    assert_eq!(active.preview_line_target(), Some(12));
    let preview = active.file_preview().expect("preview state");
    let loaded = preview.text.as_ref().expect("loaded file text");
    assert!(loaded.contents.contains("// line 12: fn step_12() {}"));
    assert!(support::a11y_tree(&mut visual).contains("// line 12: fn step_12() {}"));

    // 2. Press src/missing.rs -> real server fails and preview shows the error view.
    let missing_ref =
        support::bounds_of(&mut visual, "message-text-link-1").expect("missing.rs link");
    visual.simulate_click(missing_ref.center(), Modifiers::none());
    support::draw(&mut visual);
    wait_until_pumped(
        &mut visual,
        window,
        started,
        "missing file error view",
        |visual| visual.debug_bounds(FILE_PREVIEW_ERROR_ID).is_some(),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_none());
    let missing_tree = support::a11y_tree(&mut visual);
    assert!(missing_tree.contains(file_preview_texts::REASON_FILE_ACCESS_FAILED_TEXT));
    assert!(missing_tree.contains("src/missing.rs"));

    // 3. Press ./subdir -> real server returns not-a-file (spec 16 E2) and error view shows.
    let folder_ref = support::bounds_of(&mut visual, "message-text-link-2").expect("subdir link");
    visual.simulate_click(folder_ref.center(), Modifiers::none());
    support::draw(&mut visual);
    wait_until_pumped(
        &mut visual,
        window,
        started,
        "folder error view",
        |visual| {
            visual.debug_bounds(FILE_PREVIEW_ERROR_ID).is_some()
                && support::a11y_tree(visual).contains(file_preview_texts::REASON_NOT_A_FILE_TEXT)
        },
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_none());

    cx.update(|app| app.quit());
    cx.run_until_parked();
}
