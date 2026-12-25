//! Pure and window tests for issue #702: shifted edit keys and hidden composer paste.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, ClipboardItem, KeyDownEvent, Keystroke, Modifiers, TestAppContext,
    VisualTestContext,
};
use raktar_app::binding_dispatch::default_binding_rules;
use raktar_app::catalog_data::{ProjectRow, ThreadRow};
use raktar_app::environment_bindings::{
    KeyboardBindingRule, KeyboardBindings, SIDEBAR_SHOW_HIDE_ACTION,
};
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::EnvironmentParts;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::{CatalogData, Route, ThreadData, ThreadFailure};
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::shortcuts::Platform;
use raktar_app::sidebar_view::SIDEBAR_PANEL_ID;
use raktar_app::storage::FileStateStore;
use raktar_app::text_field::{KeyModifiers, MoveCommand, command_for_key};
use raktar_app::theme::Theme;
use raktar_app::thread_rename_model::RenameTarget;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{CatalogPhase, ConnectionState, ThreadPhase};
use serde_json::json;

const ENV_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const READY_THREAD_ID: &str = "t1";
const LOADING_THREAD_ID: &str = "t-loading";
const FAILED_THREAD_ID: &str = "t-failed";
const FAILURE_CAUSE: &str = "thread load failed";
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 700;
const TEXT_FIELD_SELECTOR: &str = "text-field";
const CLIPBOARD_SENTINEL: &str = "SENTINEL";
const OVERFLOW_LINE_COUNT: usize = 16;

static NEXT_ID: AtomicUsize = AtomicUsize::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("raktar-app-702-{name}-{}-{id}", std::process::id()));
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

fn platform_primary(platform: Platform) -> KeyModifiers {
    match platform {
        Platform::MacOs => KeyModifiers {
            platform: true,
            ..KeyModifiers::default()
        },
        Platform::Other => KeyModifiers {
            control: true,
            ..KeyModifiers::default()
        },
    }
}

fn opposite_primary(platform: Platform) -> KeyModifiers {
    match platform {
        Platform::MacOs => KeyModifiers {
            control: true,
            ..KeyModifiers::default()
        },
        Platform::Other => KeyModifiers {
            platform: true,
            ..KeyModifiers::default()
        },
    }
}

fn primary_chord(suffix: &str) -> &'static str {
    match (Platform::current(), suffix) {
        (Platform::MacOs, "a") => "cmd-a",
        (Platform::MacOs, "c") => "cmd-c",
        (Platform::MacOs, "x") => "cmd-x",
        (Platform::MacOs, "v") => "cmd-v",
        (Platform::MacOs, "z") => "cmd-z",
        (Platform::MacOs, "shift-a") => "cmd-shift-a",
        (Platform::MacOs, "shift-c") => "cmd-shift-c",
        (Platform::MacOs, "shift-x") => "cmd-shift-x",
        (Platform::MacOs, "shift-v") => "cmd-shift-v",
        (Platform::MacOs, "shift-z") => "cmd-shift-z",
        (Platform::MacOs, "alt-c") => "cmd-alt-c",
        (_, "a") => "ctrl-a",
        (_, "c") => "ctrl-c",
        (_, "x") => "ctrl-x",
        (_, "v") => "ctrl-v",
        (_, "z") => "ctrl-z",
        (_, "shift-a") => "ctrl-shift-a",
        (_, "shift-c") => "ctrl-shift-c",
        (_, "shift-x") => "ctrl-shift-x",
        (_, "shift-v") => "ctrl-shift-v",
        (_, "shift-z") => "ctrl-shift-z",
        (_, "shift-left") => "ctrl-shift-left",
        (_, "alt-c") => "ctrl-alt-c",
        _ => panic!("unknown chord suffix {suffix}"),
    }
}

fn word_select_left_chord() -> &'static str {
    match Platform::current() {
        Platform::MacOs => "alt-shift-left",
        Platform::Other => primary_chord("shift-left"),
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

fn ready_catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: Arc::new(vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor".to_string(),
            workspace_root: "/work".to_string(),
            updated_at: "2027-01-01T00:00:00Z".parse().ok(),
        }]),
        threads: Arc::new(vec![ThreadRow::plain(
            READY_THREAD_ID,
            PROJECT_ID,
            "Release",
        )]),
    }
}

fn failed_thread_data(thread_id: &str) -> ThreadData {
    ThreadData {
        environment_id: Some(ENV_ID.to_string()),
        thread_id: thread_id.to_string(),
        revision: 1,
        phase: ThreadPhase::Synchronizing,
        has_projection: false,
        failure: Some(ThreadFailure {
            cause: FAILURE_CAUSE.to_string(),
        }),
        absent: false,
        title: None,
        note: None,
        projection: None,
        item_overrides: None,
    }
}

fn install_runtime_globals(cx: &mut TestAppContext, store_path: &Path) {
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
            Some(FileStateStore::new(store_path)),
            Instant::now(),
        ));
        install_quit_observer(app);
    });
}

fn open_window_on_ready_thread(
    cx: &mut TestAppContext,
    name: &str,
    rules: Vec<KeyboardBindingRule>,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    install_runtime_globals(cx, dir.path());
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_shell_event(
            ShellEvent::Snapshot(connected_snapshot()),
            Duration::ZERO,
            cx,
        );
        view.apply_environment_data(live_env(rules), cx);
        view.apply_catalog_data(ready_catalog(), cx);
        view.welcome_start_without_agent(cx);
        view.open_route(
            Route::Thread {
                environment_id: ENV_ID.to_string(),
                thread_id: READY_THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn composer_text(visual: &mut VisualTestContext, window: AnyWindowHandle) -> String {
    with_main_view(visual, window, |view, _, cx| {
        view.composer_view().expect("composer").read(cx).text(cx)
    })
}

fn composer_focused(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main_view(visual, window, |view, window, cx| {
        view.composer_view()
            .expect("composer")
            .read_with(cx, |composer, cx| {
                composer.focus_handle(cx).is_focused(window)
            })
    })
}

fn composer_selection_present(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main_view(visual, window, |view, _, cx| {
        view.composer_view()
            .expect("composer")
            .read(cx)
            .field()
            .read(cx)
            .selection()
            .is_some()
    })
}

fn focus_root(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        let root = view.root_focus().clone();
        window.focus(&root, cx);
    });
    support::draw(visual);
}

fn focus_composer(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        let composer = view.composer_view().expect("composer");
        composer.update(cx, |composer, cx| composer.focus(window, cx));
    });
    support::draw(visual);
}

fn set_sidebar_chord(visual: &mut VisualTestContext, window: AnyWindowHandle, chord: &str) {
    let rules = vec![KeyboardBindingRule {
        action: SIDEBAR_SHOW_HIDE_ACTION.to_string(),
        chord: chord.to_string(),
        condition: None,
    }];
    with_main_view(visual, window, |view, _, cx| {
        view.apply_environment_data(live_env(rules), cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
}

fn clipboard_text(visual: &mut VisualTestContext) -> Option<String> {
    visual.read_from_clipboard().and_then(|item| item.text())
}

fn set_clipboard(visual: &mut VisualTestContext, text: &str) {
    visual.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
}

fn assert_hidden_route_blocks_paste(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    clip: &str,
) {
    focus_root(visual, window);
    assert!(visual.debug_bounds(TEXT_FIELD_SELECTOR).is_none());
    set_clipboard(visual, clip);
    support::press(visual, primary_chord("v"));
    support::draw(visual);
    assert_eq!(composer_text(visual, window), "");
    assert!(!composer_focused(visual, window));
}

fn assert_rename_field_yields_shifted_copy(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
) {
    if visual.debug_bounds(SIDEBAR_PANEL_ID).is_none() {
        with_main_view(visual, window, |view, window, cx| {
            view.toggle_sidebar(window, cx);
        });
        support::draw(visual);
    }
    set_sidebar_chord(visual, window, "primary+shift+c");
    with_main_view(visual, window, |view, window, cx| {
        view.start_thread_rename(READY_THREAD_ID, RenameTarget::SidebarRow, window, cx);
    });
    support::draw(visual);
    set_clipboard(visual, CLIPBOARD_SENTINEL);
    support::press(visual, primary_chord("shift-c"));
    support::draw(visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    assert_eq!(clipboard_text(visual).as_deref(), Some(CLIPBOARD_SENTINEL));
}

fn assert_extra_modifier_copy_ignored(visual: &mut VisualTestContext) {
    let both_primaries = Modifiers {
        control: true,
        platform: true,
        ..Modifiers::none()
    };
    let with_function = Modifiers {
        control: Platform::current() == Platform::Other,
        platform: Platform::current() == Platform::MacOs,
        function: true,
        ..Modifiers::none()
    };
    for modifiers in [both_primaries, with_function] {
        visual.simulate_event(KeyDownEvent {
            keystroke: Keystroke {
                modifiers,
                key: "c".to_string(),
                key_char: None,
            },
            is_held: false,
            prefer_character_input: false,
        });
    }
    support::draw(visual);
    assert_eq!(clipboard_text(visual).as_deref(), Some(CLIPBOARD_SENTINEL));
}

fn assert_plain_and_shift_edit_keys_work(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    overflow_text: &str,
) {
    support::press(visual, word_select_left_chord());
    support::draw(visual);
    assert!(composer_selection_present(visual, window));
    support::press(visual, primary_chord("c"));
    support::draw(visual);
    assert_eq!(clipboard_text(visual).as_deref(), Some("word"));

    support::press(visual, primary_chord("a"));
    support::press(visual, primary_chord("x"));
    support::draw(visual);
    assert_eq!(composer_text(visual, window), "");
    assert_eq!(clipboard_text(visual).as_deref(), Some(overflow_text));

    support::press(visual, primary_chord("v"));
    support::draw(visual);
    assert_eq!(composer_text(visual, window), overflow_text);

    support::press(visual, primary_chord("z"));
    support::draw(visual);
    assert_eq!(composer_text(visual, window), "");

    support::press(visual, primary_chord("shift-z"));
    support::draw(visual);
    assert_eq!(composer_text(visual, window), overflow_text);

    support::press(visual, "shift-enter");
    support::draw(visual);
    assert_eq!(composer_text(visual, window), format!("{overflow_text}\n"));
}

#[test]
fn b68_b34_pure_edit_keys_require_primary_alone_on_both_platforms() {
    let both = KeyModifiers {
        control: true,
        platform: true,
        ..KeyModifiers::default()
    };
    for platform in [Platform::MacOs, Platform::Other] {
        let primary = platform_primary(platform);
        let wrong = opposite_primary(platform);
        let rejected = [
            KeyModifiers {
                shift: true,
                ..primary
            },
            KeyModifiers {
                alt: true,
                ..primary
            },
            KeyModifiers {
                function: true,
                ..primary
            },
            wrong,
            both,
        ];
        for (key, expected) in [
            ("a", MoveCommand::SelectAll),
            ("c", MoveCommand::Copy),
            ("x", MoveCommand::Cut),
            ("v", MoveCommand::Paste),
        ] {
            assert_eq!(command_for_key(key, primary, platform), Some(expected));
            assert_eq!(
                command_for_key(&key.to_ascii_uppercase(), primary, platform),
                Some(expected)
            );
            for modifiers in rejected {
                assert_eq!(command_for_key(key, modifiers, platform), None);
            }
        }
    }
}

#[test]
fn b68_b34_pure_shift_moves_stay_intact_on_both_platforms() {
    let shift_only = KeyModifiers {
        shift: true,
        ..KeyModifiers::default()
    };
    let alt_shift = KeyModifiers {
        alt: true,
        shift: true,
        ..KeyModifiers::default()
    };
    let other_shift = KeyModifiers {
        shift: true,
        ..platform_primary(Platform::Other)
    };
    let mac_shift = KeyModifiers {
        shift: true,
        ..platform_primary(Platform::MacOs)
    };
    let checks = [
        ("left", shift_only, Platform::Other, MoveCommand::Left),
        ("left", other_shift, Platform::Other, MoveCommand::WordLeft),
        (
            "right",
            other_shift,
            Platform::Other,
            MoveCommand::WordRight,
        ),
        ("left", alt_shift, Platform::MacOs, MoveCommand::WordLeft),
        ("right", alt_shift, Platform::MacOs, MoveCommand::WordRight),
        ("left", mac_shift, Platform::MacOs, MoveCommand::Home),
        ("right", mac_shift, Platform::MacOs, MoveCommand::End),
        ("home", other_shift, Platform::Other, MoveCommand::DocStart),
        ("end", mac_shift, Platform::MacOs, MoveCommand::DocEnd),
    ];
    for (key, modifiers, platform, expected) in checks {
        assert_eq!(command_for_key(key, modifiers, platform), Some(expected));
    }
}

#[test]
fn b68_b34_pure_undo_and_redo_stay_intact_on_both_platforms() {
    let other = platform_primary(Platform::Other);
    let mac = platform_primary(Platform::MacOs);
    let other_shift = KeyModifiers {
        shift: true,
        ..other
    };
    let mac_shift = KeyModifiers { shift: true, ..mac };
    assert_eq!(
        command_for_key("z", mac, Platform::MacOs),
        Some(MoveCommand::Undo)
    );
    assert_eq!(
        command_for_key("z", mac_shift, Platform::MacOs),
        Some(MoveCommand::Redo)
    );
    assert_eq!(
        command_for_key("z", other, Platform::Other),
        Some(MoveCommand::Undo)
    );
    assert_eq!(
        command_for_key("z", other_shift, Platform::Other),
        Some(MoveCommand::Redo)
    );
    assert_eq!(
        command_for_key("y", other, Platform::Other),
        Some(MoveCommand::Redo)
    );
    assert_eq!(command_for_key("y", other_shift, Platform::Other), None);
    assert_eq!(command_for_key("y", mac, Platform::MacOs), None);
}

#[gpui::test]
fn b89_unfocused_paste_runs_when_composer_shows_and_stops_on_loading_and_failed_routes(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) =
        open_window_on_ready_thread(cx, "hidden-paste", default_binding_rules());
    assert!(visual.debug_bounds(TEXT_FIELD_SELECTOR).is_some());

    focus_root(&mut visual, window);
    set_clipboard(&mut visual, "ready-paste");
    support::press(&mut visual, primary_chord("v"));
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window), "ready-paste");
    assert!(composer_focused(&mut visual, window));

    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: ENV_ID.to_string(),
                thread_id: LOADING_THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.poll_at(Duration::ZERO, cx);
    });
    assert_hidden_route_blocks_paste(&mut visual, window, "loading-paste");

    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: ENV_ID.to_string(),
                thread_id: FAILED_THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(failed_thread_data(FAILED_THREAD_ID)), cx);
        view.poll_at(Duration::ZERO, cx);
    });
    assert_hidden_route_blocks_paste(&mut visual, window, "failed-paste");
}

fn assert_alt_copy_yields_to_shortcut(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let visible_before = visual.debug_bounds(SIDEBAR_PANEL_ID).is_some();
    set_sidebar_chord(visual, window, "primary+alt+c");
    focus_composer(visual, window);
    set_clipboard(visual, CLIPBOARD_SENTINEL);
    support::press(visual, primary_chord("alt-c"));
    support::draw(visual);
    assert_ne!(
        visual.debug_bounds(SIDEBAR_PANEL_ID).is_some(),
        visible_before
    );
    assert_eq!(clipboard_text(visual).as_deref(), Some(CLIPBOARD_SENTINEL));
}

#[gpui::test]
fn b68_b150_shifted_and_alt_edit_keys_run_custom_shortcuts_in_focused_fields(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) =
        open_window_on_ready_thread(cx, "shifted-shortcuts", default_binding_rules());
    with_main_view(&mut visual, window, |view, _, cx| {
        view.replace_composer_text("hello world", cx);
    });
    for (key, shift_suffix) in [
        ("a", "shift-a"),
        ("c", "shift-c"),
        ("x", "shift-x"),
        ("v", "shift-v"),
    ] {
        let visible_before = visual.debug_bounds(SIDEBAR_PANEL_ID).is_some();
        set_sidebar_chord(&mut visual, window, &format!("primary+shift+{key}"));
        focus_composer(&mut visual, window);
        if key == "c" || key == "x" {
            support::press(&mut visual, word_select_left_chord());
            support::draw(&mut visual);
            assert!(composer_selection_present(&mut visual, window));
        }
        set_clipboard(&mut visual, CLIPBOARD_SENTINEL);
        support::press(&mut visual, primary_chord(shift_suffix));
        support::draw(&mut visual);
        assert_ne!(
            visual.debug_bounds(SIDEBAR_PANEL_ID).is_some(),
            visible_before
        );
        assert_eq!(composer_text(&mut visual, window), "hello world");
        assert_eq!(
            clipboard_text(&mut visual).as_deref(),
            Some(CLIPBOARD_SENTINEL)
        );
        if key == "a" {
            assert!(!composer_selection_present(&mut visual, window));
        }
        if key == "c" || key == "x" {
            support::press(&mut visual, "right");
            support::draw(&mut visual);
        }
    }
    assert_alt_copy_yields_to_shortcut(&mut visual, window);
    assert_rename_field_yields_shifted_copy(&mut visual, window);
}

#[gpui::test]
fn b68_b28_unmapped_shifted_edit_keys_do_nothing_while_plain_and_shift_field_keys_work(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) =
        open_window_on_ready_thread(cx, "plain-and-shift", default_binding_rules());
    let overflow_text = (0..OVERFLOW_LINE_COUNT)
        .map(|index| format!("line {index} word"))
        .collect::<Vec<_>>()
        .join("\n");
    with_main_view(&mut visual, window, |view, _, cx| {
        view.replace_composer_text(&overflow_text, cx);
    });
    focus_composer(&mut visual, window);
    set_clipboard(&mut visual, CLIPBOARD_SENTINEL);

    for shift_suffix in ["shift-a", "shift-c", "shift-x", "shift-v"] {
        support::press(&mut visual, primary_chord(shift_suffix));
        support::draw(&mut visual);
        assert_eq!(composer_text(&mut visual, window), overflow_text);
        assert_eq!(
            clipboard_text(&mut visual).as_deref(),
            Some(CLIPBOARD_SENTINEL)
        );
        assert!(!composer_selection_present(&mut visual, window));
    }
    assert_extra_modifier_copy_ignored(&mut visual);
    assert_plain_and_shift_edit_keys_work(&mut visual, window, &overflow_text);
}
