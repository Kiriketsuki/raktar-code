mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, KeyDownEvent, KeyUpEvent, Keystroke, TestAppContext,
    VisualTestContext, Window,
};
use raktar_app::environment_bindings::{KeyboardBindingRule, KeyboardBindings};
use raktar_app::environment_data::{
    EnvironmentAction, EnvironmentDataController, EnvironmentEvent, EnvironmentViewData,
};
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::menu::{MenuEntry, MenuView};
use raktar_app::picker_list::{PickerEntry, PickerListView};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::shortcuts::{
    Platform, chord_keybinding_text, effective_close_panel_tab_chord,
    effective_work_panel_toggle_chord, shortcut_label,
};
use raktar_app::storage::FileStateStore;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_texts;
use raktar_app::work_panel_view::{
    WORK_PANEL_PANEL_ID, WORK_PANEL_TABS_ID, WORK_PANEL_TOGGLE_ID, work_panel_toggle_tooltip,
};
use raktar_client::CatalogPhase;
use raktar_wire::EnvironmentSnapshot;
use serde_json::json;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-panel-shortcuts-{name}-{}-{id}",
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

fn toggle_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-alt-b"
    } else {
        "ctrl-alt-b"
    }
}

fn close_tab_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-w"
    } else {
        "ctrl-w"
    }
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

fn catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Work".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow {
            thread_id: "t1".to_string(),
            project_id: "p1".to_string(),
            title: "Alpha".to_string(),
            retired: false,
            created_at: None,
            last_person_message_at: None,
        }]
        .into(),
    }
}

fn thread_data() -> ThreadData {
    ThreadData {
        thread_id: "t1".to_string(),
        revision: 0,
        phase: raktar_client::ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Alpha".to_string()),
        note: None,
        projection: None,
        item_overrides: None,
    }
}

fn open_thread(
    cx: &mut TestAppContext,
    name: &str,
    width: i32,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
    let placement = Placement {
        x: 0,
        y: 0,
        width,
        height: 700,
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
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
        view.apply_catalog_data(catalog(), cx);
        view.apply_thread_data(Some(thread_data()), cx);
        let focus = view.work_panel_conversation_focus().clone();
        window.focus(&focus, cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn open_panel_with_tabs(
    cx: &mut TestAppContext,
    name: &str,
    width: i32,
    count: usize,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_thread(cx, name, width);
    with_main_view(&mut visual, window, |view, window, cx| {
        let focus = view.work_panel_conversation_focus().clone();
        window.focus(&focus, cx);
        for index in 0..count {
            view.open_work_panel_preview(&format!("src/file_{index}.rs"), None, window, cx);
        }
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn tab_count(visual: &mut VisualTestContext, window: AnyWindowHandle) -> usize {
    with_main_view(visual, window, |view, _window, _cx| {
        view.current_work_panel_state().tabs().len()
    })
}

fn is_open(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main_view(visual, window, |view, _window, _cx| {
        view.current_work_panel_state().is_open()
    })
}

fn press_key(visual: &mut VisualTestContext, key: &str) {
    let key = Box::leak(key.to_string().into_boxed_str());
    let keystroke = Keystroke::parse(key).expect("keystroke");
    visual.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    visual.simulate_event(KeyUpEvent { keystroke });
    support::draw(visual);
}

fn hold_key(visual: &mut VisualTestContext, key: &str) {
    let key = Box::leak(key.to_string().into_boxed_str());
    let keystroke = Keystroke::parse(key).expect("keystroke");
    visual.simulate_event(KeyDownEvent {
        keystroke,
        is_held: true,
        prefer_character_input: false,
    });
    support::draw(visual);
}

fn keyboard_bindings(rules: &[(&str, &str)]) -> KeyboardBindings {
    KeyboardBindings {
        effective: rules
            .iter()
            .map(|(action, chord)| KeyboardBindingRule {
                action: action.to_string(),
                chord: chord.to_string(),
                condition: None,
            })
            .collect(),
        problems: Vec::new(),
    }
}

fn environment_data(rules: &[(&str, &str)]) -> EnvironmentViewData {
    let now = Instant::now();
    let (controller, actions) =
        EnvironmentDataController::new().apply(EnvironmentEvent::Connected, now);
    let token = match actions.as_slice() {
        [EnvironmentAction::Subscribe(token)] => *token,
        other => panic!("expected subscribe, got {other:?}"),
    };
    let effective: Vec<_> = rules
        .iter()
        .map(|(action, chord)| json!({"action": action, "chord": chord}))
        .collect();
    let snapshot = EnvironmentSnapshot {
        environment_profile: json!({
            "environment_identity": "env-1",
            "display_name": "Workstation",
            "platform": {"os": "windows", "architecture": "x86_64"},
            "server_version": "0.1.0",
            "protocol_version": 1
        }),
        server_settings: json!({"display_name": "Workstation"}),
        keyboard_bindings: json!({"effective": effective, "problems": []}),
        provider_records: json!([]),
        local_agent_settings: json!([]),
        startup_report: None,
    };
    let event = EnvironmentEvent::Snapshot(token, Box::new(snapshot));
    controller.apply(event, now).0.view().clone()
}

fn apply_bindings(visual: &mut VisualTestContext, window: AnyWindowHandle, rules: &[(&str, &str)]) {
    let data = environment_data(rules);
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(ShellEvent::Environment(data), Duration::ZERO, cx);
    });
    support::draw(visual);
}

fn default_key_for(action: &str) -> String {
    let chord = match action {
        "work_panel_show_hide" => effective_work_panel_toggle_chord(None),
        "close_panel_tab" => effective_close_panel_tab_chord(None),
        _ => None,
    }
    .expect("default chord");
    chord_keybinding_text(&chord, Platform::current())
}

#[gpui::test]
fn b2_b236_a1_changed_bindings_drive_toggle_close_and_tooltip(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_tabs(cx, "bindings", 1100, 2);
    let rules = [
        ("work_panel_show_hide", "primary+k"),
        ("close_panel_tab", "primary+e"),
    ];
    apply_bindings(&mut visual, window, &rules);
    let bindings = keyboard_bindings(&rules);
    let toggle = effective_work_panel_toggle_chord(Some(&bindings)).expect("toggle chord");
    assert_eq!(toggle.key, "k");
    assert!(toggle.primary);
    let close = effective_close_panel_tab_chord(Some(&bindings)).expect("close chord");
    assert_eq!(close.key, "e");
    assert!(close.primary);
    let tooltip = work_panel_toggle_tooltip(true, Platform::current(), Some(&bindings));
    let expected = format!(
        "Hide work panel ({})",
        shortcut_label(&toggle, Platform::current())
    );
    assert_eq!(tooltip, expected);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(&expected));
    let toggle_key = chord_keybinding_text(&toggle, Platform::current());
    let close_key = chord_keybinding_text(&close, Platform::current());
    press_key(&mut visual, &toggle_key);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    press_key(&mut visual, &toggle_key);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    assert_eq!(tab_count(&mut visual, window), 2);
    press_key(&mut visual, &close_key);
    assert_eq!(tab_count(&mut visual, window), 1);
}

#[gpui::test]
fn b2_b236_removed_toggle_binding_has_no_chord_and_no_tooltip_shortcut(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_thread(cx, "removed", 1100);
    let rules = [("close_panel_tab", "primary+e")];
    let bindings = keyboard_bindings(&rules);
    assert!(effective_work_panel_toggle_chord(Some(&bindings)).is_none());
    assert_eq!(
        work_panel_toggle_tooltip(false, Platform::current(), Some(&bindings)),
        work_panel_texts::TOGGLE_SHOW_LABEL
    );
    apply_bindings(&mut visual, window, &rules);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(work_panel_texts::TOGGLE_SHOW_LABEL));
    assert!(!tree.contains("Show work panel ("));
    press_key(&mut visual, &default_key_for("work_panel_show_hide"));
    assert!(!is_open(&mut visual, window));
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    assert!(visual.debug_bounds(WORK_PANEL_TOGGLE_ID).is_some());
}

#[gpui::test]
fn b7_b13_a2_close_shortcut_does_nothing_while_hidden_and_with_no_tab(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_tabs(cx, "hidden-close", 1100, 1);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    press_key(&mut visual, toggle_key());
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    assert!(!is_open(&mut visual, window));
    press_key(&mut visual, close_tab_key());
    assert_eq!(tab_count(&mut visual, window), 1);
    press_key(&mut visual, toggle_key());
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    assert_eq!(tab_count(&mut visual, window), 1);
}

#[gpui::test]
fn b7_b13_a2_close_shortcut_does_nothing_with_no_tab(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_thread(cx, "empty-close", 1100);
    press_key(&mut visual, toggle_key());
    assert!(is_open(&mut visual, window));
    assert_eq!(tab_count(&mut visual, window), 0);
    press_key(&mut visual, close_tab_key());
    assert!(is_open(&mut visual, window));
    assert_eq!(tab_count(&mut visual, window), 0);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
}

#[gpui::test]
fn b13_a2_held_close_key_closes_one_tab_and_repeat_closes_nothing(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_tabs(cx, "repeat-close", 1100, 3);
    assert_eq!(tab_count(&mut visual, window), 3);
    press_key(&mut visual, close_tab_key());
    assert_eq!(tab_count(&mut visual, window), 2);
    hold_key(&mut visual, close_tab_key());
    assert_eq!(tab_count(&mut visual, window), 2);
    hold_key(&mut visual, close_tab_key());
    assert_eq!(tab_count(&mut visual, window), 2);
    press_key(&mut visual, close_tab_key());
    assert_eq!(tab_count(&mut visual, window), 1);
}

#[gpui::test]
fn b222_a68_shortcuts_do_nothing_behind_menu_list_dialog_and_settings(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_tabs(cx, "menu-list", 1100, 2);
    let parts = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.open_parts().clone()
    });
    let menu = visual.new(|cx| MenuView::new(cx, parts.clone()));
    menu.update_in(&mut visual, |menu, window, cx| {
        menu.open(vec![MenuEntry::new("Rename")], window, cx);
    });
    support::draw(&mut visual);
    press_key(&mut visual, toggle_key());
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    press_key(&mut visual, close_tab_key());
    assert_eq!(tab_count(&mut visual, window), 2);
    menu.update_in(&mut visual, |menu, window, cx| menu.close(window, cx));
    support::draw(&mut visual);
    let picker = visual.new(|cx| PickerListView::new(cx, parts));
    picker.update_in(&mut visual, |picker, window, cx| {
        picker.open(vec![PickerEntry::new("Alpha")], Some(0), window, cx);
    });
    support::draw(&mut visual);
    press_key(&mut visual, toggle_key());
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    press_key(&mut visual, close_tab_key());
    assert_eq!(tab_count(&mut visual, window), 2);
    picker.update_in(&mut visual, |picker, window, cx| picker.close(window, cx));
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(None, window, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds("settings-screen").is_some());
    press_key(&mut visual, toggle_key());
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    press_key(&mut visual, close_tab_key());
    assert_eq!(tab_count(&mut visual, window), 2);
    with_main_view(&mut visual, window, |view, window, cx| {
        let focus = view.work_panel_conversation_focus().clone();
        window.focus(&focus, cx);
    });
}

#[gpui::test]
fn b2_b236_a2_eight_tabs_scroll_and_the_active_tab_comes_into_view(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_tabs(cx, "tabs-scroll", 1000, 8);
    assert_eq!(tab_count(&mut visual, window), 8);
    let panel = visual
        .debug_bounds(WORK_PANEL_PANEL_ID)
        .expect("open panel");
    let strip = visual.debug_bounds(WORK_PANEL_TABS_ID).expect("tab strip");
    assert!(strip.size.width.as_f32() <= panel.size.width.as_f32() + 0.5);
    let last = visual.debug_bounds("work-panel-tab-7").expect("last tab");
    assert!(last.origin.x.as_f32() >= panel.origin.x.as_f32() - 0.5);
    assert!(
        last.origin.x.as_f32() + last.size.width.as_f32()
            <= panel.origin.x.as_f32() + panel.size.width.as_f32() + 0.5
    );
    with_main_view(&mut visual, window, |view, window, cx| {
        view.activate_work_panel_tab(0, window, cx);
    });
    support::draw(&mut visual);
    let first = visual.debug_bounds("work-panel-tab-0").expect("first tab");
    assert!(first.origin.x.as_f32() >= panel.origin.x.as_f32() - 0.5);
    assert!(
        first.origin.x.as_f32() + first.size.width.as_f32()
            <= panel.origin.x.as_f32() + panel.size.width.as_f32() + 0.5
    );
}
