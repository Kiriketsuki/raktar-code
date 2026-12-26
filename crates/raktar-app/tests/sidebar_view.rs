mod support;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, FocusHandle, InputEvent, Modifiers, MouseButton,
    MouseDownEvent, Pixels, TestAppContext, VisualTestContext, Window, point, px, size,
};
use raktar_app::dialog::{Dialog, DialogView};
use raktar_app::environment_bindings::{KeyboardBindingRule, KeyboardBindings};
use raktar_app::environment_data::{
    EnvironmentAction, EnvironmentDataController, EnvironmentEvent, EnvironmentViewData,
};
use raktar_app::local_state::SidebarState;
use raktar_app::main_window::{
    AppRuntime, MainWindow, install_quit_observer, open_main_window, reopen_main_window,
};
use raktar_app::route_view::{CatalogData, Route};
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::shortcuts::{Platform, effective_sidebar_toggle_chord, shortcut_label};
use raktar_app::sidebar_view::{
    SIDEBAR_OVERLAY_DIM_ID, SIDEBAR_PANEL_ID, SIDEBAR_TOGGLE_ID, sidebar_control_tooltip,
};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::texts;
use raktar_app::theme::MACOS_TRAFFIC_LIGHTS_WIDTH;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_wire::EnvironmentSnapshot;
use serde_json::json;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const WAIT_LIMIT: Duration = Duration::from_secs(5);
const WAIT_STEP: Duration = Duration::from_millis(10);
const CONTROL_LEFT_WITHOUT_TRAFFIC_LIGHTS: f32 = 0.0;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-sidebar-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn toggle_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-b"
    } else {
        "ctrl-b"
    }
}

fn binding_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-k"
    } else {
        "ctrl-k"
    }
}

fn binding_key_j() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-j"
    } else {
        "ctrl-j"
    }
}

fn environment_data(chords: &[&str]) -> EnvironmentViewData {
    let now = Instant::now();
    let (controller, actions) =
        EnvironmentDataController::new().apply(EnvironmentEvent::Connected, now);
    let token = match actions.as_slice() {
        [EnvironmentAction::Subscribe(token)] => *token,
        other => panic!("expected subscribe, got {other:?}"),
    };
    let effective: Vec<_> = chords
        .iter()
        .map(|chord| json!({"action": "sidebar_show_hide", "chord": *chord}))
        .collect();
    let snapshot = EnvironmentSnapshot {
        environment_profile: json!({"environment_identity": "env-1", "display_name": "Workstation", "platform": {"os": "windows", "architecture": "x86_64"}, "server_version": env!("CARGO_PKG_VERSION"), "protocol_version": 1}),
        server_settings: json!({"display_name": "Workstation"}),
        keyboard_bindings: json!({"effective": effective, "problems": []}),
        provider_records: json!([]),
        local_agent_settings: json!([]),
        startup_report: None,
    };
    let event = EnvironmentEvent::Snapshot(token, Box::new(snapshot));
    controller.apply(event, now).0.view().clone()
}

fn binding_tooltip(label: &str, chord: &str) -> String {
    let bindings = KeyboardBindings {
        effective: vec![KeyboardBindingRule {
            action: "sidebar_show_hide".to_string(),
            chord: chord.to_string(),
            condition: None,
        }],
        problems: Vec::new(),
    };
    let chord = effective_sidebar_toggle_chord(Some(&bindings)).expect("sidebar chord");
    format!("{label} ({})", shortcut_label(&chord, Platform::current()))
}

fn wait_for(mut condition: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < WAIT_LIMIT {
        if condition() {
            return true;
        }
        std::thread::sleep(WAIT_STEP);
    }
    condition()
}

fn with_main_view<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut gpui::Context<MainWindow>) -> R,
) -> R {
    visual
        .update_window(window, |root, window, cx| {
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main view");
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn open_raw(
    cx: &mut TestAppContext,
    name: &str,
    width: i32,
    height: i32,
    prepare: impl FnOnce(&TempDir, &FileStateStore),
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
    prepare(&dir, &store);
    let placement = Placement {
        x: 0,
        y: 0,
        width,
        height,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        install_quit_observer(app);
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::draw(&mut visual);
    (dir, window, visual)
}

fn open_at(
    cx: &mut TestAppContext,
    name: &str,
    width: i32,
    height: i32,
    prepare: impl FnOnce(&TempDir, &FileStateStore),
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_raw(cx, name, width, height, prepare);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
        cx.notify();
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn focus(visual: &mut VisualTestContext, window: AnyWindowHandle, handle: &FocusHandle) {
    with_main_view(visual, window, |_view, window, cx| {
        window.focus(handle, cx);
    });
    support::draw(visual);
}

fn is_focused(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    handle: &FocusHandle,
) -> bool {
    with_main_view(visual, window, |_view, window, _cx| {
        handle.is_focused(window)
    })
}

fn toggle_focus(visual: &mut VisualTestContext, window: AnyWindowHandle) -> FocusHandle {
    with_main_view(visual, window, |view, _window, _cx| {
        view.sidebar_toggle_focus().clone()
    })
}

fn overlay_focus(visual: &mut VisualTestContext, window: AnyWindowHandle) -> FocusHandle {
    with_main_view(visual, window, |view, _window, _cx| {
        view.sidebar_overlay_focus().clone()
    })
}

fn poll_main(visual: &mut VisualTestContext, window: AnyWindowHandle, now: Duration) {
    with_main_view(visual, window, |view, _window, cx| {
        view.poll_at(now, cx);
    });
}

fn press_toggle(visual: &mut VisualTestContext) {
    support::press(visual, toggle_key());
    support::draw(visual);
}

fn control_bounds(visual: &mut VisualTestContext) -> Bounds<Pixels> {
    visual
        .debug_bounds(SIDEBAR_TOGGLE_ID)
        .expect("sidebar control")
}

fn checked_control_bounds(visual: &mut VisualTestContext) -> Bounds<Pixels> {
    let bounds = control_bounds(visual);
    let expected_left = if cfg!(target_os = "macos") {
        MACOS_TRAFFIC_LIGHTS_WIDTH
    } else {
        CONTROL_LEFT_WITHOUT_TRAFFIC_LIGHTS
    };
    assert!((bounds.origin.x.as_f32() - expected_left).abs() < 0.5);
    bounds
}

fn frame_at(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
) -> raktar_app::sidebar_frame::SidebarFrame {
    with_main_view(visual, window, |view, _window, _cx| {
        view.sidebar_frame().clone()
    })
}

#[gpui::test]
fn b21_b34_b51_b52_b65_a19_a27_wide_sidebar_control_tooltip_and_parts(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "wide-parts", 1100, 700, |_, _| {});
    let panel = visual.debug_bounds(SIDEBAR_PANEL_ID).expect("panel");
    assert!((panel.size.width.as_f32() - 256.0).abs() < 0.5);
    let header = visual.debug_bounds("sidebar-header").expect("header");
    let list = visual.debug_bounds("sidebar-list").expect("list");
    let footer = visual.debug_bounds("sidebar-footer").expect("footer");
    assert!((header.size.height.as_f32() - 39.0).abs() < 0.5);
    assert!((footer.size.height.as_f32() - 39.0).abs() < 0.5);
    assert!((header.origin.y.as_f32() - panel.origin.y.as_f32()).abs() < 1.0);
    assert!(
        (list.origin.y.as_f32() - (header.origin.y.as_f32() + header.size.height.as_f32())).abs()
            < 1.0
    );
    assert!(list.size.height.as_f32() > 0.0);
    assert!(
        (panel.origin.y.as_f32() + panel.size.height.as_f32()
            - (footer.origin.y.as_f32() + footer.size.height.as_f32()))
        .abs()
            < 1.0
    );
    let before = checked_control_bounds(&mut visual);
    assert!(before.origin.y.as_f32() < 36.5);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Hide sidebar"));
    assert!(tree.contains("\"label\": \"Sidebar\""));
    assert!(tree.contains("Threads"));
    assert!(tree.contains("\"role\": \"List\""));
    assert!(!tree.contains("Sidebar header"));
    assert!(!tree.contains("Sidebar footer"));
    let view_model = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.sidebar_frame().view()
    });
    let chord = effective_sidebar_toggle_chord(None).expect("default sidebar chord");
    let tooltip = sidebar_control_tooltip(&view_model, Platform::current(), &chord);
    let shortcut = shortcut_label(&chord, Platform::current());
    let expected = format!("Hide sidebar ({shortcut})");
    assert_eq!(tooltip, expected);
    assert!(tree.contains(&expected));
    press_toggle(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    let after = control_bounds(&mut visual);
    assert_eq!(after.origin.x, before.origin.x);
    assert_eq!(after.origin.y, before.origin.y);
    let collapsed = support::a11y_tree(&mut visual);
    assert!(collapsed.contains("Show sidebar"));
    assert!(!collapsed.contains("Hide sidebar"));
}

#[gpui::test]
fn b22_b25_e14_a12_a14_boot_screen_ignores_shortcut_and_shows_no_control(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_raw(cx, "boot", 1100, 700, |_, _| {});
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    assert!(visual.debug_bounds(SIDEBAR_TOGGLE_ID).is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(!tree.contains("Show sidebar"));
    assert!(!tree.contains("Hide sidebar"));
    press_toggle(&mut visual);
    let frame = frame_at(&mut visual, window);
    assert!(!frame.has_sidebar());
    assert!(frame.saved_open());
    assert!(!frame.overlay_open());
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    assert!(visual.debug_bounds(SIDEBAR_TOGGLE_ID).is_none());
}

#[gpui::test]
fn b23_b24_a13_b25_a27_narrow_overlay_opens_closes_and_resizes(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "narrow", 700, 600, |_, _| {});
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    control_bounds(&mut visual);
    press_toggle(&mut visual);
    let panel = visual
        .debug_bounds(SIDEBAR_PANEL_ID)
        .expect("overlay panel");
    assert!((panel.size.width.as_f32() - 688.0).abs() < 0.5);
    let dim = visual.debug_bounds(SIDEBAR_OVERLAY_DIM_ID).expect("dim");
    assert!((dim.size.width.as_f32() - 12.0).abs() < 0.5);
    assert!((dim.origin.x.as_f32() - 688.0).abs() < 0.5);
    assert!(visual.debug_bounds(SIDEBAR_TOGGLE_ID).is_none());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    control_bounds(&mut visual);
    press_toggle(&mut visual);
    assert!(frame_at(&mut visual, window).overlay_open());
    visual.simulate_resize(size(px(1100.0), px(600.0)));
    visual.run_until_parked();
    support::draw(&mut visual);
    let frame = frame_at(&mut visual, window);
    assert!(!frame.overlay_open());
    assert_eq!(frame.width(), 1100);
    let docked = visual.debug_bounds(SIDEBAR_PANEL_ID).expect("docked");
    assert!(docked.origin.x.as_f32().abs() < 0.5);
    assert!(visual.debug_bounds(SIDEBAR_OVERLAY_DIM_ID).is_none());
    visual.simulate_resize(size(px(700.0), px(600.0)));
    visual.run_until_parked();
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    assert!(visual.debug_bounds(SIDEBAR_OVERLAY_DIM_ID).is_none());
}

#[gpui::test]
fn b53_a28_overlay_gap_dims_outside_press_and_navigation_close(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "overlay-close", 600, 600, |_, _| {});
    press_toggle(&mut visual);
    let panel = visual.debug_bounds(SIDEBAR_PANEL_ID).expect("panel");
    assert!((panel.size.width.as_f32() - 588.0).abs() < 0.5);
    let dim = visual.debug_bounds(SIDEBAR_OVERLAY_DIM_ID).expect("dim");
    assert!((dim.size.width.as_f32() - 12.0).abs() < 0.5);
    assert!((dim.origin.x.as_f32() - 588.0).abs() < 0.5);
    visual.simulate_click(point(px(100.0), px(100.0)), Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    visual.simulate_click(point(px(400.0), px(200.0)), Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    visual.simulate_click(point(px(594.0), px(200.0)), Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    press_toggle(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Draft {
                draft_id: "d1".to_string(),
            },
            window,
            cx,
        );
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    press_toggle(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    press_toggle(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.close_overlay_for_navigation(window, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
}

#[gpui::test]
fn b53_b48_a25_a28_overlay_escape_dialog_takes_priority_and_focus_returns(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "overlay-escape", 600, 600, |_, _| {});
    let toggle = toggle_focus(&mut visual, window);
    focus(&mut visual, window, &toggle);
    press_toggle(&mut visual);
    let overlay = overlay_focus(&mut visual, window);
    assert!(is_focused(&mut visual, window, &overlay));
    let parts = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.open_parts().clone()
    });
    let dialog = visual.new(|cx| DialogView::new(cx, parts));
    dialog.update_in(&mut visual, |dialog, window, cx| {
        dialog.open(
            Dialog::new("Delete thread", "This clears history.", "Delete"),
            window,
            cx,
        );
    });
    focus(&mut visual, window, &overlay);
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(!dialog.read_with(&visual, |dialog, _| dialog.is_open()));
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    assert!(is_focused(&mut visual, window, &toggle));
    support::key_down(&mut visual, "escape", true);
    support::key_up(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
}

#[gpui::test]
fn b53_a28_top_bar_and_window_button_presses_close_the_overlay(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "overlay-top-press", 600, 600, |_, _| {});
    press_toggle(&mut visual);
    let drag = visual
        .debug_bounds("top-bar-drag")
        .expect("top bar drag area");
    let propagate = press_with_result(&mut visual, window, drag.center());
    support::draw(&mut visual);
    assert!(propagate);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    for id in ["window-minimize", "window-maximize", "window-close"] {
        if cfg!(not(target_os = "macos")) {
            press_toggle(&mut visual);
            let button = visual.debug_bounds(id).expect("window button");
            let propagate = press_with_result(&mut visual, window, button.center());
            support::draw(&mut visual);
            assert!(propagate, "{id} keeps its window action");
            assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none(), "{id}");
        } else {
            assert!(visual.debug_bounds(id).is_none(), "{id} is absent on macOS");
        }
    }
}

fn press_with_result(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    position: gpui::Point<Pixels>,
) -> bool {
    let result = visual
        .update_window(window, |_, window, cx| {
            let event = MouseDownEvent {
                position,
                button: MouseButton::Left,
                modifiers: Modifiers::none(),
                click_count: 1,
                first_mouse: false,
            };
            window.dispatch_event(event.to_platform_input(), cx)
        })
        .expect("dispatch mouse down");
    visual.run_until_parked();
    result.propagate
}

#[gpui::test]
fn b22_b23_a12_keyboard_toggle_keeps_focus_and_saves_after_500_ms(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_at(cx, "wide-save", 1100, 700, |_, _| {});
    let toggle = toggle_focus(&mut visual, window);
    focus(&mut visual, window, &toggle);
    press_toggle(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    assert!(is_focused(&mut visual, window, &toggle));
    let frame = frame_at(&mut visual, window);
    assert!(!frame.saved_open());
    assert!(!dir.path().join("sidebar.json").exists());
    poll_main(&mut visual, window, Duration::from_millis(499));
    assert!(!dir.path().join("sidebar.json").exists());
    poll_main(&mut visual, window, Duration::from_secs(600));
    let store = FileStateStore::new(dir.path());
    assert!(wait_for(|| {
        with_main_view(&mut visual, window, |view, _window, cx| {
            view.poll_state_writes_due(cx);
            !view.state_writes_pending(cx)
        }) && store.load_state().sidebar.sidebar_open == Some(false)
    }));
}

#[gpui::test]
fn spec14_b23_b28_saved_closed_sidebar_restores_on_a_new_start(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "restore", 1100, 700, |_dir, store| {
        store
            .save_sidebar(&SidebarState::new().set_sidebar_open(false))
            .expect("save sidebar");
    });
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    let frame = frame_at(&mut visual, window);
    assert!(!frame.saved_open());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Show sidebar"));
    assert!(!tree.contains("Hide sidebar"));
}

#[gpui::test]
fn spec14_e11_corrupt_sidebar_file_starts_shown(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "corrupt-sidebar", 1100, 700, |dir, _store| {
        fs::write(dir.path().join("sidebar.json"), b"{not json").expect("write corrupt sidebar");
    });
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    assert!(frame_at(&mut visual, window).saved_open());
}

#[gpui::test]
fn b24_spec14_narrow_toggle_changes_overlay_only_and_saves_nothing(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_at(cx, "narrow-save", 700, 600, |_, _| {});
    press_toggle(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    assert!(frame_at(&mut visual, window).saved_open());
    poll_main(&mut visual, window, Duration::from_secs(600));
    assert!(!dir.path().join("sidebar.json").exists());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    poll_main(&mut visual, window, Duration::from_secs(600));
    assert!(!dir.path().join("sidebar.json").exists());
}

#[gpui::test]
fn spec14_b27_close_flushes_the_pending_sidebar_write(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_at(cx, "close-flush", 1100, 700, |_, _| {});
    press_toggle(&mut visual);
    poll_main(&mut visual, window, Duration::from_millis(499));
    assert!(!dir.path().join("sidebar.json").exists());
    assert!(visual.simulate_close());
    let store = FileStateStore::new(dir.path());
    assert_eq!(store.load_state().sidebar.sidebar_open, Some(false));
}

#[gpui::test]
fn spec14_b27_quit_flushes_the_pending_sidebar_write(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_at(cx, "quit-flush", 1100, 700, |_, _| {});
    press_toggle(&mut visual);
    poll_main(&mut visual, window, Duration::from_millis(499));
    assert!(!dir.path().join("sidebar.json").exists());
    cx.update(|app| app.shutdown());
    let store = FileStateStore::new(dir.path());
    assert_eq!(store.load_state().sidebar.sidebar_open, Some(false));
}

#[gpui::test]
fn b30_b236_binding_change_updates_open_window_keys_and_labels(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "binding-change", 1100, 700, |_, _| {});
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(support::connected_snapshot("env-1"), Duration::ZERO, cx);
        view.apply_shell_event(
            ShellEvent::Environment(environment_data(&["primary+k"])),
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    let hidden = binding_tooltip(texts::SIDEBAR_HIDE_LABEL, "primary+k");
    assert!(support::a11y_tree(&mut visual).contains(&hidden));
    support::press(&mut visual, toggle_key());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    support::press(&mut visual, binding_key());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    let shown = binding_tooltip(texts::SIDEBAR_SHOW_LABEL, "primary+k");
    assert!(support::a11y_tree(&mut visual).contains(&shown));
    support::press(&mut visual, toggle_key());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
}

#[gpui::test]
fn y2_sidebar_uses_all_bindings_and_labels_first(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "multi-bindings", 1100, 700, |_, _| {});
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(support::connected_snapshot("env-1"), Duration::ZERO, cx);
        view.apply_shell_event(
            ShellEvent::Environment(environment_data(&["primary+k", "primary+j"])),
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    let hidden = binding_tooltip(texts::SIDEBAR_HIDE_LABEL, "primary+k");
    assert!(support::a11y_tree(&mut visual).contains(&hidden));
    support::press(&mut visual, toggle_key());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    support::press(&mut visual, binding_key());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    support::press(&mut visual, binding_key_j());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
}

#[gpui::test]
fn b12_reopened_window_gets_last_data_and_working_shortcut(cx: &mut TestAppContext) {
    let data = environment_data(&["primary+k"]);
    let (_dir, window, mut visual) = open_at(cx, "reopen", 1100, 700, |_, _| {});
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(support::connected_snapshot("env-1"), Duration::ZERO, cx);
        view.apply_shell_event(ShellEvent::Environment(data.clone()), Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    let hidden = binding_tooltip(texts::SIDEBAR_HIDE_LABEL, "primary+k");
    assert!(support::a11y_tree(&mut visual).contains(&hidden));
    visual.update(|window, _| window.remove_window());
    drop(visual);
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
    cx.update(reopen_main_window);
    cx.run_until_parked();
    let next_window = cx.windows()[0];
    let mut next_visual = VisualTestContext::from_window(next_window, cx);
    support::draw(&mut next_visual);
    with_main_view(&mut next_visual, next_window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
        view.apply_shell_event(support::connected_snapshot("env-1"), Duration::ZERO, cx);
        view.apply_catalog_data(CatalogData::default(), cx);
        view.apply_shell_event(ShellEvent::Environment(data.clone()), Duration::ZERO, cx);
    });
    support::draw(&mut next_visual);
    assert!(support::a11y_tree(&mut next_visual).contains(&hidden));
    support::press(&mut next_visual, toggle_key());
    support::draw(&mut next_visual);
    assert!(next_visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    support::press(&mut next_visual, binding_key());
    support::draw(&mut next_visual);
    assert!(next_visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
}
