mod support;

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, FocusHandle, Hsla, Modifiers, Pixels, Subscription,
    TestAppContext, VisualTestContext, Window, point, px, rgb, size,
};
use raktar_app::control_look::{focus_mark_visible, window_focus_origin};
use raktar_app::control_look_rule::{ControlKind, FocusOrigin};
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings, LocalAgentVariable};
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::preferences::{AppearanceMode, DevicePreferences};
use raktar_app::providers_form_model::{CheckRequest, ProviderAction};
use raktar_app::route_view::CatalogData;
use raktar_app::settings_model::SettingsPageId;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::{LIGHT_PALETTE, Palette, Theme};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{CheckRequestReply, ConnectionState, ProviderRecord};
use serde_json::{Value, json};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const FOCUS_COLOR_EPSILON: f32 = 0.01;
const FOCUS_MIN_ALPHA: f32 = 0.9;
const FOCUS_POS_TOLERANCE: f32 = 2.0;
const PLACE_TOLERANCE: f32 = 1.0;
const EXTRA_TABS_PAST_END: usize = 3;
const DIALOG_TAB_COUNT: usize = 10;
const DIALOG_STOP_COUNT: usize = 2;
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 780;

#[derive(Clone, Copy)]
struct Stop {
    selector: &'static str,
    kind: ControlKind,
    bordered: bool,
}

const fn bordered_button(selector: &'static str) -> Stop {
    Stop {
        selector,
        kind: ControlKind::Button,
        bordered: true,
    }
}

const fn borderless_row(selector: &'static str) -> Stop {
    Stop {
        selector,
        kind: ControlKind::Row,
        bordered: false,
    }
}

const fn text_field_stop(selector: &'static str) -> Stop {
    Stop {
        selector,
        kind: ControlKind::TextField,
        bordered: true,
    }
}

const BASIC_DEFAULT_STOPS: [Stop; 12] = [
    bordered_button("settings-close"),
    text_field_stop("settings-search-box"),
    borderless_row("settings-nav-basic"),
    borderless_row("settings-nav-look"),
    borderless_row("settings-nav-composer"),
    borderless_row("settings-nav-keyboard"),
    borderless_row("settings-nav-providers"),
    bordered_button("settings-language-system"),
    bordered_button("settings-language-en"),
    bordered_button("settings-clock-system"),
    bordered_button("settings-clock-12"),
    bordered_button("settings-clock-24"),
];

const BASIC_DIRTY_STOPS: [Stop; 13] = [
    bordered_button("settings-close"),
    text_field_stop("settings-search-box"),
    borderless_row("settings-nav-basic"),
    borderless_row("settings-nav-look"),
    borderless_row("settings-nav-composer"),
    borderless_row("settings-nav-keyboard"),
    borderless_row("settings-nav-providers"),
    bordered_button("settings-language-system"),
    bordered_button("settings-language-en"),
    bordered_button("settings-clock-system"),
    bordered_button("settings-clock-12"),
    bordered_button("settings-clock-24"),
    bordered_button("settings-restore-defaults"),
];

const LOOK_STOPS: [Stop; 10] = [
    bordered_button("settings-close"),
    text_field_stop("settings-search-box"),
    borderless_row("settings-nav-basic"),
    borderless_row("settings-nav-look"),
    borderless_row("settings-nav-composer"),
    borderless_row("settings-nav-keyboard"),
    borderless_row("settings-nav-providers"),
    bordered_button("settings-appearance-system"),
    bordered_button("settings-appearance-light"),
    bordered_button("settings-appearance-dark"),
];

const COMPOSER_STOPS: [Stop; 10] = [
    bordered_button("settings-close"),
    text_field_stop("settings-search-box"),
    borderless_row("settings-nav-basic"),
    borderless_row("settings-nav-look"),
    borderless_row("settings-nav-composer"),
    borderless_row("settings-nav-keyboard"),
    borderless_row("settings-nav-providers"),
    bordered_button("settings-send-enter"),
    bordered_button("settings-send-multiline"),
    bordered_button("settings-send-always"),
];

const SETTINGS_NAV_AND_CLOSE: [Stop; 7] = [
    bordered_button("settings-close"),
    text_field_stop("settings-search-box"),
    borderless_row("settings-nav-basic"),
    borderless_row("settings-nav-look"),
    borderless_row("settings-nav-composer"),
    borderless_row("settings-nav-keyboard"),
    borderless_row("settings-nav-providers"),
];

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-keys-settings-{name}-{}-{id}",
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

fn open_app(cx: &mut TestAppContext, name: &str) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    open_app_inner(cx, name, false)
}

fn open_app_inner(
    cx: &mut TestAppContext,
    name: &str,
    with_worker: bool,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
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
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
        cx.notify();
    });
    support::draw(&mut visual);
    if with_worker {
        let shell = support::spawn_unstarted_worker(dir.path());
        support::install_shell_runtime(cx, dir.path(), WINDOW_WIDTH, WINDOW_HEIGHT, shell);
    }
    (dir, window, visual)
}

fn open_settings_page(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    page: SettingsPageId,
) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_settings(Some(page), window, cx);
    });
    support::draw(visual);
    with_main_view(visual, window, |view, _window, cx| {
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
}

fn is_focus_mark_border(color: Hsla, palette: Palette) -> bool {
    let mark = Hsla::from(rgb(palette.focus_mark));
    (color.h - mark.h).abs() < FOCUS_COLOR_EPSILON
        && (color.s - mark.s).abs() < FOCUS_COLOR_EPSILON
        && (color.l - mark.l).abs() < FOCUS_COLOR_EPSILON
        && color.a > FOCUS_MIN_ALPHA
}

fn has_focus_mark_at_bounds(
    cx: &mut VisualTestContext,
    bounds: Bounds<Pixels>,
    palette: Palette,
) -> bool {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window.painted_quads().into_iter().any(|quad| {
            let dx = (quad.bounds.origin.x.0 - bounds.origin.x.as_f32() * scale).abs();
            let dy = (quad.bounds.origin.y.0 - bounds.origin.y.as_f32() * scale).abs();
            is_focus_mark_border(quad.border_color, palette)
                && dx <= FOCUS_POS_TOLERANCE
                && dy <= FOCUS_POS_TOLERANCE
        })
    })
}

fn has_focus_mark_quad(
    cx: &mut VisualTestContext,
    selector: &'static str,
    palette: Palette,
) -> bool {
    let bounds = cx.debug_bounds(selector).expect("element bounds");
    has_focus_mark_at_bounds(cx, bounds, palette)
}

fn focused_handle(visual: &mut VisualTestContext) -> Option<FocusHandle> {
    visual.update(|window, cx| window.focused(cx))
}

fn has_stop_mark(visual: &mut VisualTestContext, stop: Stop, palette: Palette) -> bool {
    if stop.bordered {
        has_focus_mark_quad(visual, stop.selector, palette)
    } else {
        visual.update(|window, cx| {
            window
                .focused(cx)
                .is_some_and(|handle| focus_mark_visible(&handle, stop.kind, window, cx))
        })
    }
}

fn focus_mark_bounds(cx: &mut VisualTestContext, palette: Palette) -> Option<Bounds<Pixels>> {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window.painted_quads().into_iter().find_map(|quad| {
            if !is_focus_mark_border(quad.border_color, palette) {
                return None;
            }
            Some(Bounds::new(
                point(
                    px(quad.bounds.origin.x.0 / scale),
                    px(quad.bounds.origin.y.0 / scale),
                ),
                size(
                    px(quad.bounds.size.width.0 / scale),
                    px(quad.bounds.size.height.0 / scale),
                ),
            ))
        })
    })
}

fn assert_same_bounds(label: &str, before: Bounds<Pixels>, after: Bounds<Pixels>) {
    let dw = (before.size.width.as_f32() - after.size.width.as_f32()).abs();
    let dh = (before.size.height.as_f32() - after.size.height.as_f32()).abs();
    assert!(
        dw <= PLACE_TOLERANCE && dh <= PLACE_TOLERANCE,
        "{label} resized: before={before:?} after={after:?}",
    );
}

fn click_selector(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

fn assert_outside_focus_not_active(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let (sidebar_settings, sidebar_toggle) = with_main_view(visual, window, |view, window, _| {
        (
            view.sidebar_settings_focus().is_focused(window),
            view.sidebar_toggle_focus().is_focused(window),
        )
    });
    assert!(!sidebar_settings);
    assert!(!sidebar_toggle);
}

fn assert_tab_and_shift_tab_round(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    stops: &[Stop],
) {
    for _ in 0..stops.len() + EXTRA_TABS_PAST_END {
        support::press(visual, "tab");
        support::draw(visual);
        assert_outside_focus_not_active(visual, window);
    }
    while !has_stop_mark(visual, stops[0], LIGHT_PALETTE) {
        support::press(visual, "tab");
        support::draw(visual);
    }
    for stop in stops.iter().skip(1) {
        support::press(visual, "tab");
        support::draw(visual);
        assert!(
            has_stop_mark(visual, *stop, LIGHT_PALETTE),
            "expected focus mark on {} during Tab round",
            stop.selector
        );
    }
    support::press(visual, "tab");
    support::draw(visual);
    assert!(has_stop_mark(visual, stops[0], LIGHT_PALETTE));

    for stop in stops.iter().rev() {
        support::press(visual, "shift-tab");
        support::draw(visual);
        assert!(
            has_stop_mark(visual, *stop, LIGHT_PALETTE),
            "expected focus mark on {} during Shift+Tab round",
            stop.selector
        );
    }
}

fn provider_record() -> Value {
    json!({
        "provider_id": "local-acp",
        "status": "ready",
        "found": true,
        "version": "1.2.3",
        "sign_in_status": "unknown",
        "checked_at": "2026-01-15T12:00:00Z",
        "models": [{"id": "default", "name": "Default"}],
        "permission_modes": ["ask_first", "accept_edits", "unrestricted"]
    })
}

fn ready_record() -> ProviderRecord {
    serde_json::from_value(provider_record()).expect("ready record")
}

fn connected_environment() -> EnvironmentViewData {
    let settings = LocalAgentSettings {
        provider_id: "local-acp".to_string(),
        enabled: true,
        display_name: Some("Agent".to_string()),
        executable: "/bin/agent".to_string(),
        arguments: vec!["--one".to_string()],
        environment_variables: vec![
            LocalAgentVariable {
                name: "API".to_string(),
                value: Some("v1".to_string()),
                sensitive: false,
                redacted: false,
            },
            LocalAgentVariable {
                name: "TOKEN".to_string(),
                value: None,
                sensitive: true,
                redacted: true,
            },
        ],
    };
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({
            "environment_identity": "env-1",
            "display_name": "Work"
        })),
        server_settings: Arc::new(json!({"display_name": "Work"})),
        keyboard_bindings: Arc::new(KeyboardBindings::default()),
        provider_records: Arc::new(json!([provider_record()])),
        local_agent_settings: Arc::new(vec![settings]),
        startup_report: Arc::new(None),
    }))
}

fn connect_local(view: &mut MainWindow, cx: &mut gpui::Context<MainWindow>) {
    let snapshot = ShellSnapshot {
        view: LocalConnectionView {
            state: ConnectionState::Connected,
            reason: None,
            identity: Some("env-1".to_string()),
            startup_notice: None,
            caches: Default::default(),
        },
        server_ready: true,
        readiness_seen: true,
    };
    view.apply_shell_event(ShellEvent::Snapshot(snapshot), Duration::ZERO, cx);
    view.apply_environment_data(connected_environment(), cx);
    view.poll_at(Duration::ZERO, cx);
}

fn providers_tab_stops(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
) -> Vec<FocusHandle> {
    with_main_view(visual, window, |view, _window, cx| {
        let page = view
            .settings_screen()
            .read_with(cx, |screen, _| screen.providers_page().clone());
        page.read_with(cx, |page, cx| page.tab_stops(cx))
    })
}

fn capture_check_requests(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
) -> (Rc<RefCell<Vec<CheckRequest>>>, Subscription) {
    let checks = Rc::new(RefCell::new(Vec::new()));
    let copy = Rc::clone(&checks);
    let sub = with_main_view(visual, window, |view, _window, cx| {
        let page = view.settings_screen().read(cx).providers_page().clone();
        cx.subscribe(&page, move |_this, _page, action: &ProviderAction, _cx| {
            if let ProviderAction::Check(request) = action {
                copy.borrow_mut().push(request.clone());
            }
        })
    });
    (checks, sub)
}

fn deliver_check_reply(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    command_id: String,
) {
    let reply = CheckRequestReply {
        cursor: 2,
        provider_records: vec![ready_record()],
    };
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::CheckRequest {
                command_id,
                result: Ok(reply),
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(visual);
    support::draw(visual);
}

fn check_button_enabled(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main_view(visual, window, |view, _window, cx| {
        view.settings_screen().read_with(cx, |screen, cx| {
            screen.providers_page().read(cx).model().check_enabled()
        })
    })
}

#[gpui::test]
fn b60_b61_k2_settings_basic_look_composer_tab_round_and_pointer_hide(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_app(cx, "basic-look-composer");
    open_settings_page(&mut visual, window, SettingsPageId::BasicPreferences);
    assert!(visual.debug_bounds("settings-restore-defaults").is_none());
    let nav_before = visual
        .debug_bounds("settings-nav-basic")
        .expect("nav before");
    assert_tab_and_shift_tab_round(&mut visual, window, &BASIC_DEFAULT_STOPS);
    let nav_after = visual
        .debug_bounds("settings-nav-basic")
        .expect("nav after");
    assert_same_bounds("settings-nav-basic", nav_before, nav_after);

    click_selector(&mut visual, "settings-language-system");
    assert!(!has_focus_mark_quad(
        &mut visual,
        "settings-language-system",
        LIGHT_PALETTE
    ));

    visual.update(|_, app| {
        app.set_global(DevicePreferences::defaults().with_appearance_mode(AppearanceMode::Dark));
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds("settings-restore-defaults").is_some());
    assert_tab_and_shift_tab_round(&mut visual, window, &BASIC_DIRTY_STOPS);

    click_selector(&mut visual, "settings-nav-look");
    let look_handle = focused_handle(&mut visual).expect("look nav focus");
    assert!(
        !visual.update(|window, cx| {
            focus_mark_visible(&look_handle, ControlKind::Row, window, cx)
        })
    );
    assert_tab_and_shift_tab_round(&mut visual, window, &LOOK_STOPS);

    click_selector(&mut visual, "settings-nav-composer");
    assert_tab_and_shift_tab_round(&mut visual, window, &COMPOSER_STOPS);
}

fn assert_providers_wrap_from_field(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    stops: &[FocusHandle],
    executable: &FocusHandle,
) {
    support::press(visual, "tab");
    support::draw(visual);
    assert!(visual.update(|window, _| executable.is_focused(window)));
    assert_outside_focus_not_active(visual, window);

    for _ in 0..stops.len() {
        support::press(visual, "tab");
        support::draw(visual);
        assert_outside_focus_not_active(visual, window);
    }
    let wrapped_to_settings = SETTINGS_NAV_AND_CLOSE
        .iter()
        .any(|stop| has_stop_mark(visual, *stop, LIGHT_PALETTE))
        || stops
            .iter()
            .any(|handle| visual.update(|window, _| handle.is_focused(window)));
    assert!(wrapped_to_settings);
}

#[gpui::test]
fn b60_b61_providers_tab_wraps_from_text_field_and_keeps_field_mark(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_app(cx, "providers-tab");
    with_main_view(&mut visual, window, |view, _window, cx| {
        connect_local(view, cx);
    });
    open_settings_page(&mut visual, window, SettingsPageId::Providers);

    let stops = providers_tab_stops(&mut visual, window);
    assert_eq!(stops.len(), 15);
    let display_name = stops[2].clone();
    let executable = stops[3].clone();

    for _ in 0..SETTINGS_NAV_AND_CLOSE.len() + 3 {
        support::press(&mut visual, "tab");
        support::draw(&mut visual);
    }
    assert!(visual.update(|window, _| display_name.is_focused(window)));
    let field_bounds =
        focus_mark_bounds(&mut visual, LIGHT_PALETTE).expect("display name focus mark after tab");

    support::press(&mut visual, "shift-tab");
    support::draw(&mut visual);
    assert!(has_focus_mark_quad(
        &mut visual,
        "providers-enabled",
        LIGHT_PALETTE
    ));

    visual.simulate_click(field_bounds.center(), Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.update(|window, _| display_name.is_focused(window)));
    assert_eq!(
        visual.update(|window, app| window_focus_origin(window, app)),
        FocusOrigin::Pointer
    );
    assert!(has_focus_mark_at_bounds(
        &mut visual,
        field_bounds,
        LIGHT_PALETTE
    ));
    assert_providers_wrap_from_field(&mut visual, window, &stops, &executable);
}

#[gpui::test]
fn b73_k3_providers_check_disables_keeps_focus_in_settings_and_returns_focus(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_app_inner(cx, "providers-check-k3", true);
    with_main_view(&mut visual, window, |view, _window, cx| {
        connect_local(view, cx);
    });
    open_settings_page(&mut visual, window, SettingsPageId::Providers);
    let (checks, _sub) = capture_check_requests(&mut visual, window);

    let check_focus = providers_tab_stops(&mut visual, window)[0].clone();
    for _ in 0..BASIC_DIRTY_STOPS.len() {
        if visual.update(|window, _| check_focus.is_focused(window)) {
            break;
        }
        support::press(&mut visual, "tab");
        support::draw(&mut visual);
    }
    assert!(visual.update(|window, _| check_focus.is_focused(window)));
    assert!(has_focus_mark_quad(
        &mut visual,
        "providers-check",
        LIGHT_PALETTE
    ));

    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert_eq!(checks.borrow().len(), 1);
    assert!(!check_button_enabled(&mut visual, window));
    assert!(!visual.update(|window, _| check_focus.is_focused(window)));
    assert_outside_focus_not_active(&mut visual, window);
    assert!(focused_handle(&mut visual).is_some());

    let command_id = checks.borrow()[0].command_id.clone();
    deliver_check_reply(&mut visual, window, command_id);
    assert!(check_button_enabled(&mut visual, window));
    assert!(visual.update(|window, _| check_focus.is_focused(window)));
    assert_eq!(
        visual.update(|window, app| window_focus_origin(window, app)),
        FocusOrigin::Keyboard
    );
    assert!(has_focus_mark_quad(
        &mut visual,
        "providers-check",
        LIGHT_PALETTE
    ));
}

#[gpui::test]
fn b60_k2_restore_dialog_traps_tab_inside_dialog(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_app(cx, "restore-dialog-trap");
    visual.update(|_, app| {
        app.set_global(DevicePreferences::defaults().with_appearance_mode(AppearanceMode::Dark));
    });
    open_settings_page(&mut visual, window, SettingsPageId::BasicPreferences);
    click_selector(&mut visual, "settings-restore-defaults");
    assert!(visual.debug_bounds("dialog-confirm").is_some());
    assert!(visual.debug_bounds("dialog-cancel").is_some());

    let mut seen: Vec<FocusHandle> = Vec::new();
    for step in 0..DIALOG_TAB_COUNT {
        let key = if step < DIALOG_TAB_COUNT / 2 {
            "tab"
        } else {
            "shift-tab"
        };
        support::press(&mut visual, key);
        support::draw(&mut visual);
        assert_outside_focus_not_active(&mut visual, window);
        let screen_focused = with_main_view(&mut visual, window, |view, window, cx| {
            view.settings_screen()
                .read_with(cx, |screen, _| screen.has_keyboard_focus(window))
        });
        assert!(!screen_focused);
        for stop in BASIC_DIRTY_STOPS {
            if stop.bordered {
                assert!(
                    !has_focus_mark_quad(&mut visual, stop.selector, LIGHT_PALETTE),
                    "settings control {} took focus mark while dialog was open",
                    stop.selector
                );
            }
        }
        let handle = focused_handle(&mut visual).expect("dialog button focused");
        assert!(
            visual.update(|window, cx| {
                focus_mark_visible(&handle, ControlKind::Button, window, cx)
            })
        );
        if !seen.contains(&handle) {
            seen.push(handle);
        }
    }
    assert_eq!(seen.len(), DIALOG_STOP_COUNT);
    assert!(visual.debug_bounds("dialog-confirm").is_some());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds("dialog-confirm").is_none());
    assert!(visual.debug_bounds("settings-screen").is_some());
}
