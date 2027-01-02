#![allow(dead_code)]

pub mod agent;
pub mod composer;
pub mod file_preview;
pub mod queue;
pub mod real_server;
pub mod recording_text_system;
pub mod state_wait;
pub mod stop;
pub mod thread_actions_fix;
pub mod timeline_model;

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{
    AppContext, Bounds, Entity, KeyDownEvent, KeyUpEvent, Keystroke, Pixels, TestAppContext,
    VisualTestContext,
};
use raktar_app::OpenPartsState;
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::AppRuntime;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::storage::FileStateStore;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{ConnectionState, ConnectionUpdate};

const FIRST_SNAPSHOT_LIMIT: Duration = Duration::from_secs(5);
const FIRST_SNAPSHOT_STEP: Duration = Duration::from_millis(10);

pub fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

pub fn draw_requested_frames(cx: &mut VisualTestContext, limit: usize) {
    for _ in 0..limit {
        let requested = cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.simulate_next_frame(cx)
        });
        cx.run_until_parked();
        if requested == 0 {
            return;
        }
    }
    panic!("the app kept asking for frames");
}

pub fn activate(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
}

pub fn key_down(cx: &mut VisualTestContext, key: &'static str, is_held: bool) {
    cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke::parse(key).expect("keystroke"),
        is_held,
        prefer_character_input: false,
    });
}

pub fn key_up(cx: &mut VisualTestContext, key: &'static str) {
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse(key).expect("keystroke"),
    });
}

pub fn press(cx: &mut VisualTestContext, key: &'static str) {
    key_down(cx, key, false);
    key_up(cx, key);
}

pub fn open_parts(cx: &mut TestAppContext) -> Entity<OpenPartsState> {
    cx.update(|cx| cx.new(|_| OpenPartsState::new()))
}

pub fn connected_snapshot(identity: &str) -> ShellEvent {
    connected_snapshot_optional(Some(identity))
}

pub fn connected_snapshot_optional(identity: Option<&str>) -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Connected,
        failure: None,
        retry_delay: None,
        identity: identity.map(str::to_string),
        address_generation: 0,
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    })
}

pub fn wait_for_first_worker_snapshot(handle: &ShellHandle) {
    let deadline = Instant::now() + FIRST_SNAPSHOT_LIMIT;
    while Instant::now() < deadline {
        if handle
            .drain_events()
            .into_iter()
            .any(|event| matches!(event, ShellEvent::Snapshot(_)))
        {
            return;
        }
        thread::sleep(FIRST_SNAPSHOT_STEP);
    }
    panic!("the shell worker did not send its first snapshot");
}

pub fn spawn_unstarted_worker(path: &Path) -> ShellHandle {
    let launcher = LocalServerLauncher::with_binary(
        LauncherConfig::new(path.to_path_buf()),
        PathBuf::from("unused-server.exe"),
    )
    .expect("create launcher");
    let shell = LocalConnectionShell::new(launcher);
    let handle = ShellHandle::spawn(shell, Instant::now()).expect("spawn shell worker");
    wait_for_first_worker_snapshot(&handle);
    handle
}

pub fn install_shell_runtime(
    cx: &mut TestAppContext,
    path: &Path,
    width: i32,
    height: i32,
    shell: ShellHandle,
) {
    let placement = Placement {
        x: 0,
        y: 0,
        width,
        height,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            Some(shell),
            PlacementTracker::new(placement),
            Some(FileStateStore::new(path)),
            Instant::now(),
        ));
    });
}

pub fn a11y_tree(cx: &mut VisualTestContext) -> String {
    cx.simulate_accessibility_activation();
    draw(cx);
    cx.update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default()
}

/// Strip GPUI's Rust Debug wrapper `Name("...")` from `debug_a11y_tree_json()` `element_id` values.
pub fn normalize_element_id(raw: &str) -> &str {
    raw.strip_prefix("Name(\"")
        .and_then(|rest| rest.strip_suffix("\")"))
        .unwrap_or(raw)
}

pub fn bounds_of(cx: &mut VisualTestContext, selector: &str) -> Option<Bounds<Pixels>> {
    let key: &'static str = Box::leak(selector.to_string().into_boxed_str());
    cx.debug_bounds(key)
}

const SCROLL_INTO_VIEW_MAX_STEPS: usize = 12;
const SCROLL_INTO_VIEW_LINES: f32 = 3.0;
const SCROLL_INTO_VIEW_MARGIN: f32 = 4.0;
const SCROLL_INTO_VIEW_TOLERANCE: f32 = 1.0;

/// Scroll a container with wheel events until a control lies in view, then click it.
pub fn scroll_into_view_and_click(
    visual: &mut VisualTestContext,
    container_selector: &str,
    target_selector: &str,
) {
    for _ in 0..SCROLL_INTO_VIEW_MAX_STEPS {
        let container = bounds_of(visual, container_selector).expect("container bounds");
        let target = bounds_of(visual, target_selector).expect("control bounds");
        let delta_y = if target.bottom().as_f32()
            > container.bottom().as_f32() - SCROLL_INTO_VIEW_MARGIN
        {
            -SCROLL_INTO_VIEW_LINES
        } else if target.origin.y.as_f32() < container.origin.y.as_f32() + SCROLL_INTO_VIEW_MARGIN {
            SCROLL_INTO_VIEW_LINES
        } else {
            break;
        };
        let at = container.center();
        visual.simulate_mouse_move(at, None::<gpui::MouseButton>, gpui::Modifiers::none());
        draw(visual);
        visual.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Lines(gpui::point(0.0, delta_y)),
            ..Default::default()
        });
        draw(visual);
    }
    let container = bounds_of(visual, container_selector).expect("container bounds");
    let bounds = bounds_of(visual, target_selector).expect("control bounds");
    assert!(
        bounds.origin.y.as_f32() >= container.origin.y.as_f32() - SCROLL_INTO_VIEW_TOLERANCE
            && bounds.bottom().as_f32() <= container.bottom().as_f32() + SCROLL_INTO_VIEW_TOLERANCE
            && bounds.origin.x.as_f32() >= container.origin.x.as_f32() - SCROLL_INTO_VIEW_TOLERANCE
            && bounds.right().as_f32() <= container.right().as_f32() + SCROLL_INTO_VIEW_TOLERANCE,
        "control {target_selector} did not enter {container_selector}: target={bounds:?} container={container:?}",
    );
    visual.simulate_click(bounds.center(), gpui::Modifiers::none());
    draw(visual);
}

const FAKE_AGENT_BINARY_ENV: &str = "RAKTAR_FAKE_AGENT_BIN";
const FAKE_AGENT_BINARY_STEM: &str = "raktar-fake-agent";
const MAX_ANCESTOR_DEPTH: usize = 6;

/// Find the test agent binary in the Cargo target folder, or from the test override.
pub fn find_fake_agent_binary() -> PathBuf {
    if let Some(path) = std::env::var_os(FAKE_AGENT_BINARY_ENV) {
        return PathBuf::from(path);
    }
    let name = format!("{FAKE_AGENT_BINARY_STEM}{}", std::env::consts::EXE_SUFFIX);
    let current = std::env::current_exe().expect("current test executable");
    let Some(directory) = current.parent() else {
        panic!("the test executable has no folder");
    };
    for ancestor in directory.ancestors().take(MAX_ANCESTOR_DEPTH) {
        let candidate = ancestor.join(&name);
        if candidate.is_file() {
            return candidate;
        }
    }
    panic!("the test agent binary {name} was not found");
}
