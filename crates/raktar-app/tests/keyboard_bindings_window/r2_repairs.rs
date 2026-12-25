//! Window tests for Round-2 repairs: recording cancel, scrolled-out rename, copy, focus return.

use super::support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, ClipboardItem, Modifiers, MouseButton, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, point, px,
};
use raktar_app::binding_dispatch::default_binding_rules;
use raktar_app::catalog_data::{PresentedRunRow, ProjectRow, ThreadRow};
use raktar_app::environment_bindings::{
    KeyboardBindingRule, KeyboardBindings, NEW_THREAD_ACTION, NEW_THREAD_DEFAULT_CHORD,
    NEW_THREAD_DEFAULT_CONDITION, NEW_THREAD_SECONDARY_DEFAULT_CHORD, SIDEBAR_SHOW_HIDE_ACTION,
};
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::EnvironmentParts;
use raktar_app::keyboard_bindings_model::{ResetBindingRequest, SaveBindingRequest};
use raktar_app::keyboard_bindings_page::{binding_record_id, binding_reset_id, binding_save_id};
use raktar_app::keyboard_bindings_texts as texts;
use raktar_app::keyboard_bindings_wiring::BindingCall;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::notices::{Notice, NoticeKind};
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::{CatalogData, Route};
use raktar_app::settings_model::SettingsPageId;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::shortcuts::Platform;
use raktar_app::sidebar_view::SIDEBAR_PANEL_ID;
use raktar_app::stop_host::StopCall;
use raktar_app::storage::FileStateStore;
use raktar_app::theme::{SIDEBAR_ROW_HEIGHT, SIDEBAR_WIDTH, TOP_BAR_HEIGHT, Theme};
use raktar_app::thread_list_view::thread_row_id;
use raktar_app::thread_rename_model::RenameTarget;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_view::WORK_PANEL_PANEL_ID;
use raktar_client::{
    BindingReply, BindingRule, ConnectionState, EmergencyStopInput, StopThreadInput,
};
use serde_json::json;

const ENV_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 700;

static NEXT_ID: AtomicUsize = AtomicUsize::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-kb-r2-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Default)]
struct RecordedBindings {
    saves: Mutex<Vec<SaveBindingRequest>>,
    resets: Mutex<Vec<ResetBindingRequest>>,
}

impl BindingCall for RecordedBindings {
    fn start_save(&self, request: SaveBindingRequest) {
        self.saves.lock().expect("saves").push(request);
    }

    fn start_reset(&self, request: ResetBindingRequest) {
        self.resets.lock().expect("resets").push(request);
    }
}

#[derive(Default)]
struct RecordedStops {
    count: AtomicUsize,
}

impl StopCall for RecordedStops {
    fn start_stop(&self, _command_id: String, _input: StopThreadInput) {
        self.count.fetch_add(1, Ordering::Relaxed);
    }

    fn start_emergency_stop(&self, _command_id: String, _input: EmergencyStopInput) {
        self.count.fetch_add(1, Ordering::Relaxed);
    }
}

fn primary_key(suffix: &str) -> &'static str {
    match (Platform::current(), suffix) {
        (Platform::MacOs, "b") => "cmd-b",
        (Platform::MacOs, "c") => "cmd-c",
        (Platform::MacOs, "shift-c") => "cmd-shift-c",
        (Platform::MacOs, "alt-c") => "cmd-alt-c",
        (Platform::MacOs, "k") => "cmd-k",
        (Platform::MacOs, "v") => "cmd-v",
        (Platform::MacOs, "w") => "cmd-w",
        (Platform::MacOs, "shift-o") => "cmd-shift-o",
        (_, "b") => "ctrl-b",
        (_, "c") => "ctrl-c",
        (_, "shift-c") => "ctrl-shift-c",
        (_, "alt-c") => "ctrl-alt-c",
        (_, "k") => "ctrl-k",
        (_, "v") => "ctrl-v",
        (_, "w") => "ctrl-w",
        (_, "shift-o") => "ctrl-shift-o",
        _ => panic!("unknown suffix {suffix}"),
    }
}

fn with_main_view<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut gpui::Window, &mut gpui::Context<MainWindow>) -> R,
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

fn connected_snapshot() -> ShellSnapshot {
    ShellSnapshot {
        view: LocalConnectionView {
            state: ConnectionState::Connected,
            reason: None,
            identity: Some(ENV_ID.to_string()),
            startup_notice: None,
            caches: Default::default(),
        },
        server_ready: true,
        readiness_seen: true,
    }
}

fn live_env(rules: Vec<KeyboardBindingRule>) -> EnvironmentViewData {
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({
            "environment_identity": ENV_ID,
            "display_name": "Workstation"
        })),
        server_settings: Arc::new(json!({ "display_name": "Workstation" })),
        keyboard_bindings: Arc::new(KeyboardBindings {
            effective: rules,
            problems: Vec::new(),
        }),
        provider_records: Arc::new(json!([])),
        local_agent_settings: Arc::new(Vec::new()),
        startup_report: Arc::new(None),
    }))
}

fn open_fixture(
    cx: &mut TestAppContext,
    name: &str,
    rules: Vec<KeyboardBindingRule>,
    threads: Vec<ThreadRow>,
    leave_welcome: bool,
) -> (
    TempDir,
    AnyWindowHandle,
    VisualTestContext,
    Arc<RecordedBindings>,
    Arc<RecordedStops>,
) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_WIDTH,
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(DevicePreferences::defaults());
        app.set_global(Theme::light());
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
    assert_eq!(cx.windows().len(), 1, "one window per TestAppContext");
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::draw(&mut visual);
    let bindings = Arc::new(RecordedBindings::default());
    let stops = Arc::new(RecordedStops::default());
    let first_id = threads.first().map(|row| row.thread_id.clone());
    let catalog = CatalogData {
        phase: raktar_client::CatalogPhase::Live,
        projects: Arc::new(vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor".to_string(),
            workspace_root: "/work".to_string(),
            updated_at: "2027-01-01T00:00:00Z".parse().ok(),
        }]),
        threads: Arc::new(threads),
    };
    let b_ref = Arc::clone(&bindings);
    let s_ref = Arc::clone(&stops);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.set_binding_call(b_ref);
        view.set_stop_call(s_ref);
        view.apply_shell_event(
            ShellEvent::Snapshot(connected_snapshot()),
            Duration::ZERO,
            cx,
        );
        view.apply_environment_data(live_env(rules), cx);
        view.apply_catalog_data(catalog, cx);
        if leave_welcome {
            view.welcome_start_without_agent(cx);
            if let Some(thread_id) = first_id {
                view.open_route(
                    Route::Thread {
                        environment_id: ENV_ID.to_string(),
                        thread_id,
                    },
                    window,
                    cx,
                );
            }
        }
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (dir, window, visual, bindings, stops)
}

#[track_caller]
fn click(visual: &mut VisualTestContext, selector: &str) {
    let bounds = support::bounds_of(visual, selector)
        .unwrap_or_else(|| panic!("missing element {selector}"));
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

#[track_caller]
fn click_diag(visual: &mut VisualTestContext, window: AnyWindowHandle, selector: &str) {
    let bounds = support::bounds_of(visual, selector).unwrap_or_else(|| {
        let diag = bindings_diag(visual, window);
        panic!("missing element {selector}; {diag}");
    });
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

fn bindings_diag(visual: &mut VisualTestContext, window: AnyWindowHandle) -> String {
    with_main_view(visual, window, |view, window, cx| {
        let page = view
            .settings_screen()
            .read(cx)
            .keyboard_bindings_page()
            .clone();
        let rows: Vec<String> = page
            .read(cx)
            .model()
            .rows()
            .iter()
            .map(|r| {
                format!(
                    "row(id={},stored={:?},draft={:?},rec={},dirty={})",
                    r.id,
                    r.stored.chord,
                    r.draft_chord,
                    r.recording,
                    r.is_dirty()
                )
            })
            .collect();
        let busy = page.read(cx).model().save_in_flight();
        let focus = if view.sidebar_toggle_focus().is_focused(window) {
            "sidebar_toggle".to_string()
        } else if view.root_focus().is_focused(window) {
            "root_focus".to_string()
        } else if let Some(i) = page
            .read(cx)
            .tab_stops()
            .iter()
            .position(|h| h.is_focused(window))
        {
            format!("page_tab_stop[{i}]")
        } else if window.focused(cx).is_some() {
            "other".to_string()
        } else {
            "none".to_string()
        };
        format!(
            "save_in_flight={busy}, focus={focus}, rows=[{}]",
            rows.join(", ")
        )
    })
}

fn to_reply(rules: Vec<KeyboardBindingRule>) -> BindingReply {
    BindingReply {
        cursor: 3,
        effective: rules
            .into_iter()
            .map(|r| BindingRule {
                action: r.action,
                chord: r.chord,
                condition: r.condition,
            })
            .collect(),
        problems: Vec::new(),
    }
}

#[gpui::test]
fn h1_b1_b2_click_backdrop_self_blur_and_deactivate_end_recording(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _, _) = open_fixture(
        cx,
        "r2-record-end",
        default_binding_rules(),
        vec![ThreadRow::plain("t1", PROJECT_ID, "One")],
        true,
    );
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::KeyboardBindings), window, cx);
    });
    support::draw(&mut visual);

    // Click on settings-backdrop cancels recording and leaves Settings open.
    click(&mut visual, &binding_record_id(0));
    assert!(support::a11y_tree(&mut visual).contains(texts::RECORD_PROMPT));
    let backdrop = visual.debug_bounds("settings-backdrop").expect("backdrop");
    visual.simulate_click(
        point(backdrop.origin.x + px(4.0), backdrop.origin.y + px(4.0)),
        Modifiers::none(),
    );
    support::draw(&mut visual);
    assert!(!support::a11y_tree(&mut visual).contains(texts::RECORD_PROMPT));
    assert!(visual.debug_bounds("settings-screen").is_some());

    // Clicking the active Record button itself cancels recording and does not re-arm it.
    click(&mut visual, &binding_record_id(0));
    assert!(support::a11y_tree(&mut visual).contains(texts::RECORD_PROMPT));
    click(&mut visual, &binding_record_id(0));
    assert!(!support::a11y_tree(&mut visual).contains(texts::RECORD_PROMPT));

    // Focus blur cancels recording.
    click(&mut visual, &binding_record_id(0));
    assert!(support::a11y_tree(&mut visual).contains(texts::RECORD_PROMPT));
    with_main_view(&mut visual, window, |view, window, cx| {
        let root = view.root_focus().clone();
        window.focus(&root, cx);
    });
    support::draw(&mut visual);
    assert!(!support::a11y_tree(&mut visual).contains(texts::RECORD_PROMPT));

    // Window deactivation cancels recording.
    click(&mut visual, &binding_record_id(0));
    assert!(support::a11y_tree(&mut visual).contains(texts::RECORD_PROMPT));
    visual.deactivate_window();
    support::draw(&mut visual);
    assert!(!support::a11y_tree(&mut visual).contains(texts::RECORD_PROMPT));
}

#[gpui::test]
fn h2_scrolled_out_rename_escape_cancels_rename_without_stopping_agent(cx: &mut TestAppContext) {
    let mut threads: Vec<ThreadRow> = (0..30)
        .map(|i| ThreadRow::plain(format!("t-{i:02}"), PROJECT_ID, format!("Thread {i:02}")))
        .collect();
    threads[0].presented_run = Some(PresentedRunRow {
        run_id: "r1".to_string(),
        status: "running".to_string(),
        ..PresentedRunRow::default()
    });
    let (_dir, window, mut visual, _, stops) =
        open_fixture(cx, "r2-h2-rename", default_binding_rules(), threads, true);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.start_thread_rename("t-00", RenameTarget::SidebarRow, window, cx);
    });
    support::draw(&mut visual);
    let scroll_pos = point(
        px(SIDEBAR_WIDTH / 2.0),
        px(TOP_BAR_HEIGHT + SIDEBAR_ROW_HEIGHT * 2.0),
    );
    visual.simulate_event(ScrollEvent {
        position: scroll_pos,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-1200.0))),
        ..Default::default()
    });
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, &thread_row_id("t-00")).is_none());
    assert!(with_main_view(&mut visual, window, |v, _, _| v.is_thread_rename_open()));

    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(!with_main_view(&mut visual, window, |v, _, _| v.is_thread_rename_open()));
    assert_eq!(stops.count.load(Ordering::Relaxed), 0);
}

#[gpui::test]
fn welcome_gate_passes_sidebar_shortcut_until_sidebar_exists(cx: &mut TestAppContext) {
    // M1: Welcome Gate has no sidebar, so primary+b passes past on_root_key_down to keystroke observers.
    let probe_hits = Arc::new(AtomicUsize::new(0));
    let probe_ref = Arc::clone(&probe_hits);
    let _probe_sub = cx.update(|app| {
        app.observe_keystrokes(move |event, _window, cx| {
            if event.keystroke.key.eq_ignore_ascii_case("b")
                && event.keystroke.modifiers.secondary(cx)
            {
                probe_ref.fetch_add(1, Ordering::Relaxed);
            }
        })
    });
    let (_dir, window, mut visual, _, _) = open_fixture(
        cx,
        "r2-welcome",
        default_binding_rules(),
        vec![ThreadRow::plain("t1", PROJECT_ID, "One")],
        false,
    );
    support::press(&mut visual, primary_key("b"));
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    assert_eq!(probe_hits.load(Ordering::Relaxed), 1);

    // Leaving the Welcome Gate enables the sidebar, so primary+b now toggles and stops propagation.
    with_main_view(&mut visual, window, |view, _, cx| {
        view.welcome_start_without_agent(cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    support::press(&mut visual, primary_key("b"));
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    assert_eq!(probe_hits.load(Ordering::Relaxed), 1);
    drop(_probe_sub);
}

#[gpui::test]
fn empty_work_panel_passes_close_tab_and_notice_copy_checks_modifiers(cx: &mut TestAppContext) {
    // R2 L1 / R3 M1 + A5 / R3 L1:
    // Empty work panel lets close_panel_tab (bound to primary+v) pass on to unfocused composer paste.
    let rules = vec![
        KeyboardBindingRule {
            action: SIDEBAR_SHOW_HIDE_ACTION.to_string(),
            chord: "primary+c".to_string(),
            condition: None,
        },
        KeyboardBindingRule {
            action: raktar_app::environment_bindings::CLOSE_PANEL_TAB_ACTION.to_string(),
            chord: "primary+v".to_string(),
            condition: None,
        },
    ];
    let (_dir, window, mut visual, _, _) = open_fixture(
        cx,
        "r2-copy-l1",
        rules,
        vec![ThreadRow::plain("t1", PROJECT_ID, "One")],
        true,
    );
    visual.write_to_clipboard(ClipboardItem::new_string("empty-panel-paste".to_string()));
    with_main_view(&mut visual, window, |view, window, cx| {
        view.toggle_work_panel(window, cx);
        let root = view.root_focus().clone();
        window.focus(&root, cx);
        view.push_notice(
            Notice::timed("copy-test", NoticeKind::Error, "Failed with reason")
                .with_reason("secret-free-reason"),
            cx,
        );
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    support::press(&mut visual, primary_key("v"));
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    let pasted = with_main_view(&mut visual, window, |view, _, cx| {
        view.composer_view().expect("composer").read(cx).text(cx)
    });
    assert_eq!(pasted, "empty-panel-paste");

    // Select text inside the floating notice and press primary+c: copies without hiding sidebar.
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    select_notice_text(&mut visual);
    support::press(&mut visual, primary_key("c"));
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());

    // R3 L1: primary+shift+c and primary+alt+c do not copy or swallow shortcuts while text is selected.
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_environment_data(
            live_env(vec![KeyboardBindingRule {
                action: SIDEBAR_SHOW_HIDE_ACTION.to_string(),
                chord: "primary+shift+c".to_string(),
                condition: None,
            }]),
            cx,
        );
    });
    support::draw(&mut visual);
    support::press(&mut visual, primary_key("shift-c"));
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());

    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_environment_data(
            live_env(vec![KeyboardBindingRule {
                action: SIDEBAR_SHOW_HIDE_ACTION.to_string(),
                chord: "primary+alt+c".to_string(),
                condition: None,
            }]),
            cx,
        );
    });
    support::draw(&mut visual);
    support::press(&mut visual, primary_key("alt-c"));
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());

    // With focus back on root (no notice selection), primary+c runs sidebar_show_hide.
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_environment_data(
            live_env(vec![KeyboardBindingRule {
                action: SIDEBAR_SHOW_HIDE_ACTION.to_string(),
                chord: "primary+c".to_string(),
                condition: None,
            }]),
            cx,
        );
        let root = view.root_focus().clone();
        window.focus(&root, cx);
    });
    support::draw(&mut visual);
    support::press(&mut visual, primary_key("c"));
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
}

fn select_notice_text(visual: &mut VisualTestContext) {
    let text_bounds = visual
        .debug_bounds("notice-text-0")
        .expect("notice text bounds");
    let start = point(text_bounds.origin.x + px(4.0), text_bounds.center().y);
    let end = point(
        text_bounds.origin.x + text_bounds.size.width - px(4.0),
        text_bounds.center().y,
    );
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    support::draw(visual);
}

#[gpui::test]
fn m2_l2_save_reset_and_dedup_return_focus_to_row_shortcut(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls, _) = open_fixture(
        cx,
        "r2-focus-ret",
        default_binding_rules(),
        vec![ThreadRow::plain("t1", PROJECT_ID, "One")],
        true,
    );
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::KeyboardBindings), window, cx);
    });
    support::draw(&mut visual);

    // Save focus return: record primary+k, click Save, reply -> focus returns to row 0 shortcut.
    click(&mut visual, &binding_record_id(0));
    support::press(&mut visual, primary_key("k"));
    support::draw(&mut visual);
    click(&mut visual, &binding_save_id(0));
    let save = calls.saves.lock().expect("saves").pop().expect("save");
    let mut after_save = default_binding_rules();
    after_save.retain(|r| !(r.action == NEW_THREAD_ACTION && r.chord == NEW_THREAD_DEFAULT_CHORD));
    after_save.push(KeyboardBindingRule {
        action: NEW_THREAD_ACTION.to_string(),
        chord: "primary+k".to_string(),
        condition: Some(NEW_THREAD_DEFAULT_CONDITION.to_string()),
    });
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_shell_event(
            ShellEvent::KeyboardBindingSave {
                command_id: save.command_id,
                result: Ok(to_reply(after_save)),
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(any_row_record_focused(&mut visual, window));

    // Reset focus return: click Reset on custom row -> reply -> focus returns to row shortcut.
    click(&mut visual, &binding_reset_id(1));
    let reset = calls.resets.lock().expect("resets").pop().expect("reset");
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_shell_event(
            ShellEvent::KeyboardBindingReset {
                command_id: reset.command_id,
                result: Ok(to_reply(default_binding_rules())),
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(any_row_record_focused(&mut visual, window));

    // L2 dedup fallback: edit row 0 to match row 1 (primary+shift+o), server deduplicates to 1 row.
    click(&mut visual, &binding_record_id(0));
    support::press(&mut visual, primary_key("shift-o"));
    support::draw(&mut visual);
    click(&mut visual, &binding_save_id(0));
    let dedup = calls
        .saves
        .lock()
        .expect("saves")
        .pop()
        .expect("dedup save");
    let mut only_second = default_binding_rules();
    only_second.retain(|r| !(r.action == NEW_THREAD_ACTION && r.chord == NEW_THREAD_DEFAULT_CHORD));
    assert!(
        only_second
            .iter()
            .any(|r| r.chord == NEW_THREAD_SECONDARY_DEFAULT_CHORD)
    );
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_shell_event(
            ShellEvent::KeyboardBindingSave {
                command_id: dedup.command_id,
                result: Ok(to_reply(only_second)),
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(any_row_record_focused(&mut visual, window));
}

fn any_row_record_focused(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main_view(visual, window, |view, window, cx| {
        let page = view
            .settings_screen()
            .read(cx)
            .keyboard_bindings_page()
            .clone();
        page.read(cx)
            .tab_stops()
            .iter()
            .any(|handle| handle.is_focused(window))
    })
}

#[gpui::test]
fn loading_thread_allows_plain_key_shortcut_without_drawn_composer(cx: &mut TestAppContext) {
    // R3 L2: plain-key shortcut yields when composer is drawn, but runs on a Loading thread route.
    let (_dir, window, mut visual, _, _) = open_fixture(
        cx,
        "r3-l2-loading",
        vec![KeyboardBindingRule {
            action: SIDEBAR_SHOW_HIDE_ACTION.to_string(),
            chord: "k".to_string(),
            condition: None,
        }],
        vec![ThreadRow::plain("t1", PROJECT_ID, "One")],
        true,
    );
    with_main_view(&mut visual, window, |view, window, cx| {
        let root = view.root_focus().clone();
        window.focus(&root, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    support::press(&mut visual, "k");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());

    // Switch to a Loading thread route where no composer is drawn.
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: ENV_ID.to_string(),
                thread_id: "t-loading".to_string(),
            },
            window,
            cx,
        );
        let root = view.root_focus().clone();
        window.focus(&root, cx);
    });
    support::draw(&mut visual);
    support::press(&mut visual, "k");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
}

#[gpui::test]
fn cancelled_dedup_save_does_not_steal_focus_after_move_or_page_leave(cx: &mut TestAppContext) {
    // R3 L3: moving focus away or leaving Keyboard bindings during a dedup save does not steal focus.
    let (_dir, window, mut visual, calls, _) = open_fixture(
        cx,
        "r3-l3-dedup",
        default_binding_rules(),
        vec![ThreadRow::plain("t1", PROJECT_ID, "One")],
        true,
    );
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::KeyboardBindings), window, cx);
    });
    support::draw(&mut visual);
    click_diag(&mut visual, window, &binding_record_id(0));
    support::press(&mut visual, primary_key("shift-o"));
    support::draw(&mut visual);
    click_diag(&mut visual, window, &binding_save_id(0));
    let first_dedup = calls.saves.lock().expect("saves").pop().expect("dedup 1");
    with_main_view(&mut visual, window, |view, window, cx| {
        let toggle = view.sidebar_toggle_focus().clone();
        window.focus(&toggle, cx);
    });
    support::draw(&mut visual);
    let mut only_second = default_binding_rules();
    only_second.retain(|r| !(r.action == NEW_THREAD_ACTION && r.chord == NEW_THREAD_DEFAULT_CHORD));
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_shell_event(
            ShellEvent::KeyboardBindingSave {
                command_id: first_dedup.command_id,
                result: Ok(to_reply(only_second.clone())),
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    let toggle_still_focused = with_main_view(&mut visual, window, |view, window, _| {
        view.sidebar_toggle_focus().is_focused(window)
    });
    assert!(toggle_still_focused);
    assert!(!any_row_record_focused(&mut visual, window));

    // Reset bindings back to defaults via ShellEvent::Environment so KeyboardBindingsPage syncs,
    // then start another dedup save, leave page before reply, and reopen.
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_shell_event(
            ShellEvent::Environment(live_env(default_binding_rules())),
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    click_diag(&mut visual, window, &binding_record_id(0));
    support::press(&mut visual, primary_key("shift-o"));
    support::draw(&mut visual);
    click_diag(&mut visual, window, &binding_save_id(0));
    let second_dedup = calls.saves.lock().expect("saves").pop().expect("dedup 2");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::Providers), window, cx);
    });
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_shell_event(
            ShellEvent::KeyboardBindingSave {
                command_id: second_dedup.command_id,
                result: Ok(to_reply(only_second)),
            },
            Duration::ZERO,
            cx,
        );
        view.open_settings(Some(SettingsPageId::KeyboardBindings), window, cx);
        let root = view.root_focus().clone();
        window.focus(&root, cx);
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(!any_row_record_focused(&mut visual, window));
}
