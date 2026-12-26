//! Integration tests for add project step and settings rules.
//! Group B rows 31, 32, 36, 37, and 38.

mod support;

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{fs, thread};

use gpui::{
    AnyWindowHandle, Bounds, Decorations, Modifiers, MouseButton, Pixels, TestAppContext, Tiling,
    VisualTestContext, point, px, size,
};
use raktar_app::{
    add_step_model::{ProjectCreateCall, ProjectCreateRequest},
    add_step_texts::{
        ADD_PROJECT_CREATE_LABEL, ADD_PROJECT_LABEL, MISSING_FOLDER_NOTE, RELATIVE_PATH_NOTE,
    },
    add_step_view::{ADD_STEP_ADD_ID, ADD_STEP_CHECK_DELAY, ADD_STEP_PANEL_ID},
    catalog_data::CatalogData,
    control_hint::{active_control_hint_id, has_pending_control_hint_timer},
    control_hint_rule::HINT_HOVER_DELAY,
    home_view::HOME_ADD_CONTROL_ID,
    local_time::{ClockStyle, LocalZone, PresentTime, TimeDisplay, format_server_time},
    main_window::{AppRuntime, install_quit_observer, open_main_window, start_app},
    preferences::{ClockFormat, DevicePreferences, SendShortcut},
    server_binary::{SERVER_BINARY_ENV, find_server_binary},
    settings_texts,
    shared_texts::DISABLED_DESCRIPTION,
    sidebar_view::SIDEBAR_SETTINGS_ID,
    storage::{FileStateStore, LocalStateStore},
    system_clock::{
        AppClock, ClockPatternRead, SystemClockFormat, TWELVE_HOUR_PATTERN,
        TWENTY_FOUR_HOUR_PATTERN,
    },
    texts,
    theme::{TOP_BAR_HEIGHT, Theme},
    top_bar::TOP_BAR_FREE_DRAG_ID,
    welcome_gate_view::WELCOME_GATE_ID,
    window_frame::set_window_system_override,
    window_frame_rule::WindowSystem,
    window_placement::{Placement, PlacementTracker},
};
use raktar_client::CatalogPhase;
use serde_json::{Value, json};
use support::composer::{
    OTHER_THREAD_ID, THREAD_ID, TempDir, connected_snapshot, live_catalog, thread_data,
    thread_route, with_main_view,
};
use support::real_server::TempHome;

const DRAW_PASSES: usize = 3;
const WAIT_LIMIT: Duration = Duration::from_secs(5);
const WAIT_STEP: Duration = Duration::from_millis(10);
const POLL_STEP: Duration = Duration::from_millis(100);
const FOLDER_CHECK_ADVANCE: Duration = Duration::from_millis(400);
const RELATIVE_CHILD_PATH: &str = "./child";
const MISSING_FOLDER_NAME: &str = "missing-folder-477";
const WIDE_WIDTH: i32 = 1100;
const WIDE_HEIGHT: i32 = 780;
const NARROW_WIDTH: f32 = 639.0;
const NARROW_HEIGHT: f32 = 700.0;
const DRAG_DELTA_X: f32 = 14.0;
const PIXEL_TOLERANCE: f32 = 1.0;
const PREFERENCES_FILE: &str = "device-preferences.json";
const SETTINGS_SCREEN_ID: &str = "settings-screen";
const SETTINGS_CLOCK_24_ID: &str = "settings-clock-24";
const SETTINGS_NAV_COMPOSER_ID: &str = "settings-nav-composer";
const SETTINGS_SEND_ALWAYS_ID: &str = "settings-send-always";
const NOTICE_ITEM_0_ID: &str = "notice-item-0";
const WINDOW_MINIMIZE_ID: &str = "window-minimize";
const WINDOW_MAXIMIZE_ID: &str = "window-maximize";
const WINDOW_CLOSE_ID: &str = "window-close";
const WINDOW_BUTTON_LABELS: [(&str, &str); 3] = [
    (WINDOW_MINIMIZE_ID, texts::WINDOW_MINIMIZE_LABEL),
    (WINDOW_MAXIMIZE_ID, texts::WINDOW_MAXIMIZE_LABEL),
    (WINDOW_CLOSE_ID, texts::WINDOW_CLOSE_LABEL),
];
const MESSAGE_ITEM_ID: &str = "u1";
const MESSAGE_ROW_ID: &str = "timeline-row-u1";
const MESSAGE_TEXT: &str = "clock check message";
const MESSAGE_TIMESTAMP: &str = "2026-01-15T17:00:00Z";
const FIXED_PRESENT_UNIX_SEC: i64 = 1_768_496_400;
const ROLE_BUTTON: &str = "Button";
const CLOCK_CHILD_ENV: &str = "RAKTAR_TASK477_CLOCK_ROLE";
const CLOCK_CHILD_ROLE: &str = "system-clock";
const CLOCK_TEST_NAME: &str = "spec15_a8_b19_timeline_follows_system_clock_under_system_default";
const CHILD_TIMEOUT: Duration = Duration::from_secs(60);
const SERVER_WAIT_LIMIT: Duration = Duration::from_secs(30);

struct RecordingCreateCall(Mutex<Vec<ProjectCreateRequest>>);

impl ProjectCreateCall for RecordingCreateCall {
    fn start_project_create(&self, request: ProjectCreateRequest) {
        self.0.lock().expect("requests lock").push(request);
    }
}

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
}

fn open_main_at(
    cx: &mut TestAppContext,
    name: &str,
    system: Option<WindowSystem>,
    prepare: impl FnOnce(&TempDir),
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    prepare(&dir);
    let place = Placement {
        x: 0,
        y: 0,
        width: WIDE_WIDTH,
        height: WIDE_HEIGHT,
        maximized: false,
    };
    cx.update(|app| {
        if let Some(ws) = system {
            set_window_system_override(app, Some(ws));
        }
        app.set_global(DevicePreferences::defaults());
        app.set_global(Theme::light());
        let store = Some(FileStateStore::new(dir.path()));
        let rt = AppRuntime::new(None, PlacementTracker::new(place), store, Instant::now());
        app.set_global(rt);
        install_quit_observer(app);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    draw_settled(&mut visual);
    let cat = CatalogData {
        phase: CatalogPhase::Live,
        projects: [].into(),
        threads: [].into(),
    };
    with_main_view(&mut visual, window, |v, _, c| {
        v.apply_shell_event(connected_snapshot(), Duration::ZERO, c);
        v.apply_catalog_data(cat, c);
        v.welcome_start_without_agent(c);
        v.poll_at(Duration::ZERO, c);
    });
    draw_settled(&mut visual);
    (dir, window, visual)
}

fn click_id(visual: &mut VisualTestContext, id: &'static str) {
    let bounds = visual
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    visual.simulate_click(bounds.center(), Modifiers::none());
    draw_settled(visual);
}

fn open_add_step(
    cx: &mut TestAppContext,
    name: &str,
) -> (
    TempDir,
    AnyWindowHandle,
    VisualTestContext,
    Arc<RecordingCreateCall>,
) {
    let (dir, win, mut v) = open_main_at(cx, name, None, |_| {});
    let call = Arc::new(RecordingCreateCall(Mutex::new(Vec::new())));
    with_main_view(&mut v, win, |m, _, c| {
        m.add_step().update(c, |s, _| s.set_call(call.clone()))
    });
    click_id(&mut v, HOME_ADD_CONTROL_ID);
    assert!(v.debug_bounds(ADD_STEP_PANEL_ID).is_some());
    (dir, win, v, call)
}

fn set_add_path(v: &mut VisualTestContext, w: AnyWindowHandle, path: &str) {
    with_main_view(v, w, |m, win, c| {
        m.add_step().update(c, |s, c| s.set_path_text(path, win, c))
    });
    draw_settled(v);
}

fn find_node<'a>(root: &'a Value, id: &str) -> Option<&'a Value> {
    let matches = |n: &&Value| {
        let raw = n.get("element_id").and_then(Value::as_str);
        raw.is_some_and(|r| support::normalize_element_id(r) == id)
    };
    root.get("nodes")?.as_object()?.values().find(matches)
}

fn aria<'a>(node: &'a Value, field: &str) -> Option<&'a str> {
    node.get("aria")?.get(field)?.as_str()
}

fn assert_hover_reaches(v: &mut VisualTestContext, id: &'static str) {
    let center = v.debug_bounds(id).expect("button bounds").center();
    v.simulate_mouse_move(center, None::<MouseButton>, Modifiers::none());
    draw_settled(v);
    assert!(v.update(|w, c| has_pending_control_hint_timer(w, c)));
    v.executor().advance_clock(HINT_HOVER_DELAY);
    v.run_until_parked();
    draw_settled(v);
    let active = v.update(|w, c| active_control_hint_id(w, c));
    assert_eq!(active.as_deref(), Some(id));
}

fn assert_buttons_above_settings(v: &mut VisualTestContext) {
    let s = v.debug_bounds(SETTINGS_SCREEN_ID).expect("settings");
    let tree: Value = serde_json::from_str(&support::a11y_tree(v)).expect("a11y");
    for (id, label) in WINDOW_BUTTON_LABELS {
        let b: Bounds<Pixels> = v.debug_bounds(id).expect("button bounds");
        assert!(b.size.width.as_f32() > 0.0 && b.size.height.as_f32() > 0.0);
        assert!(b.bottom().as_f32() <= s.origin.y.as_f32() + PIXEL_TOLERANCE);
        let n = find_node(&tree, id).expect("button a11y node");
        assert_eq!(
            (aria(n, "role"), aria(n, "label")),
            (Some(ROLE_BUTTON), Some(label))
        );
    }
}

fn drag_free_top_strip(v: &mut VisualTestContext) {
    let bar = v.debug_bounds(TOP_BAR_FREE_DRAG_ID).expect("drag strip");
    let end = point(bar.center().x + px(DRAG_DELTA_X), bar.center().y);
    v.simulate_mouse_down(bar.center(), MouseButton::Left, Modifiers::none());
    v.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    v.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    draw_settled(v);
}

fn wait_folder_note(v: &mut VisualTestContext, w: AnyWindowHandle, expect: bool) {
    assert!(FOLDER_CHECK_ADVANCE > ADD_STEP_CHECK_DELAY);
    v.executor().advance_clock(FOLDER_CHECK_ADVANCE);
    v.run_until_parked();
    let deadline = Instant::now() + WAIT_LIMIT;
    while Instant::now() < deadline {
        v.run_until_parked();
        let ok = with_main_view(v, w, |m, _, c| {
            m.poll_at(POLL_STEP, c);
            let shown = m
                .add_step()
                .read_with(c, |s, _| s.model().missing_folder_note_visible());
            shown == expect
        });
        if ok {
            return draw_settled(v);
        }
        thread::sleep(WAIT_STEP);
    }
    panic!("folder check did not reach missing_folder_note_visible={expect}");
}

fn hover_message_tree(v: &mut VisualTestContext) -> String {
    let center = v.debug_bounds(MESSAGE_ROW_ID).expect("row").center();
    v.simulate_mouse_move(center, None::<MouseButton>, Modifiers::none());
    draw_settled(v);
    support::a11y_tree(v)
}

fn assert_clock(tree: &str, shown: &TimeDisplay, hidden: &TimeDisplay) {
    let ok = tree.contains(&shown.time) && tree.contains(&shown.hint);
    assert!(ok && !tree.contains(&hidden.time));
}

fn assert_add_label(v: &mut VisualTestContext, missing: bool, label: &str) {
    let raw = support::a11y_tree(v);
    assert_eq!(raw.contains(MISSING_FOLDER_NOTE), missing);
    let tree: Value = serde_json::from_str(&raw).expect("parse tree");
    let add = find_node(&tree, ADD_STEP_ADD_ID).expect("add button");
    assert_eq!(aria(add, "label"), Some(label));
}

// Row 31 (07 A19): relative path shows note and disables add button on screen.
#[gpui::test]
fn spec07_a19_relative_path_shows_note_and_disables_add_button_on_screen(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, call) = open_add_step(cx, "spec07-a19-relative");
    set_add_path(&mut visual, window, RELATIVE_CHILD_PATH);
    let raw = support::a11y_tree(&mut visual);
    assert!(raw.contains(RELATIVE_PATH_NOTE), "missing relative note");
    let tree: Value = serde_json::from_str(&raw).expect("parse a11y tree json");
    let add = find_node(&tree, ADD_STEP_ADD_ID).expect("add button a11y node");
    assert_eq!(aria(add, "role"), Some(ROLE_BUTTON));
    let desc = aria(add, "description").expect("disabled description");
    assert!(desc.contains(DISABLED_DESCRIPTION) && desc.contains(RELATIVE_PATH_NOTE));
    assert!(visual.debug_bounds(ADD_STEP_ADD_ID).is_some());
    click_id(&mut visual, ADD_STEP_ADD_ID);
    support::press(&mut visual, "enter");
    draw_settled(&mut visual);
    assert!(call.0.lock().expect("requests lock").is_empty());
}

// Row 32 (07 A19): add button label switches between missing and existing folders.
#[gpui::test]
fn spec07_a19_add_button_label_switches_between_create_missing_and_existing_folder(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual, _call) = open_add_step(cx, "spec07-a19-missing-existing");
    let target = dir.path().join(MISSING_FOLDER_NAME);
    let text = target.to_string_lossy().into_owned();
    set_add_path(&mut visual, window, &text);
    wait_folder_note(&mut visual, window, true);
    assert_add_label(&mut visual, true, ADD_PROJECT_CREATE_LABEL);
    fs::create_dir_all(&target).expect("create target folder");
    set_add_path(&mut visual, window, &text);
    wait_folder_note(&mut visual, window, false);
    assert_add_label(&mut visual, false, ADD_PROJECT_LABEL);
}

fn assert_x11_drag_and_close(
    cx: &mut TestAppContext,
    v: &mut VisualTestContext,
    w: AnyWindowHandle,
    moves: &Arc<AtomicUsize>,
) {
    // GPUI 0.3.0 leaves TestWindow::minimize and TestWindow::zoom unimplemented.
    // Clicking Minimize or Maximize on X11 client decorations panics in GPUI.
    // Hover checks prove settings never blocks pointer hit testing on either button.
    v.update(|_, app| set_window_system_override(app, Some(WindowSystem::X11)));
    v.simulate_window_decorations_change(
        w,
        Decorations::Client {
            tiling: Tiling::default(),
        },
    );
    draw_settled(v);
    assert_buttons_above_settings(v);
    drag_free_top_strip(v);
    assert_eq!(moves.load(Ordering::Acquire), 1);
    v.simulate_resize(size(px(WIDE_WIDTH as f32), px(WIDE_HEIGHT as f32)));
    draw_settled(v);
    assert_buttons_above_settings(v);
    assert_hover_reaches(v, WINDOW_MINIMIZE_ID);
    assert_hover_reaches(v, WINDOW_MAXIMIZE_ID);
    drag_free_top_strip(v);
    assert_eq!(moves.load(Ordering::Acquire), 2);
    let close = v.debug_bounds(WINDOW_CLOSE_ID).expect("close bounds");
    v.simulate_click(close.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
}

// Row 36 (15 A63, B213, B214): settings top strip moves window and buttons work above it.
#[gpui::test]
fn spec15_a63_b214_settings_top_strip_moves_window_and_window_buttons_work(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) =
        open_main_at(cx, "spec15-a63", Some(WindowSystem::Windows), |_| {});
    let moves = Arc::new(AtomicUsize::new(0));
    let hook = Arc::clone(&moves);
    with_main_view(&mut visual, window, |view, win, cx| {
        view.set_window_move_hook(move |_| {
            hook.fetch_add(1, Ordering::AcqRel);
        });
        view.open_settings(None, win, cx);
    });
    draw_settled(&mut visual);
    assert_buttons_above_settings(&mut visual);
    assert_hover_reaches(&mut visual, WINDOW_MINIMIZE_ID);
    assert_hover_reaches(&mut visual, WINDOW_MAXIMIZE_ID);
    click_id(&mut visual, WINDOW_MINIMIZE_ID);
    assert!(visual.debug_bounds(SETTINGS_SCREEN_ID).is_some());
    click_id(&mut visual, WINDOW_MAXIMIZE_ID);
    assert!(visual.debug_bounds(SETTINGS_SCREEN_ID).is_some());
    visual.simulate_resize(size(px(NARROW_WIDTH), px(NARROW_HEIGHT)));
    draw_settled(&mut visual);
    assert_buttons_above_settings(&mut visual);
    assert_hover_reaches(&mut visual, WINDOW_MINIMIZE_ID);
    assert_hover_reaches(&mut visual, WINDOW_MAXIMIZE_ID);
    let narrow = visual.debug_bounds(SETTINGS_SCREEN_ID).expect("narrow");
    assert!((narrow.origin.y.as_f32() - TOP_BAR_HEIGHT).abs() <= PIXEL_TOLERANCE);
    assert_x11_drag_and_close(cx, &mut visual, window, &moves);
}

// Row 37 (15 A16, E2): failed clock and send shortcut writes keep values with no notice.
#[gpui::test]
fn spec15_a16_e2_failed_clock_and_send_shortcut_save_keeps_values_without_notice(
    cx: &mut TestAppContext,
) {
    let block = |d: &TempDir| fs::create_dir(d.path().join(PREFERENCES_FILE)).expect("block");
    let (dir, window, mut visual) = open_main_at(cx, "spec15-a16-e2-clock-send", None, block);
    for id in [
        SIDEBAR_SETTINGS_ID,
        SETTINGS_CLOCK_24_ID,
        SETTINGS_NAV_COMPOSER_ID,
        SETTINGS_SEND_ALWAYS_ID,
    ] {
        click_id(&mut visual, id);
    }
    let kept = DevicePreferences::defaults()
        .with_clock_format(ClockFormat::TwentyFourHour)
        .with_send_shortcut(SendShortcut::PrimaryModifierEnterAlways);
    let get_p = |v: &mut VisualTestContext| v.update(|_, a| *a.global::<DevicePreferences>());
    assert_eq!(get_p(&mut visual), kept);
    let end = Instant::now() + WAIT_LIMIT;
    let pending = |v: &mut VisualTestContext| {
        with_main_view(v, window, |m, _, c| {
            m.poll_at(POLL_STEP, c);
            m.preference_writes_pending(c)
        })
    };
    while Instant::now() < end && pending(&mut visual) {
        thread::sleep(WAIT_STEP);
    }
    assert!(!pending(&mut visual), "writes pending");
    draw_settled(&mut visual);
    assert_eq!(get_p(&mut visual), kept);
    assert!(visual.debug_bounds(NOTICE_ITEM_0_ID).is_none());
    assert!(!support::a11y_tree(&mut visual).contains(settings_texts::THEME_NOT_SAVED_NOTICE));
    assert_eq!(
        FileStateStore::new(dir.path()).load_preferences(),
        DevicePreferences::defaults()
    );
}

fn spawn_clock_child(home: &Path, bin: &Path) {
    let (out, err) = (home.join("clock-out.log"), home.join("clock-err.log"));
    let mut cmd = Command::new(std::env::current_exe().expect("test exe"));
    cmd.args(["--exact", CLOCK_TEST_NAME])
        .env(CLOCK_CHILD_ENV, CLOCK_CHILD_ROLE);
    cmd.env("RUST_BACKTRACE", "0")
        .env("LOCALAPPDATA", home)
        .env("XDG_DATA_HOME", home);
    cmd.env(SERVER_BINARY_ENV, bin).stdin(Stdio::null());
    cmd.stdout(fs::File::create(&out).expect("stdout log"))
        .stderr(fs::File::create(&err).expect("stderr log"));
    let mut child = cmd.spawn().expect("spawn clock child");
    let end = Instant::now() + CHILD_TIMEOUT;
    let status = loop {
        if let Some(s) = child.try_wait().expect("try wait") {
            break s;
        }
        if Instant::now() >= end {
            if let Err(e) = child.kill() {
                eprintln!("kill failed: {e}");
            }
            if let Err(e) = child.wait() {
                eprintln!("wait failed: {e}");
            }
            panic!("timed out waiting for clock child");
        }
        thread::sleep(WAIT_STEP);
    };
    let (o, e) = (
        fs::read_to_string(&out).unwrap_or_default(),
        fs::read_to_string(&err).unwrap_or_default(),
    );
    assert!(status.success(), "clock child: {status}\n{o}\n{e}");
}

fn open_clock_thread(v: &mut VisualTestContext, w: AnyWindowHandle, started: Instant) {
    while v.debug_bounds(WELCOME_GATE_ID).is_none() {
        with_main_view(v, w, |m, _, c| m.poll_at(started.elapsed(), c));
        support::draw(v);
        assert!(started.elapsed() < SERVER_WAIT_LIMIT, "welcome timeout");
        thread::sleep(WAIT_STEP);
    }
    let body = json!({ "role": "user", "maker": "user", "text": MESSAGE_TEXT, "created_at": MESSAGE_TIMESTAMP });
    let item = json!({ "item_id": MESSAGE_ITEM_ID, "thread_id": THREAD_ID, "run_id": "r1", "ordinal": 1, "type": "message", "status": "completed", "updated_at": MESSAGE_TIMESTAMP, "body": body });
    let items = json!({ "runs": [], "items": [item] });
    macro_rules! step {
        ($f:expr) => {
            with_main_view(v, w, $f);
            support::draw(v);
        };
    }
    step!(|m, _, c| m.welcome_start_without_agent(c));
    step!(|m, _, c| m.apply_shell_event(connected_snapshot(), Duration::ZERO, c));
    step!(|m, _, c| m.apply_catalog_data(live_catalog(&[THREAD_ID, OTHER_THREAD_ID]), c));
    step!(|m, win, c| m.open_route(thread_route(THREAD_ID), win, c));
    step!(|m, _, c| m.apply_thread_data(Some(thread_data(THREAD_ID, items)), c));
    support::activate(v);
    draw_settled(v);
}

fn verify_clock_refresh(
    cx: &mut TestAppContext,
    v: &mut VisualTestContext,
    loaded: &SystemClockFormat,
    pat: &'static str,
    exp: (&TimeDisplay, &TimeDisplay),
) {
    assert_clock(&hover_message_tree(v), exp.0, exp.1);
    cx.update(|a| {
        let mut next = loaded.clone();
        assert!(
            next.refresh_with(|| ClockPatternRead::Pattern(pat.to_string()))
                .is_none()
        );
        a.set_global(next);
        a.refresh_windows();
    });
    assert_clock(&hover_message_tree(v), exp.1, exp.0);
    #[cfg(target_os = "windows")]
    {
        v.deactivate_window();
        v.run_until_parked();
        draw_settled(v);
        v.update(|w, _| w.activate_window());
        v.run_until_parked();
        assert_clock(&hover_message_tree(v), exp.0, exp.1);
    }
}

fn run_clock_child(cx: &mut TestAppContext) {
    let (now, zone, loaded) = (
        PresentTime::from_unix_seconds(FIXED_PRESENT_UNIX_SEC),
        LocalZone::system(),
        SystemClockFormat::load(),
    );
    let st = loaded.style(ClockFormat::SystemDefault);
    let (opp, pat) = if st == ClockStyle::TwentyFourHour {
        (ClockStyle::TwelveHour, TWELVE_HOUR_PATTERN)
    } else {
        (ClockStyle::TwentyFourHour, TWENTY_FOUR_HOUR_PATTERN)
    };
    let exp_l = format_server_time(MESSAGE_TIMESTAMP, &zone, now, st).expect("loaded");
    let exp_o = format_server_time(MESSAGE_TIMESTAMP, &zone, now, opp).expect("opposite");
    let started = Instant::now();
    cx.update(start_app);
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    assert_eq!(
        cx.update(|a| a.try_global::<SystemClockFormat>().cloned()),
        Some(loaded.clone())
    );
    assert_eq!(
        cx.update(|a| a.try_global::<DevicePreferences>().copied()),
        Some(DevicePreferences::defaults())
    );
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    cx.update(|a| {
        a.set_global(AppClock(now));
        a.refresh_windows();
    });
    open_clock_thread(&mut visual, window, started);
    verify_clock_refresh(cx, &mut visual, &loaded, pat, (&exp_l, &exp_o));
    drop(visual);
    cx.update(|a| a.shutdown());
}

// Row 38 (15 A8, B19): start_app loads SystemClockFormat for SystemDefault timeline display.
#[gpui::test]
fn spec15_a8_b19_timeline_follows_system_clock_under_system_default(cx: &mut TestAppContext) {
    if std::env::var(CLOCK_CHILD_ENV).ok().as_deref() == Some(CLOCK_CHILD_ROLE) {
        return run_clock_child(cx);
    }
    let home = TempHome::new("spec15-a8");
    spawn_clock_child(home.path(), &find_server_binary().expect("server binary"));
}

// Row 38 (15 A8, B19): live Windows registry read matches SystemClockFormat::load().
#[cfg(target_os = "windows")]
#[test]
fn spec15_a8_b19_windows_system_clock_reads_registry_under_system_default() {
    let (reg_key, reg_val) = (r"HKCU\Control Panel\International", "sShortTime");
    let loaded = SystemClockFormat::load();
    let out = Command::new("reg.exe")
        .args(["query", reg_key, "/v", reg_val])
        .output()
        .expect("reg");
    let text = String::from_utf8_lossy(&out.stdout);
    let pat = out
        .status
        .success()
        .then(|| text.lines().find(|l| l.trim().starts_with(reg_val)))
        .flatten()
        .and_then(|l| l.trim().strip_prefix(reg_val))
        .and_then(|r| r.trim_start().split_once(char::is_whitespace))
        .map(|(_, v)| v.trim())
        .filter(|v| !v.is_empty());
    let mut quote = None;
    let is_12h = pat.is_some_and(|p| {
        p.chars().find_map(|c| match (quote, c) {
            (Some(q), x) if x == q => {
                quote = None;
                None
            }
            (None, '\'' | '"') => {
                quote = Some(c);
                None
            }
            (None, 'H' | 'h') => Some(c == 'h'),
            _ => None,
        }) == Some(true)
    });
    let st = if is_12h {
        ClockStyle::TwelveHour
    } else {
        ClockStyle::TwentyFourHour
    };
    assert_eq!(loaded.short_time(), pat);
    assert_eq!(loaded.style(ClockFormat::SystemDefault), st);
}
