mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext,
    Window, point, px, size,
};
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::notices::{Notice, NoticeKind};
use raktar_app::preferences::{
    AppearanceMode, ClockFormat, DevicePreferences, InterfaceLanguage, SendShortcut,
};
use raktar_app::route_view::{CatalogData, Route};
use raktar_app::settings_model::SettingsFrame;
use raktar_app::settings_texts as texts;
use raktar_app::shell_runner::ShellHandle;
use raktar_app::sidebar_view::{SIDEBAR_OVERLAY_DIM_ID, SIDEBAR_PANEL_ID, SIDEBAR_SETTINGS_ID};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::theme::{ResolvedAppearance, TOP_BAR_HEIGHT, Theme};
use raktar_app::window_placement::{Placement, PlacementTracker};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const WAIT_LIMIT: Duration = Duration::from_secs(5);
const WAIT_STEP: Duration = Duration::from_millis(10);
const TOLERANCE: f32 = 1.0;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-settings-{name}-{}-{id}",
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

fn open_at(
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
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
        cx.notify();
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn poll_main(visual: &mut VisualTestContext, window: AnyWindowHandle, now: Duration) {
    with_main_view(visual, window, |view, _window, cx| {
        view.poll_at(now, cx);
    });
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

fn preferences(visual: &mut VisualTestContext) -> DevicePreferences {
    visual.update(|_, app| {
        app.try_global::<DevicePreferences>()
            .copied()
            .unwrap_or_default()
    })
}

fn theme(visual: &mut VisualTestContext) -> Theme {
    visual.update(|_, app| {
        app.try_global::<Theme>()
            .copied()
            .unwrap_or_else(Theme::light)
    })
}

fn wait_for_preferences(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    want: DevicePreferences,
) -> bool {
    let started = Instant::now();
    while started.elapsed() < WAIT_LIMIT {
        poll_main(visual, window, Duration::from_millis(100));
        support::draw(visual);
        if preferences(visual) == want {
            return true;
        }
        std::thread::sleep(WAIT_STEP);
    }
    false
}

fn wait_for_saved(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    store: &FileStateStore,
    want: DevicePreferences,
) -> bool {
    let started = Instant::now();
    while started.elapsed() < WAIT_LIMIT {
        poll_main(visual, window, Duration::from_millis(100));
        let pending = with_main_view(visual, window, |view, _window, cx| {
            view.preference_writes_pending(cx)
        });
        if !pending && store.load_preferences() == want {
            return true;
        }
        std::thread::sleep(WAIT_STEP);
    }
    false
}

fn wait_for_no_pending(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    let started = Instant::now();
    while started.elapsed() < WAIT_LIMIT {
        poll_main(visual, window, Duration::from_millis(100));
        support::draw(visual);
        let pending = with_main_view(visual, window, |view, _window, cx| {
            view.preference_writes_pending(cx)
        });
        if !pending {
            return true;
        }
        std::thread::sleep(WAIT_STEP);
    }
    false
}

fn assert_screen_frame(visual: &mut VisualTestContext, expected: SettingsFrame) {
    let bounds: Bounds<Pixels> = visual
        .debug_bounds("settings-screen")
        .expect("settings screen");
    let x = bounds.origin.x.as_f32();
    let y = bounds.origin.y.as_f32();
    let width = bounds.size.width.as_f32();
    let height = bounds.size.height.as_f32();
    assert!((x - expected.x).abs() < TOLERANCE);
    assert!((y - expected.y).abs() < TOLERANCE);
    assert!((width - expected.width).abs() < TOLERANCE);
    assert!((height - expected.height).abs() < TOLERANCE);
}

fn open_settings(visual: &mut VisualTestContext) {
    click(visual, SIDEBAR_SETTINGS_ID);
    assert!(visual.debug_bounds("settings-screen").is_some());
}

#[gpui::test]
fn a1_a34_b1_b65_settings_opens_from_home_thread_and_draft(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "routes", 1100, 700, |_, _| {});
    let routes = [
        None,
        Some(Route::Thread {
            environment_id: "env-1".to_string(),
            thread_id: "t1".to_string(),
        }),
        Some(Route::Draft {
            draft_id: "d1".to_string(),
        }),
    ];
    for route in routes {
        if let Some(route) = route {
            with_main_view(&mut visual, window, |view, window, cx| {
                view.open_route(route, window, cx);
            });
            support::draw(&mut visual);
        }
        let before = with_main_view(&mut visual, window, |view, _window, _cx| {
            view.route_history().entries().len()
        });
        let control = visual
            .debug_bounds(SIDEBAR_SETTINGS_ID)
            .expect("settings control");
        let footer = visual.debug_bounds("sidebar-footer").expect("footer");
        assert!((control.origin.x.as_f32() - footer.origin.x.as_f32()).abs() < 20.0);
        open_settings(&mut visual);
        assert!(visual.debug_bounds("settings-close").is_some());
        assert!(visual.debug_bounds("settings-nav-basic").is_some());
        assert!(visual.debug_bounds("settings-nav-look").is_some());
        assert!(visual.debug_bounds("settings-nav-composer").is_some());
        assert!(visual.debug_bounds("settings-nav-keyboard").is_some());
        assert!(visual.debug_bounds("settings-nav-providers").is_some());
        let tree = support::a11y_tree(&mut visual);
        assert!(tree.contains(texts::GROUP_GENERAL_LABEL));
        assert!(tree.contains(texts::GROUP_AGENTS_LABEL));
        assert!(tree.contains(texts::PAGE_BASIC_TITLE));
        assert!(tree.contains(texts::PAGE_LOOK_TITLE));
        assert!(tree.contains(texts::PAGE_COMPOSER_TITLE));
        assert!(tree.contains(texts::PAGE_KEYBOARD_TITLE));
        assert!(tree.contains(texts::PAGE_PROVIDERS_TITLE));
        click(&mut visual, "settings-close");
        assert!(visual.debug_bounds("settings-screen").is_none());
        let after = with_main_view(&mut visual, window, |view, _window, _cx| {
            view.route_history().entries().len()
        });
        assert_eq!(before, after);
    }
}

#[gpui::test]
fn b213_b214_a63_settings_frame_follows_window_and_fills_below_top_bar(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_at(cx, "frame", 1100, 780, |_, _| {});
    open_settings(&mut visual);
    let normal = SettingsFrame::for_window(1100.0, 780.0);
    assert!((normal.x - 40.0).abs() < 0.01);
    assert_screen_frame(&mut visual, normal);
    visual.simulate_resize(size(px(1000.0), px(780.0)));
    visual.run_until_parked();
    support::draw(&mut visual);
    let narrower = SettingsFrame::for_window(1000.0, 780.0);
    assert!((narrower.x - 24.0).abs() < 0.01);
    assert_screen_frame(&mut visual, narrower);
    if cfg!(not(target_os = "macos")) {
        let buttons = visual
            .debug_bounds("window-close")
            .expect("window close control");
        assert!(buttons.origin.y.as_f32() < TOP_BAR_HEIGHT);
    }
    let screen = visual.debug_bounds("settings-screen").expect("screen");
    assert!(screen.origin.y.as_f32() >= TOP_BAR_HEIGHT - TOLERANCE);
    visual.simulate_resize(size(px(639.0), px(780.0)));
    visual.run_until_parked();
    support::draw(&mut visual);
    let filled = SettingsFrame::for_window(639.0, 780.0);
    assert_screen_frame(&mut visual, filled);
    assert!(filled.x.abs() < 0.01 && (filled.y - TOP_BAR_HEIGHT).abs() < 0.01);
    assert!((filled.width - 639.0).abs() < 0.01);
}

#[gpui::test]
fn b215_a64_close_control_escape_repeat_and_dim_press_start_end(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_at(cx, "close", 1100, 780, |_, _| {});
    open_settings(&mut visual);
    click(&mut visual, "settings-close");
    assert!(visual.debug_bounds("settings-screen").is_none());
    open_settings(&mut visual);
    support::key_down(&mut visual, "escape", true);
    support::draw(&mut visual);
    assert!(visual.debug_bounds("settings-screen").is_some());
    support::key_up(&mut visual, "escape");
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds("settings-screen").is_none());
    open_settings(&mut visual);
    let screen = visual
        .debug_bounds("settings-screen")
        .expect("screen center");
    let inside = screen.center();
    let outside = point(px(8.0), px(100.0));
    visual.simulate_mouse_down(outside, gpui::MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_up(inside, gpui::MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.debug_bounds("settings-screen").is_some());
    visual.simulate_mouse_down(inside, gpui::MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_up(outside, gpui::MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.debug_bounds("settings-screen").is_some());
    visual.simulate_click(outside, Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.debug_bounds("settings-screen").is_none());
}

#[gpui::test]
fn b216_b217_b218_a65_navigation_start_page_and_narrow_strip(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_at(cx, "nav", 1100, 700, |_, _| {});
    open_settings(&mut visual);
    assert!(visual.debug_bounds("settings-page-basic").is_some());
    click(&mut visual, "settings-nav-look");
    assert!(visual.debug_bounds("settings-page-look").is_some());
    click(&mut visual, "settings-close");
    open_settings(&mut visual);
    assert!(visual.debug_bounds("settings-page-basic").is_some());
    assert!(visual.debug_bounds("settings-page-look").is_none());
    let basic = visual
        .debug_bounds("settings-nav-basic")
        .expect("basic nav");
    let look = visual.debug_bounds("settings-nav-look").expect("look nav");
    let composer = visual
        .debug_bounds("settings-nav-composer")
        .expect("composer nav");
    let keyboard = visual
        .debug_bounds("settings-nav-keyboard")
        .expect("keyboard nav");
    let providers = visual
        .debug_bounds("settings-nav-providers")
        .expect("providers nav");
    assert!(
        basic.origin.y < look.origin.y
            && look.origin.y < composer.origin.y
            && composer.origin.y < keyboard.origin.y
            && keyboard.origin.y < providers.origin.y
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::GROUP_GENERAL_LABEL));
    assert!(tree.contains(texts::GROUP_AGENTS_LABEL));
    visual.simulate_resize(size(px(767.0), px(700.0)));
    visual.run_until_parked();
    support::draw(&mut visual);
    let nav = visual.debug_bounds("settings-nav").expect("nav");
    assert!((nav.size.width.as_f32() - 56.0).abs() < TOLERANCE);
    let icon = visual
        .debug_bounds("settings-nav-composer")
        .expect("composer icon");
    assert!(icon.size.width.as_f32() <= 56.0 + TOLERANCE);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::PAGE_BASIC_TITLE));
    assert!(tree.contains(texts::PAGE_LOOK_TITLE));
    assert!(tree.contains(texts::PAGE_COMPOSER_TITLE));
    assert!(tree.contains(texts::PAGE_KEYBOARD_TITLE));
}

#[gpui::test]
fn b9_b11_a4_a6_look_page_offers_modes_and_applies_theme(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_at(cx, "look", 1100, 700, |_, _| {});
    open_settings(&mut visual);
    click(&mut visual, "settings-nav-look");
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::APPEARANCE_SYSTEM));
    assert!(tree.contains(texts::APPEARANCE_LIGHT));
    assert!(tree.contains(texts::APPEARANCE_DARK));
    assert!(tree.contains("\"role\": \"RadioGroup\""));
    assert!(tree.contains("\"toggled\": \"True\""));
    assert!(tree.contains("\"toggled\": \"False\""));
    assert_eq!(
        preferences(&mut visual).appearance_mode,
        AppearanceMode::System
    );
    click(&mut visual, "settings-appearance-dark");
    assert_eq!(
        preferences(&mut visual).appearance_mode,
        AppearanceMode::Dark
    );
    assert_eq!(theme(&mut visual).appearance, ResolvedAppearance::Dark);
    click(&mut visual, "settings-appearance-light");
    assert_eq!(theme(&mut visual).appearance, ResolvedAppearance::Light);
    click(&mut visual, "settings-appearance-dark");
    let store = FileStateStore::new(dir.path());
    let want = DevicePreferences::defaults().with_appearance_mode(AppearanceMode::Dark);
    assert!(wait_for_saved(&mut visual, window, &store, want));
}

#[gpui::test]
fn b14_b17_b20_a7_a8_a9_basic_and_composer_pages_show_and_apply_values(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_at(cx, "values", 1100, 700, |_, _| {});
    open_settings(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::SETTING_LANGUAGE));
    assert!(tree.contains(texts::LANGUAGE_SYSTEM) && tree.contains(texts::LANGUAGE_ENGLISH));
    assert!(tree.contains(texts::SETTING_CLOCK));
    assert!(tree.contains(texts::CLOCK_12_HOUR) && tree.contains(texts::CLOCK_24_HOUR));
    click(&mut visual, "settings-language-system");
    assert_eq!(
        preferences(&mut visual).interface_language,
        InterfaceLanguage::SystemDefault
    );
    click(&mut visual, "settings-clock-24");
    assert_eq!(
        preferences(&mut visual).clock_format,
        ClockFormat::TwentyFourHour
    );
    click(&mut visual, "settings-nav-composer");
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::SETTING_SEND) && tree.contains(texts::SEND_ENTER));
    let platform = raktar_app::shortcuts::Platform::current();
    let multiline =
        texts::send_shortcut_label(SendShortcut::PrimaryModifierEnterMultiline, platform);
    let always = texts::send_shortcut_label(SendShortcut::PrimaryModifierEnterAlways, platform);
    assert!(tree.contains(&multiline) && tree.contains(&always));
    click(&mut visual, "settings-send-always");
    let want = DevicePreferences::defaults()
        .with_interface_language(InterfaceLanguage::SystemDefault)
        .with_clock_format(ClockFormat::TwentyFourHour)
        .with_send_shortcut(SendShortcut::PrimaryModifierEnterAlways);
    assert_eq!(preferences(&mut visual), want);
    let store = FileStateStore::new(dir.path());
    assert!(wait_for_saved(&mut visual, window, &store, want));
}

#[gpui::test]
fn b39_b40_a20_restore_defaults_lists_changes_and_asks_confirmation(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_at(cx, "restore", 1100, 700, |_, _| {});
    open_settings(&mut visual);
    click(&mut visual, "settings-nav-look");
    click(&mut visual, "settings-appearance-dark");
    click(&mut visual, "settings-nav-basic");
    click(&mut visual, "settings-clock-24");
    assert!(visual.debug_bounds("settings-restore-defaults").is_some());
    click(&mut visual, "settings-restore-defaults");
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::RESTORE_DIALOG_TITLE));
    assert!(tree.contains(texts::SETTING_APPEARANCE) && tree.contains(texts::SETTING_CLOCK));
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds("dialog-confirm").is_none());
    assert!(visual.debug_bounds("settings-screen").is_some());
    assert_eq!(
        preferences(&mut visual).appearance_mode,
        AppearanceMode::Dark
    );
    click(&mut visual, "settings-restore-defaults");
    click(&mut visual, "dialog-confirm");
    support::draw(&mut visual);
    assert_eq!(preferences(&mut visual), DevicePreferences::defaults());
    assert!(visual.debug_bounds("settings-restore-defaults").is_none());
    assert!(visual.debug_bounds("settings-screen").is_some());
    let store = FileStateStore::new(dir.path());
    assert!(wait_for_saved(
        &mut visual,
        window,
        &store,
        DevicePreferences::defaults()
    ));
}

#[gpui::test]
fn e1_a15_failed_appearance_write_reverts_mode_and_shows_notice(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_at(cx, "e1", 1100, 700, |_, _| {});
    fs::create_dir(dir.path().join("device-preferences.json")).expect("block preferences");
    open_settings(&mut visual);
    click(&mut visual, "settings-nav-look");
    click(&mut visual, "settings-appearance-dark");
    assert_eq!(
        preferences(&mut visual).appearance_mode,
        AppearanceMode::Dark
    );
    assert!(wait_for_preferences(
        &mut visual,
        window,
        DevicePreferences::defaults()
    ));
    assert_eq!(theme(&mut visual).appearance, ResolvedAppearance::Light);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::THEME_NOT_SAVED_NOTICE));
    assert!(visual.debug_bounds("settings-screen").is_some());
}

#[gpui::test]
fn e2_a16_failed_language_write_keeps_value_with_no_notice(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_at(cx, "e2", 1100, 700, |dir, _| {
        fs::create_dir(dir.path().join("device-preferences.json")).expect("block preferences");
    });
    open_settings(&mut visual);
    click(&mut visual, "settings-language-system");
    let kept =
        DevicePreferences::defaults().with_interface_language(InterfaceLanguage::SystemDefault);
    assert_eq!(preferences(&mut visual), kept);
    assert!(wait_for_no_pending(&mut visual, window));
    support::draw(&mut visual);
    assert_eq!(preferences(&mut visual), kept);
    let tree = support::a11y_tree(&mut visual);
    assert!(!tree.contains(texts::THEME_NOT_SAVED_NOTICE));
    assert!(visual.debug_bounds("notice-item-0").is_none());
    let store = FileStateStore::new(dir.path());
    assert_eq!(store.load_preferences(), DevicePreferences::defaults());
}

#[gpui::test]
fn b221_b222_a68_settings_focus_restore_and_sidebar_shortcut_behind(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "focus", 1100, 700, |_, _| {});
    open_settings(&mut visual);
    let focused = with_main_view(&mut visual, window, |view, window, cx| {
        view.settings_screen()
            .read_with(cx, |screen, _| screen.has_keyboard_focus(window))
    });
    assert!(focused);
    let toggle = if cfg!(target_os = "macos") {
        "cmd-b"
    } else {
        "ctrl-b"
    };
    support::press(&mut visual, toggle);
    support::draw(&mut visual);
    // Spec 15 B222 and A68: while Settings is open in a wide window, the sidebar shortcut toggles behind it.
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    assert!(visual.debug_bounds("settings-screen").is_some());
    support::press(&mut visual, toggle);
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    assert!(visual.debug_bounds("settings-screen").is_some());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds("settings-screen").is_none());
    let restored = with_main_view(&mut visual, window, |view, window, _cx| {
        view.sidebar_settings_focus().is_focused(window)
    });
    assert!(restored);
}

#[gpui::test]
fn b53_b65_a28_settings_from_overlay_closes_the_overlay(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_at(cx, "overlay-settings", 700, 600, |_, _| {});
    let toggle = if cfg!(target_os = "macos") {
        "cmd-b"
    } else {
        "ctrl-b"
    };
    support::press(&mut visual, toggle);
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    click(&mut visual, SIDEBAR_SETTINGS_ID);
    assert!(visual.debug_bounds("settings-screen").is_some());
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    assert!(visual.debug_bounds(SIDEBAR_OVERLAY_DIM_ID).is_none());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds("settings-screen").is_none());
}

#[gpui::test]
fn b49_s3_notice_layer_shows_above_settings_and_takes_no_press_outside(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "notice-layer", 1100, 700, |_, _| {});
    open_settings(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.push_notice(
            Notice::timed(
                "s3-test-notice",
                NoticeKind::Info,
                "A notice over the settings",
            ),
            cx,
        );
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(visual.debug_bounds("notice-item-0").is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("A notice over the settings"));
    click(&mut visual, "settings-close");
    assert!(visual.debug_bounds("settings-screen").is_none());
    assert!(visual.debug_bounds("notice-item-0").is_some());
}

#[gpui::test]
fn s1_low_window_scrolls_page_and_keyboard_focus_comes_into_view(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "scroll-low", 640, 400, |_, _| {});
    visual.update(|_, app| {
        app.set_global(DevicePreferences::defaults().with_appearance_mode(AppearanceMode::Dark));
    });
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(None, window, cx);
    });
    support::draw(&mut visual);
    let screen = visual
        .debug_bounds("settings-screen")
        .expect("settings screen");
    for _ in 0..13 {
        support::press(&mut visual, "tab");
        support::draw(&mut visual);
    }
    let restore = visual
        .debug_bounds("settings-restore-defaults")
        .expect("restore control");
    let screen_top = screen.origin.y.as_f32();
    let screen_bottom = screen_top + screen.size.height.as_f32();
    let screen_left = screen.origin.x.as_f32();
    let screen_right = screen_left + screen.size.width.as_f32();
    let top = restore.origin.y.as_f32();
    let left = restore.origin.x.as_f32();
    assert!(
        top >= screen_top - TOLERANCE
            && top + restore.size.height.as_f32() <= screen_bottom + TOLERANCE
    );
    assert!(
        left >= screen_left - TOLERANCE
            && left + restore.size.width.as_f32() <= screen_right + TOLERANCE
    );
}
