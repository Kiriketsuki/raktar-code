//! Real-server window test for path references opening the file preview over the real HTTP route.
//! Covers spec 11 B53, B57, B59, A16 and spec 16 B14, B15, B23, E2,
//! plus area 16 rows 16-A3-02, 16-A3-03, 16-A3-06, 16-A4-05, 16-A5-07, 16-A5-09, 16-A6-12, 16-A19-04.

mod support;

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::file_preview_model::effective_marked_line;
use raktar_app::file_preview_texts;
use raktar_app::file_preview_view::{
    FILE_PREVIEW_COPY_ID, FILE_PREVIEW_EMPTY_ID, FILE_PREVIEW_ERROR_ID, FILE_PREVIEW_LINES_ID,
    FILE_PREVIEW_MARKED_LINE_ID,
};
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{AppRuntime, install_quit_observer, open_main_window};
use raktar_app::route_view::{Route, ThreadData};
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::texts;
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
const MAIN_LINE_COUNT: usize = 200;
const CENTER_TARGET_LINE: u32 = 120;
const CLAMP_TARGET_LINE: u32 = 999;
const PREVIEW_CENTER_TOLERANCE: f32 = 36.0;
const SETTLE_DRAWS: usize = 10;
const SENSITIVE_FOLDER: &str = "sensitive-values";
const SENSITIVE_FILE: &str = "v-secret.value";
const SENSITIVE_CONTENT: &str = "top-secret-value-never-previewed";

fn numbered_main_rs() -> String {
    (1..=MAIN_LINE_COUNT)
        .map(|line| format!("// line {line}: fn step_{line}() {{}}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn prepare_workspace(root: &Path, home: &Path) {
    let src = home.join("src");
    fs::create_dir_all(&src).expect("create src");
    fs::write(src.join("main.rs"), numbered_main_rs()).expect("write src/main.rs");
    fs::write(src.join("empty.txt"), "").expect("write src/empty.txt");
    fs::create_dir_all(home.join("subdir")).expect("create subdir");
    fs::write(root.join("outside.txt"), "outside file text\n").expect("write outside.txt");
    let sensitive_dir = home.join(SENSITIVE_FOLDER);
    fs::create_dir_all(&sensitive_dir).expect("create sensitive-values");
    fs::write(sensitive_dir.join(SENSITIVE_FILE), SENSITIVE_CONTENT).expect("write value record");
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
        .for_identity(shell.live_connection().1)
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
        .for_identity(shell.live_connection().1)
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
        .for_identity(shell.live_connection().1)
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
        .for_identity(shell.live_connection().1)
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
}

fn real_server_thread_data(environment_id: &str) -> ThreadData {
    let text = format!(
        "Check `src/main.rs:{CENTER_TARGET_LINE}`, `src/main.rs:{CLAMP_TARGET_LINE}`, \
         `src/empty.txt`, `src/missing.rs`, `./subdir`, `../outside.txt`, \
         and `./{SENSITIVE_FOLDER}/{SENSITIVE_FILE}`."
    );
    ThreadData {
        environment_id: Some(environment_id.to_string()),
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
    window: AnyWindowHandle,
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

fn click_link(visual: &mut VisualTestContext, selector: &str) {
    let bounds = support::bounds_of(visual, selector)
        .unwrap_or_else(|| panic!("missing link selector {selector}"));
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

fn settle_draws(visual: &mut VisualTestContext) {
    for _ in 0..SETTLE_DRAWS {
        support::draw(visual);
    }
}

fn a11y_contains_text(tree: &str, needle: &str) -> bool {
    let root: serde_json::Value = serde_json::from_str(tree).expect("a11y json");
    let Some(nodes) = root.get("nodes").and_then(serde_json::Value::as_object) else {
        return false;
    };
    nodes.values().any(|node| {
        let Some(aria) = node.get("aria") else {
            return false;
        };
        ["label", "value", "description"].iter().any(|field| {
            aria.get(*field)
                .and_then(serde_json::Value::as_str)
                .is_some_and(|text| text.contains(needle))
        })
    })
}

fn assert_16_a3_02_and_06_open_and_center(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
) {
    click_link(visual, "message-text-link-0");
    wait_until_pumped(
        visual,
        window,
        started,
        "16-A3-02/16-A3-06 preview loaded",
        |visual| {
            visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_some()
                && visual.debug_bounds(FILE_PREVIEW_MARKED_LINE_ID).is_some()
        },
    );
    settle_draws(visual);
    let state = with_main_view(visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    assert!(state.is_open());
    assert_eq!(state.tabs().len(), 1);
    let active = state.active_tab().expect("active preview tab");
    assert_eq!(active.title(), "main.rs");
    assert_eq!(active.preview_line_target(), Some(CENTER_TARGET_LINE));
    let preview = active.file_preview().expect("preview state");
    let loaded = preview.text.as_ref().expect("loaded file text");
    assert!(loaded.contents.contains("// line 120: fn step_120() {}"));
    let view_bounds = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines bounds");
    let marked_bounds = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("marked line 120 bounds");
    let marked_mid = marked_bounds.origin.y.as_f32() + marked_bounds.size.height.as_f32() / 2.0;
    let view_mid = view_bounds.origin.y.as_f32() + view_bounds.size.height.as_f32() / 2.0;
    assert!(
        (marked_mid - view_mid).abs() <= PREVIEW_CENTER_TOLERANCE,
        "16-A3-06 line 120 must center: marked={marked_bounds:?} view={view_bounds:?}"
    );
    assert!(support::a11y_tree(visual).contains("// line 120: fn step_120() {}"));
}

fn assert_16_a3_03_and_06_reuse_and_clamp(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
) {
    click_link(visual, "message-text-link-1");
    wait_until_pumped(
        visual,
        window,
        started,
        "16-A3-03/16-A3-06 tab reuse and clamp",
        |visual| {
            let state = with_main_view(visual, window, |view, _window, _cx| {
                view.current_work_panel_state()
            });
            state
                .active_tab()
                .is_some_and(|tab| tab.preview_line_target() == Some(CLAMP_TARGET_LINE))
                && visual.debug_bounds(FILE_PREVIEW_MARKED_LINE_ID).is_some()
                && support::a11y_tree(visual).contains("// line 200: fn step_200() {}")
        },
    );
    settle_draws(visual);
    let state = with_main_view(visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    assert_eq!(state.tabs().len(), 1, "16-A3-03 must keep one tab per path");
    let active = state.active_tab().expect("reused preview tab");
    assert_eq!(active.title(), "main.rs");
    assert_eq!(active.preview_line_target(), Some(CLAMP_TARGET_LINE));
    let loaded = active
        .file_preview()
        .and_then(|preview| preview.text.as_ref())
        .expect("loaded main.rs text");
    assert_eq!(
        effective_marked_line(active.preview_line_target(), loaded.line_count()),
        Some(MAIN_LINE_COUNT as u32)
    );
    assert!(support::a11y_tree(visual).contains("// line 200: fn step_200() {}"));
}

fn assert_16_a4_05_empty_file(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
) {
    click_link(visual, "message-text-link-2");
    wait_until_pumped(
        visual,
        window,
        started,
        "16-A4-05 empty file view",
        |visual| visual.debug_bounds(FILE_PREVIEW_EMPTY_ID).is_some(),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_ERROR_ID).is_none());
    assert!(visual.debug_bounds(FILE_PREVIEW_COPY_ID).is_none());
    let tree = support::a11y_tree(visual);
    assert!(tree.contains(file_preview_texts::EMPTY_FILE_TEXT));
}

fn assert_16_a5_07_missing_file(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
    workspace_folder: &str,
) {
    click_link(visual, "message-text-link-3");
    wait_until_pumped(
        visual,
        window,
        started,
        "16-A5-07 missing file error view",
        |visual| {
            visual.debug_bounds(FILE_PREVIEW_ERROR_ID).is_some()
                && support::a11y_tree(visual)
                    .contains(&file_preview_texts::attempted_path_text("src/missing.rs"))
        },
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_none());
    let tree = support::a11y_tree(visual);
    assert!(a11y_contains_text(
        &tree,
        file_preview_texts::REASON_FILE_ACCESS_FAILED_TEXT
    ));
    assert!(a11y_contains_text(
        &tree,
        &file_preview_texts::attempted_path_text("src/missing.rs")
    ));
    assert!(a11y_contains_text(
        &tree,
        &file_preview_texts::folder_path_text(workspace_folder)
    ));
}

fn assert_16_a5_09_folder_error(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
) {
    click_link(visual, "message-text-link-4");
    wait_until_pumped(
        visual,
        window,
        started,
        "16-A5-09 folder error view",
        |visual| {
            visual.debug_bounds(FILE_PREVIEW_ERROR_ID).is_some()
                && support::a11y_tree(visual).contains(file_preview_texts::REASON_NOT_A_FILE_TEXT)
        },
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_none());
    let tree = support::a11y_tree(visual);
    assert!(tree.contains(file_preview_texts::REASON_NOT_A_FILE_TEXT));
    assert!(tree.contains(&file_preview_texts::attempted_path_text("./subdir")));
}

fn assert_16_a6_12_outside_folder(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
) {
    click_link(visual, "message-text-link-5");
    wait_until_pumped(
        visual,
        window,
        started,
        "16-A6-12 outside folder error view",
        |visual| {
            let state = with_main_view(visual, window, |view, _window, _cx| {
                view.current_work_panel_state()
            });
            state
                .active_tab()
                .is_some_and(|tab| tab.title() == "outside.txt")
                && visual.debug_bounds(FILE_PREVIEW_ERROR_ID).is_some()
                && support::a11y_tree(visual)
                    .contains(file_preview_texts::REASON_PATH_OUTSIDE_FOLDER_TEXT)
        },
    );
    let tree = support::a11y_tree(visual);
    assert!(tree.contains(file_preview_texts::REASON_PATH_OUTSIDE_FOLDER_TEXT));
    assert!(!tree.contains(file_preview_texts::ATTEMPTED_PATH_PREFIX));
    assert!(!tree.contains("outside file text"));
}

fn assert_16_a19_04_value_record(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
) {
    click_link(visual, "message-text-link-6");
    wait_until_pumped(
        visual,
        window,
        started,
        "16-A19-04 value record error view",
        |visual| {
            let state = with_main_view(visual, window, |view, _window, _cx| {
                view.current_work_panel_state()
            });
            state
                .active_tab()
                .is_some_and(|tab| tab.title() == SENSITIVE_FILE)
                && visual.debug_bounds(FILE_PREVIEW_ERROR_ID).is_some()
                && support::a11y_tree(visual)
                    .contains(file_preview_texts::REASON_PATH_OUTSIDE_FOLDER_TEXT)
        },
    );
    let tree = support::a11y_tree(visual);
    assert!(tree.contains(file_preview_texts::REASON_PATH_OUTSIDE_FOLDER_TEXT));
    assert!(!tree.contains(file_preview_texts::ATTEMPTED_PATH_PREFIX));
    assert!(!tree.contains(SENSITIVE_CONTENT));
}

#[gpui::test]
fn b53_b57_b59_11_a16_16_a3_02_16_a3_03_16_a3_06_16_a4_05_16_a5_07_16_a5_09_16_a6_12_16_a19_04_real_server_previews(
    cx: &mut TestAppContext,
) {
    let root = TempDir::new("links-real-server");
    let home = root.path().join("home");
    prepare_workspace(root.path(), &home);
    let workspace_folder = home.to_string_lossy().into_owned();

    let (shell, environment_id, mut initial_events) = start_real_server(&home);
    let model = configure_fake_agent(&shell, &mut initial_events);
    create_project_and_thread(&shell, &mut initial_events, &home, model);

    let store = FileStateStore::new(&home);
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
    wait_until_pumped(
        &mut visual,
        window,
        started,
        "live empty thread snapshot from real server",
        |visual| support::a11y_tree(visual).contains(texts::TIMELINE_EMPTY_NOTE),
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(real_server_thread_data(&environment_id)), cx);
    });
    for _ in 0..4 {
        support::draw(&mut visual);
    }

    assert_16_a3_02_and_06_open_and_center(&mut visual, window, started);
    assert_16_a3_03_and_06_reuse_and_clamp(&mut visual, window, started);
    assert_16_a4_05_empty_file(&mut visual, window, started);
    assert_16_a5_07_missing_file(&mut visual, window, started, &workspace_folder);
    assert_16_a5_09_folder_error(&mut visual, window, started);
    assert_16_a6_12_outside_folder(&mut visual, window, started);
    assert_16_a19_04_value_record(&mut visual, window, started);

    cx.update(|app| app.quit());
    cx.run_until_parked();
}
