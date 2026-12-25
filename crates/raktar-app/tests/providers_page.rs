mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Modifiers, TestAppContext, VisualTestContext, Window, px, size,
};
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings, LocalAgentVariable};
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::preferences::DevicePreferences;
use raktar_app::providers_form_model::ProvidersEvent;
use raktar_app::route_view::CatalogData;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::sidebar_view::SIDEBAR_SETTINGS_ID;
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::ConnectionState;
use serde_json::{Value, json};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-providers-{name}-{}-{id}",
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

fn open_at(cx: &mut TestAppContext, name: &str) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
    let placement = Placement {
        x: 0,
        y: 0,
        width: 1100,
        height: 780,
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

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

fn plain(name: &str, value: &str) -> LocalAgentVariable {
    LocalAgentVariable {
        name: name.to_string(),
        value: Some(value.to_string()),
        sensitive: false,
        redacted: false,
    }
}

fn redacted(name: &str) -> LocalAgentVariable {
    LocalAgentVariable {
        name: name.to_string(),
        value: None,
        sensitive: true,
        redacted: true,
    }
}

fn settings() -> LocalAgentSettings {
    LocalAgentSettings {
        provider_id: "local-acp".to_string(),
        enabled: true,
        display_name: Some("Agent".to_string()),
        executable: "/bin/agent".to_string(),
        arguments: vec!["--one".to_string(), "--two".to_string()],
        environment_variables: vec![plain("API", "v1"), redacted("TOKEN")],
    }
}

fn record() -> Value {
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

fn environment_with(settings: LocalAgentSettings) -> EnvironmentViewData {
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({
            "environment_identity": "env-1",
            "display_name": "Work"
        })),
        server_settings: Arc::new(json!({"display_name": "Work"})),
        keyboard_bindings: Arc::new(KeyboardBindings::default()),
        provider_records: Arc::new(json!([record()])),
        local_agent_settings: Arc::new(vec![settings]),
        startup_report: Arc::new(None),
    }))
}

fn environment() -> EnvironmentViewData {
    environment_with(settings())
}

fn connect(view: &mut MainWindow, cx: &mut gpui::Context<MainWindow>) {
    connect_environment(view, environment(), cx);
}

fn connect_environment(
    view: &mut MainWindow,
    environment: EnvironmentViewData,
    cx: &mut gpui::Context<MainWindow>,
) {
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
    view.apply_shell_event(ShellEvent::Snapshot(snapshot), Duration::from_secs(0), cx);
    view.apply_environment_data(environment, cx);
    view.poll_at(Duration::from_secs(0), cx);
}

fn open_providers(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    click(visual, SIDEBAR_SETTINGS_ID);
    click(visual, "settings-nav-providers");
    support::draw(visual);
    with_main_view(visual, window, |view, _window, cx| {
        view.poll_at(Duration::from_secs(0), cx);
    });
    support::draw(visual);
}

#[gpui::test]
fn b212_a62_providers_page_shows_connection_note(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_at(cx, "disconnected");
    click(&mut visual, SIDEBAR_SETTINGS_ID);
    click(&mut visual, "settings-nav-providers");
    assert!(visual.debug_bounds("settings-page-providers").is_some());
    assert!(visual.debug_bounds("providers-enabled").is_none());
    assert!(visual.debug_bounds("settings-nav-keyboard").is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("not connected"));
    assert!(!tree.contains("Display name"));
}

#[gpui::test]
fn b206_b211_a61_providers_page_shows_form_record_and_check_control(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "form");
    with_main_view(&mut visual, window, |view, _window, cx| connect(view, cx));
    support::draw(&mut visual);
    open_providers(&mut visual, window);
    assert!(visual.debug_bounds("settings-page-providers").is_some());
    assert!(visual.debug_bounds("providers-check").is_some());
    assert!(visual.debug_bounds("providers-enabled").is_some());
    assert!(visual.debug_bounds("providers-add-variable").is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Display name"));
    assert!(tree.contains("Executable"));
    assert!(tree.contains("Arguments"));
    assert!(tree.contains("Argument 1"));
    assert!(tree.contains("Argument 2"));
    assert!(tree.contains("Environment variables"));
    assert!(tree.contains("Provider record"));
    assert!(tree.contains("Agent"));
    assert!(tree.contains("Ready"));
    assert!(tree.contains("1.2.3"));
    assert!(tree.contains("Unknown"));
    assert!(tree.contains("API"));
    assert!(tree.contains("v1"));
    assert!(tree.contains("TOKEN"));
    assert!(tree.contains("The server holds a value"));
    assert!(tree.contains("Check the local agent"));
    assert!(tree.contains("Checked"));
}

fn long_providers_settings() -> LocalAgentSettings {
    let mut settings = settings();
    for index in 0..14 {
        let name = format!("V{index}");
        let value = format!("value-{index}");
        settings.environment_variables.push(plain(&name, &value));
    }
    settings
}

fn check_y(visual: &mut VisualTestContext) -> gpui::Pixels {
    visual
        .debug_bounds("providers-check")
        .expect("check")
        .origin
        .y
}

#[gpui::test]
fn b67_text_field_keeps_keys_and_a_button_scrolls_with_page_down(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "keys");
    with_main_view(&mut visual, window, |view, _window, cx| {
        connect_environment(view, environment_with(long_providers_settings()), cx);
    });
    support::draw(&mut visual);
    open_providers(&mut visual, window);
    visual.simulate_resize(size(px(1100.0), px(360.0)));
    support::draw(&mut visual);
    visual.update(|window, _| window.activate_window());
    let stops = with_main_view(&mut visual, window, |view, _window, cx| {
        let page = view
            .settings_screen()
            .read_with(cx, |screen, _| screen.providers_page().clone());
        page.read_with(cx, |page, cx| page.tab_stops(cx))
    });
    let field = stops.get(2).expect("display name field").clone();
    visual.update(|window, cx| window.focus(&field, cx));
    support::draw(&mut visual);
    let before = check_y(&mut visual);
    for key in ["home", "end", "up", "down"] {
        support::press(&mut visual, key);
    }
    support::draw(&mut visual);
    assert_eq!(before, check_y(&mut visual));
    support::press(&mut visual, "pagedown");
    support::draw(&mut visual);
    let field_down = check_y(&mut visual);
    assert!(
        field_down < before,
        "pagedown {:?} before {:?}",
        field_down,
        before
    );
    support::press(&mut visual, "pageup");
    support::draw(&mut visual);
    let field_up = check_y(&mut visual);
    assert!(
        field_up > field_down,
        "pageup {:?} down {:?}",
        field_up,
        field_down
    );
    let button = stops.first().expect("check button focus").clone();
    visual.update(|window, cx| window.focus(&button, cx));
    support::draw(&mut visual);
    support::press(&mut visual, "pagedown");
    support::draw(&mut visual);
    assert!(check_y(&mut visual) < field_up);
}

#[gpui::test]
fn b200_b209_providers_page_marks_empty_name_words_and_hides_secret(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "marks");
    with_main_view(&mut visual, window, |view, _window, cx| connect(view, cx));
    support::draw(&mut visual);
    open_providers(&mut visual, window);
    with_main_view(&mut visual, window, |view, _window, cx| {
        let page = view
            .settings_screen()
            .read_with(cx, |screen, _| screen.providers_page().clone());
        page.update(cx, |page, cx| {
            page.apply_from_main(ProvidersEvent::VariableAdded, cx);
            let new_id = page.model().variables().last().map(|row| row.id);
            if let Some(new_id) = new_id {
                page.apply_from_main(
                    ProvidersEvent::VariableValueChanged(new_id, "visible-value".to_string()),
                    cx,
                );
                page.apply_from_main(ProvidersEvent::VariableValueSubmitted(new_id), cx);
            }
            let token_id = page.model().variables().get(1).map(|row| row.id);
            if let Some(token_id) = token_id {
                page.apply_from_main(
                    ProvidersEvent::VariableValueChanged(token_id, "super-secret".to_string()),
                    cx,
                );
            }
        });
    });
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("A variable name is required."));
    assert!(tree.contains("Invalid value"));
    assert!(!tree.contains("visible-value"));
    assert!(!tree.contains("super-secret"));
}

#[gpui::test]
fn o2_b200_providers_page_shows_both_secret_marks_in_tree(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "two-secrets");
    let mut settings = settings();
    settings.environment_variables = vec![redacted("TOKEN_A"), redacted("TOKEN_B")];
    with_main_view(&mut visual, window, |view, _window, cx| {
        connect_environment(view, environment_with(settings), cx);
    });
    support::draw(&mut visual);
    open_providers(&mut visual, window);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("TOKEN_A") && tree.contains("TOKEN_B"));
    assert!(
        tree.matches("The server holds a value").count() >= 2,
        "expected two redacted marks in the tree"
    );
}
