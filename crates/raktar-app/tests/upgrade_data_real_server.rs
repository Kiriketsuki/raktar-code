//! Real-server desktop tests for starting on saved v0.1.0 and 98e89cee data.

mod support;
mod upgrade_data_support;

use std::path::Path;

use gpui::TestAppContext;
use raktar_app::local_state::ThreadTextKey;
use raktar_app::model_choice::LastModelChoice;
use raktar_app::preferences::{
    AppearanceMode, ClockFormat, DevicePreferences, InterfaceLanguage, SendShortcut,
};
use raktar_app::route_view::Route;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::welcome_gate_model::WelcomeOutput;
use raktar_app::window_placement::Placement;

use support::composer;
use upgrade_data_support::{
    DiskSnapshot, LiveSession, TempHome, assert_pre_start_event, assert_pre_start_files,
    assert_pre_start_read_model, assert_snapshots_equal, seed_fixture,
};

const FIXTURE_98E89CEE: &str = "main_98e89cee";
const FIXTURE_V010: &str = "v0_1_0";
const V010_SCHEMA_VERSIONS: [i64; 3] = [1, 2, 3];
const MAIN_98E8_SCHEMA_VERSIONS: [i64; 5] = [1, 2, 3, 4, 5];
const V010_JSON_FILES: [&str; 3] = ["device-preferences.json", "drafts.json", "sidebar.json"];
const MAIN_98E8_JSON_FILES: [&str; 6] = [
    "device-preferences.json",
    "drafts.json",
    "last-choice.json",
    "sidebar.json",
    "thread-texts.json",
    "window-placement.json",
];
const LEGACY_DISPLAY_NAME_EVENT: &str = "environment.display_name_set";
const DISPLAY_NAME_EVENT: &str = "setting.display_name_set";
const LOCAL_AGENT_SETTINGS_EVENT: &str = "setting.local_agent_settings_saved";
const PROJECT_CREATED_EVENT: &str = "project.created";
const THREAD_CREATED_EVENT: &str = "thread.created";
const ACTIVITY_ITEM_EVENT: &str = "activity_item.changed";
const ENV_SETTING_KIND: &str = "environment_setting";
const DISPLAY_NAME_KEY: &str = "display_name";
const LOCAL_AGENT_KIND: &str = "local_agent_settings";
const PROJECT_KIND: &str = "project";
const THREAD_KIND: &str = "thread";
const AGENT_NAME_98E89CEE: &str = "Sample Local Agent";

const ENV_98E89CEE: &str = "fca5c6cb-fcbb-4dff-a6d9-d0195a7256da";
const DISPLAY_NAME_98E89CEE: &str = "Sample 98e89cee Environment";
const PROJECT_98E89CEE: &str = "project-fixture-98e8";
const PROJECT_TITLE_98E89CEE: &str = "Sample Fixture Project";
const THREAD_98E89CEE: &str = "thread-fixture-98e8";
const THREAD_TITLE_98E89CEE: &str = "Sample Fixture Thread";
const DRAFT_ID_98E89CEE: &str = "draft-98e8-1";
const DRAFT_TEXT_98E89CEE: &str = "Draft note kept from 98e89cee.";
const UNSENT_TEXT_98E89CEE: &str = "Unsent reply kept from 98e89cee.";
const FIRST_MSG_98E89CEE: &str = "First message from 98e89cee.";
const SECOND_MSG_98E89CEE: &str = "Second message from 98e89cee.";
const PROVIDER_LOCAL_ACP: &str = "local-acp";
const MODEL_SAMPLE: &str = "sample-model";
const VISIT_TIME_98E89CEE: i64 = 1_735_100_005_000;
const PLACEMENT_X: i32 = 120;
const PLACEMENT_Y: i32 = 90;
const PLACEMENT_WIDTH: i32 = 1_120;
const PLACEMENT_HEIGHT: i32 = 740;
const EXPECTED_DRAFTS_AFTER_HOME_OPEN: usize = 2;

const ENV_V010: &str = "932b5a73-e3ee-44e4-ba10-e7fdf900cc29";
const DISPLAY_NAME_V010: &str = "Sample v0.1.0 Environment";
const PROJECT_V010: &str = "project-v010-sample";
const THREAD_V010: &str = "thread-v010-sample";
const DRAFT_ID_V010: &str = "draft-v010-1";
const DRAFT_TEXT_V010: &str = "Draft note kept from v0.1.0.";
const VISIT_TIME_V010: i64 = 1_735_000_005_000;

fn expected_prefs_98e89cee() -> DevicePreferences {
    DevicePreferences::defaults()
        .with_appearance_mode(AppearanceMode::Light)
        .with_interface_language(InterfaceLanguage::English)
        .with_clock_format(ClockFormat::TwentyFourHour)
        .with_send_shortcut(SendShortcut::Enter)
}

fn expected_prefs_v010() -> DevicePreferences {
    DevicePreferences::defaults()
        .with_appearance_mode(AppearanceMode::Dark)
        .with_interface_language(InterfaceLanguage::English)
        .with_clock_format(ClockFormat::TwentyFourHour)
        .with_send_shortcut(SendShortcut::PrimaryModifierEnterMultiline)
}

fn assert_loaded_98e89cee_store(home: &Path, check_initial_placement: bool) {
    let store = FileStateStore::new(home);
    let state = store.load_state();
    let draft = state.drafts.get(DRAFT_ID_98E89CEE).expect("98e89cee draft");
    assert_eq!(draft.text, DRAFT_TEXT_98E89CEE);
    let key = ThreadTextKey::new(ENV_98E89CEE, THREAD_98E89CEE);
    assert_eq!(
        state.thread_texts.unsent_text(&key),
        Some(UNSENT_TEXT_98E89CEE)
    );
    assert_eq!(
        state.last_model_choice,
        Some(LastModelChoice {
            provider_id: PROVIDER_LOCAL_ACP.to_string(),
            model: Some(MODEL_SAMPLE.to_string()),
        })
    );
    assert_eq!(
        state.sidebar.expanded_projects.get(PROJECT_98E89CEE),
        Some(&true)
    );
    assert_eq!(state.sidebar.project_order, vec![PROJECT_98E89CEE]);
    assert_eq!(
        state.sidebar.last_visit_times.get(THREAD_98E89CEE),
        Some(&VISIT_TIME_98E89CEE)
    );
    assert_eq!(state.sidebar.sidebar_open, Some(true));
    assert_eq!(store.load_preferences(), expected_prefs_98e89cee());
    if check_initial_placement {
        assert_eq!(
            store.load_window_placement(),
            Some(Placement {
                x: PLACEMENT_X,
                y: PLACEMENT_Y,
                width: PLACEMENT_WIDTH,
                height: PLACEMENT_HEIGHT,
                maximized: false,
            })
        );
    }
}

fn assert_loaded_v010_store(home: &Path) {
    let store = FileStateStore::new(home);
    let state = store.load_state();
    let draft = state.drafts.get(DRAFT_ID_V010).expect("v0.1.0 draft");
    assert_eq!(draft.text, DRAFT_TEXT_V010);
    assert_eq!(draft.first_message_id, None);
    assert_eq!(
        state.sidebar.expanded_projects.get(PROJECT_V010),
        Some(&true)
    );
    assert_eq!(state.sidebar.project_order, vec![PROJECT_V010]);
    assert_eq!(
        state.sidebar.last_visit_times.get(THREAD_V010),
        Some(&VISIT_TIME_V010)
    );
    assert_eq!(state.sidebar.sidebar_open, None);
    assert_eq!(store.load_preferences(), expected_prefs_v010());
}

fn wait_home_draft_opened(session: &mut LiveSession) -> String {
    let mut draft_id = None;
    session.wait_until("welcome gate skipped and home draft opened", |s| {
        composer::with_main_view(&mut s.visual, s.window, |view, _window, _cx| {
            if view.welcome_gate_output() != WelcomeOutput::Skipped {
                return false;
            }
            if let Route::Draft { draft_id: id } = view.route() {
                draft_id = Some(id.clone());
                return true;
            }
            false
        })
    });
    draft_id.expect("opened home draft id")
}

fn assert_98e89cee_sidebar_visible(session: &mut LiveSession) {
    let tree = support::a11y_tree(&mut session.visual);
    assert!(
        tree.contains(PROJECT_TITLE_98E89CEE),
        "missing project title in sidebar"
    );
    assert!(
        tree.contains(THREAD_TITLE_98E89CEE),
        "missing thread title in sidebar"
    );
    assert!(
        tree.contains(DRAFT_TEXT_98E89CEE),
        "missing draft row text in sidebar"
    );
}

fn verify_98e89cee_open_draft_and_thread(cx: &mut TestAppContext, home: &Path) {
    let mut session = LiveSession::start(cx, home);
    session.wait_live_catalog_and_environment();
    session.open_route_and_draw(Route::Draft {
        draft_id: DRAFT_ID_98E89CEE.to_string(),
    });
    assert_eq!(
        composer::composer_text(&mut session.visual, session.window).as_deref(),
        Some(DRAFT_TEXT_98E89CEE)
    );
    session.subscribe_thread(THREAD_98E89CEE);
    session.open_route_and_draw(Route::Thread {
        environment_id: ENV_98E89CEE.to_string(),
        thread_id: THREAD_98E89CEE.to_string(),
    });
    session.wait_thread_loaded(THREAD_98E89CEE);
    session.wait_until("fixture thread messages visible", |s| {
        let tree = support::a11y_tree(&mut s.visual);
        tree.contains(FIRST_MSG_98E89CEE) && tree.contains(SECOND_MSG_98E89CEE)
    });
    assert_eq!(
        composer::composer_text(&mut session.visual, session.window).as_deref(),
        Some(UNSENT_TEXT_98E89CEE)
    );
    session.assert_no_rejected_or_write_notices();
    session.assert_no_error_dialog();
    session.shutdown();
}

fn assert_seeded_98e89cee_state_folder(home: &Path) {
    let summary = assert_pre_start_files(home, ENV_98E89CEE, &MAIN_98E8_JSON_FILES, true);
    assert_eq!(summary.schema_versions, MAIN_98E8_SCHEMA_VERSIONS);
    assert_pre_start_event(&summary, DISPLAY_NAME_EVENT, DISPLAY_NAME_98E89CEE);
    assert_pre_start_event(&summary, LOCAL_AGENT_SETTINGS_EVENT, AGENT_NAME_98E89CEE);
    assert_pre_start_event(&summary, PROJECT_CREATED_EVENT, PROJECT_TITLE_98E89CEE);
    assert_pre_start_event(&summary, THREAD_CREATED_EVENT, THREAD_TITLE_98E89CEE);
    assert_pre_start_event(&summary, ACTIVITY_ITEM_EVENT, FIRST_MSG_98E89CEE);
    assert_pre_start_event(&summary, ACTIVITY_ITEM_EVENT, SECOND_MSG_98E89CEE);
    assert_pre_start_read_model(
        &summary,
        ENV_SETTING_KIND,
        DISPLAY_NAME_KEY,
        DISPLAY_NAME_98E89CEE,
    );
    assert_pre_start_read_model(
        &summary,
        LOCAL_AGENT_KIND,
        PROVIDER_LOCAL_ACP,
        AGENT_NAME_98E89CEE,
    );
    assert_pre_start_read_model(
        &summary,
        PROJECT_KIND,
        PROJECT_98E89CEE,
        PROJECT_TITLE_98E89CEE,
    );
    assert_pre_start_read_model(
        &summary,
        THREAD_KIND,
        THREAD_98E89CEE,
        THREAD_TITLE_98E89CEE,
    );
    assert_loaded_98e89cee_store(home, true);
}

fn assert_seeded_v010_state_folder(home: &Path) {
    let summary = assert_pre_start_files(home, ENV_V010, &V010_JSON_FILES, false);
    assert_eq!(summary.schema_versions, V010_SCHEMA_VERSIONS);
    assert_eq!(summary.event_rows.len(), 1);
    assert_pre_start_event(&summary, LEGACY_DISPLAY_NAME_EVENT, DISPLAY_NAME_V010);
    assert_eq!(summary.read_model_rows.len(), 1);
    assert_pre_start_read_model(
        &summary,
        ENV_SETTING_KIND,
        DISPLAY_NAME_KEY,
        DISPLAY_NAME_V010,
    );
    assert_loaded_v010_store(home);
}

#[gpui::test]
fn main_98e89cee_app_shows_project_thread_messages_and_keeps_drafts_across_two_starts(
    cx: &mut TestAppContext,
) {
    let home = TempHome::new(FIXTURE_98E89CEE);
    seed_fixture(home.path(), FIXTURE_98E89CEE, true);
    assert_seeded_98e89cee_state_folder(home.path());

    let mut first = LiveSession::start(cx, home.path());
    first.wait_live_catalog_and_environment();
    assert_eq!(first.environment_id, ENV_98E89CEE);
    assert_eq!(first.server_display_name(), Some(DISPLAY_NAME_98E89CEE));
    let home_draft_first = wait_home_draft_opened(&mut first);
    assert_ne!(home_draft_first, DRAFT_ID_98E89CEE);
    assert_98e89cee_sidebar_visible(&mut first);
    first.assert_no_rejected_or_write_notices();
    first.assert_no_error_dialog();
    first.flush_state_writes(home.path(), Some(EXPECTED_DRAFTS_AFTER_HOME_OPEN));
    assert_loaded_98e89cee_store(home.path(), false);
    first.shutdown();
    let snapshot_first = DiskSnapshot::capture(home.path());
    assert!(
        !snapshot_first.sensitive_values.is_empty(),
        "expected sensitive values in 98e89cee fixture"
    );

    let mut second = LiveSession::start(cx, home.path());
    second.wait_live_catalog_and_environment();
    assert_eq!(second.environment_id, ENV_98E89CEE);
    assert_eq!(second.server_display_name(), Some(DISPLAY_NAME_98E89CEE));
    let home_draft_second = wait_home_draft_opened(&mut second);
    assert_eq!(home_draft_second, home_draft_first);
    assert_98e89cee_sidebar_visible(&mut second);
    second.assert_no_rejected_or_write_notices();
    second.assert_no_error_dialog();
    second.flush_state_writes(home.path(), Some(EXPECTED_DRAFTS_AFTER_HOME_OPEN));
    second.shutdown();
    let snapshot_second = DiskSnapshot::capture(home.path());
    assert_snapshots_equal(&snapshot_first, &snapshot_second);

    verify_98e89cee_open_draft_and_thread(cx, home.path());
}

fn wait_welcome_gate_shown(session: &mut LiveSession) {
    session.wait_until("welcome gate shown on empty workspace", |s| {
        composer::with_main_view(&mut s.visual, s.window, |view, _window, _cx| {
            matches!(view.welcome_gate_output(), WelcomeOutput::Gate(_))
        })
    });
}

fn verify_v010_open_draft_and_preferences(cx: &mut TestAppContext, home: &Path) {
    let mut session = LiveSession::start(cx, home);
    session.wait_live_catalog_and_environment();
    assert_eq!(session.environment_id, ENV_V010);
    assert_eq!(session.server_display_name(), Some(DISPLAY_NAME_V010));
    wait_welcome_gate_shown(&mut session);
    composer::with_main_view(&mut session.visual, session.window, |view, _window, cx| {
        assert_eq!(
            cx.try_global::<DevicePreferences>(),
            Some(&expected_prefs_v010())
        );
        view.welcome_start_without_agent(cx);
    });
    session.open_route_and_draw(Route::Draft {
        draft_id: DRAFT_ID_V010.to_string(),
    });
    assert_eq!(
        composer::composer_text(&mut session.visual, session.window).as_deref(),
        Some(DRAFT_TEXT_V010)
    );
    session.assert_no_rejected_or_write_notices();
    session.assert_no_error_dialog();
    session.shutdown();
}

#[gpui::test]
fn v0_1_0_app_connects_and_keeps_drafts_and_preferences_across_two_starts(cx: &mut TestAppContext) {
    let home = TempHome::new(FIXTURE_V010);
    seed_fixture(home.path(), FIXTURE_V010, false);
    assert_seeded_v010_state_folder(home.path());

    let mut first = LiveSession::start(cx, home.path());
    first.wait_live_catalog_and_environment();
    assert_eq!(first.environment_id, ENV_V010);
    assert_eq!(first.server_display_name(), Some(DISPLAY_NAME_V010));
    wait_welcome_gate_shown(&mut first);
    first.assert_no_rejected_or_write_notices();
    first.assert_no_error_dialog();
    first.flush_state_writes(home.path(), None);
    assert_loaded_v010_store(home.path());
    first.shutdown();
    let snapshot_first = DiskSnapshot::capture(home.path());
    assert!(snapshot_first.sensitive_values.is_empty());

    let mut second = LiveSession::start(cx, home.path());
    second.wait_live_catalog_and_environment();
    assert_eq!(second.environment_id, ENV_V010);
    assert_eq!(second.server_display_name(), Some(DISPLAY_NAME_V010));
    wait_welcome_gate_shown(&mut second);
    second.assert_no_rejected_or_write_notices();
    second.assert_no_error_dialog();
    second.flush_state_writes(home.path(), None);
    assert_loaded_v010_store(home.path());
    second.shutdown();
    let snapshot_second = DiskSnapshot::capture(home.path());
    assert_snapshots_equal(&snapshot_first, &snapshot_second);

    verify_v010_open_draft_and_preferences(cx, home.path());
}
