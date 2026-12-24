mod support;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::{AnyWindowHandle, FocusHandle, Modifiers, TestAppContext, VisualTestContext};
use jiff::Timestamp;
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadRow};
use raktar_app::chooser_texts;
use raktar_app::draft_rows_view::draft_row_id;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::local_state::{Draft, SavedThreadTexts, ThreadTextEntry};
use raktar_app::local_time::PresentTime;
use raktar_app::main_window::{install_quit_observer, open_main_window};
use raktar_app::route_view::Route;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::sidebar_discard_host::{
    SIDEBAR_DISCARD_UNDO_ID, draft_discard_id, thread_discard_id, thread_draft_mark_id,
};
use raktar_app::sidebar_discard_texts::{
    DISCARD_DRAFT_LABEL, DISCARD_THREAD_TEXT_LABEL, THREAD_DRAFT_MARK, UNDO_CONFLICT_NOTICE_ONE,
};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::system_clock::AppClock;
use raktar_app::thread_list_view::{SIDEBAR_NEW_THREAD_ID, thread_row_id};
use raktar_client::CatalogPhase;
use serde_json::{Value, json};
use support::composer::{
    ENVIRONMENT_ID, OTHER_THREAD_ID, PROJECT_ID, RecordingSendCall, THREAD_ID, TempDir,
    composer_text, install_runtime, thread_data, thread_route, wait_send_calls, with_main_view,
};

const BASE_UNIX_SEC: i64 = 1_798_126_320;
const DRAW_PASSES: usize = 3;
const ENV_TWO_ID: &str = "env-2";
const DRAFT_ONE: &str = "d1";
const DRAFT_TWO: &str = "d2";
const DRAFT_RESTART: &str = "d-restart";
const THREAD_LOW: &str = "t-a";
const THREAD_HIGH: &str = "t-b";
const PROJECT_TITLE: &str = "Harbor Notes";
const FIRST_TEXT: &str = "First draft text";
const SECOND_TEXT: &str = "Second draft text";
const OPEN_TEXT: &str = "Open draft body";
const NEW_TEXT: &str = "New empty draft text";
const UNSENT_TEXT: &str = "Unsent thread text";
const REPLACE_TEXT: &str = "Replacement reply";
const OTHER_UNSENT: &str = "Other thread unsent";
const SEND_TEXT: &str = "Fresh sent reply";
const LOCAL_PROVIDER: &str = "local";
const MODEL_ONE: &str = "m1";
const MODEL_TWO: &str = "m2";
const MODEL_TWO_LABEL: &str = "Local agent: Second";
const MODE_ACCEPT_EDITS: &str = "accept_edits";
const MODE_ACCEPT_LABEL: &str = "Accept edits";
const MODE_ROW_ACCEPT: &str = "permission-mode-row-1";
const LOCAL_MODES: [&str; 3] = ["ask_first", "accept_edits", "unrestricted"];
const EXTEND_SECS: u64 = 3;
const UNDO_SECS: u64 = 5;
const RESTART_SECS: i64 = 1;
const D1_MS: i64 = 2_000;
const D2_MS: i64 = 1_000;

fn set_clock(visual: &mut VisualTestContext, seconds: i64) {
    visual.update(|_, cx| cx.set_global(AppClock(PresentTime::from_unix_seconds(seconds))));
}

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
}

fn tick_clock(visual: &mut VisualTestContext, next_sec: i64, step_secs: u64) {
    set_clock(visual, next_sec);
    visual
        .executor()
        .advance_clock(Duration::from_secs(step_secs));
    visual.run_until_parked();
    draw_settled(visual);
}

fn draft_item(id: &str, created_at_ms: i64, text: &str) -> Draft {
    Draft {
        draft_id: id.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms,
        text: text.to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn draft_with_choices(id: &str, created_at_ms: i64, text: &str) -> Draft {
    let mut draft = draft_item(id, created_at_ms, text);
    draft.configured_provider = Some(LOCAL_PROVIDER.to_string());
    draft.model = Some(MODEL_TWO.to_string());
    draft.permission_mode = Some(MODE_ACCEPT_EDITS.to_string());
    draft
}

fn thread_texts_for(entries: &[(&str, &str)]) -> SavedThreadTexts {
    let threads = entries
        .iter()
        .map(|(id, text)| {
            let entry = ThreadTextEntry {
                text: (*text).to_string(),
                message_id: None,
                notice_offered: false,
                sent_this_run: false,
            };
            ((*id).to_string(), vec![entry])
        })
        .collect();
    SavedThreadTexts {
        environments: BTreeMap::from([(ENVIRONMENT_ID.to_string(), threads)]),
    }
}

fn local_environment() -> EnvironmentViewData {
    let record = json!({
        "provider_id": LOCAL_PROVIDER,
        "status": "ready",
        "found": true,
        "version": null,
        "sign_in_status": "unknown",
        "message": null,
        "checked_at": "2027-01-01T00:00:00Z",
        "models": [
            {"id": MODEL_ONE, "name": "First", "default_flag": false},
            {"id": MODEL_TWO, "name": "Second", "default_flag": false}
        ],
        "permission_modes": LOCAL_MODES
    });
    let settings = LocalAgentSettings {
        provider_id: LOCAL_PROVIDER.to_string(),
        enabled: true,
        display_name: Some("Local agent".to_string()),
        executable: String::new(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    };
    let parts = EnvironmentParts {
        environment_profile: Arc::new(json!({})),
        server_settings: Arc::new(json!({})),
        keyboard_bindings: Arc::new(Default::default()),
        provider_records: Arc::new(Value::Array(vec![record])),
        local_agent_settings: Arc::new(vec![settings]),
        startup_report: Arc::new(None),
    };
    EnvironmentViewData::Live(Arc::new(parts))
}

fn thread_row(id: &str, title: &str, unix_sec: i64) -> ThreadRow {
    let stamp = Timestamp::from_second(unix_sec).ok();
    ThreadRow {
        thread_id: id.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: title.to_string(),
        created_at: stamp,
        updated_at: stamp,
        ..Default::default()
    }
}

fn catalog_with(threads: Vec<ThreadRow>) -> CatalogData {
    let project = ProjectRow {
        project_id: PROJECT_ID.to_string(),
        title: PROJECT_TITLE.to_string(),
        workspace_root: String::new(),
        updated_at: Timestamp::from_second(BASE_UNIX_SEC).ok(),
    };
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![project].into(),
        threads: threads.into(),
    }
}

fn two_threads_catalog() -> CatalogData {
    catalog_with(vec![
        thread_row(THREAD_ID, "Alpha", BASE_UNIX_SEC + 1),
        thread_row(OTHER_THREAD_ID, "Beta", BASE_UNIX_SEC),
    ])
}

fn open_window_at(
    cx: &mut TestAppContext,
    dir: &TempDir,
    now_sec: i64,
    with_env: bool,
) -> (AnyWindowHandle, VisualTestContext) {
    install_runtime(cx, FileStateStore::new(dir.path()));
    cx.update(|app| {
        app.set_global(AppClock(PresentTime::from_unix_seconds(now_sec)));
        install_quit_observer(app);
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_shell_event(
            support::connected_snapshot(ENVIRONMENT_ID),
            Duration::ZERO,
            cx,
        );
        if with_env {
            let env = ShellEvent::Environment(local_environment());
            view.apply_shell_event(env, Duration::ZERO, cx);
        }
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::activate(&mut visual);
    draw_settled(&mut visual);
    (window, visual)
}

fn open_discard_window(
    cx: &mut TestAppContext,
    name: &str,
    drafts: Vec<Draft>,
    texts: SavedThreadTexts,
    with_env: bool,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
    if !drafts.is_empty() {
        let map: BTreeMap<_, _> = drafts
            .into_iter()
            .map(|d| (d.draft_id.clone(), d))
            .collect();
        store.save_drafts(&map).expect("save drafts");
    }
    if !texts.environments.is_empty() {
        store.save_thread_texts(&texts).expect("save thread texts");
    }
    let (window, visual) = open_window_at(cx, &dir, BASE_UNIX_SEC, with_env);
    (dir, window, visual)
}

fn apply_catalog(visual: &mut VisualTestContext, window: AnyWindowHandle, catalog: CatalogData) {
    with_main_view(visual, window, |view, _, cx| {
        view.apply_catalog_data(catalog, cx)
    });
    draw_settled(visual);
}

fn open_thread_view(visual: &mut VisualTestContext, window: AnyWindowHandle, thread_id: &str) {
    let proj = json!({"runs": [], "items": []});
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(thread_route(thread_id), window, cx);
        view.apply_thread_data(Some(thread_data(thread_id, proj)), cx);
    });
    draw_settled(visual);
}

fn route(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Route {
    with_main_view(visual, window, |view, _, _| view.route().clone())
}

fn timer_active(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main_view(visual, window, |view, _, _| {
        view.discard_undo_timer_active()
    })
}

fn undo_count(visual: &mut VisualTestContext, window: AnyWindowHandle) -> usize {
    with_main_view(visual, window, |view, _, _| view.discard_undo_count())
}

fn click_id(visual: &mut VisualTestContext, selector: &str) {
    let bounds = support::bounds_of(visual, selector).expect(selector);
    visual.simulate_click(bounds.center(), Modifiers::none());
    visual.run_until_parked();
    draw_settled(visual);
}

fn hover_id(visual: &mut VisualTestContext, selector: &str) {
    let bounds = support::bounds_of(visual, selector).expect(selector);
    visual.simulate_mouse_move(bounds.center(), None, Modifiers::none());
    draw_settled(visual);
}

fn discard_draft_row(visual: &mut VisualTestContext, draft_id: &str) {
    hover_id(visual, &draft_row_id(draft_id));
    click_id(visual, &draft_discard_id(draft_id));
}

fn discard_thread_row(visual: &mut VisualTestContext, thread_id: &str) {
    hover_id(visual, &thread_row_id(thread_id));
    click_id(visual, &thread_discard_id(thread_id));
}

fn focus_handle(visual: &mut VisualTestContext, window: AnyWindowHandle, handle: &FocusHandle) {
    with_main_view(visual, window, |_, window, cx| window.focus(handle, cx));
    draw_settled(visual);
}

fn type_in_composer(visual: &mut VisualTestContext, window: AnyWindowHandle, text: &str) {
    with_main_view(visual, window, |view, window, cx| {
        let composer = view.composer_view().expect("composer view");
        let handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
        window.focus(&handle, cx);
    });
    draw_settled(visual);
    visual.simulate_input(text);
    draw_settled(visual);
}

fn assert_undo_state(v: &mut VisualTestContext, w: AnyWindowHandle, active: bool, count: usize) {
    assert_eq!(timer_active(v, w), active);
    assert_eq!(undo_count(v, w), count);
    assert_eq!(v.debug_bounds(SIDEBAR_DISCARD_UNDO_ID).is_some(), active);
}

fn a11y_nodes(tree: &str) -> Vec<Value> {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree");
    root.get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|nodes| nodes.values().cloned())
        .collect()
}

fn has_aria_label(tree: &str, expected: &str) -> bool {
    a11y_nodes(tree).iter().any(|n| {
        n.get("aria")
            .and_then(|a| a.get("label"))
            .and_then(Value::as_str)
            == Some(expected)
    })
}

fn has_aria_pair(tree: &str, first: &str, second: &str) -> bool {
    a11y_nodes(tree).iter().any(|n| {
        n.get("aria")
            .and_then(|a| a.get("label"))
            .and_then(Value::as_str)
            .is_some_and(|label| label.contains(first) && label.contains(second))
    })
}

fn has_dialog_role(tree: &str) -> bool {
    a11y_nodes(tree).iter().any(|n| {
        n.get("aria")
            .and_then(|aria| aria.get("role"))
            .and_then(Value::as_str)
            .is_some_and(|r| r.eq_ignore_ascii_case("dialog"))
    })
}

fn open_mode_list(visual: &mut VisualTestContext) {
    if visual
        .debug_bounds(chooser_texts::MODE_CONTROL_ID)
        .is_some()
    {
        click_id(visual, chooser_texts::MODE_CONTROL_ID);
    } else {
        click_id(visual, chooser_texts::CHOOSER_CONTROL_ID);
        click_id(visual, chooser_texts::CHOOSER_MODE_CONTROL_ID);
    }
}

fn check_two_discards_and_expiry(v: &mut VisualTestContext, w: AnyWindowHandle) {
    open_thread_view(v, w, THREAD_ID);
    discard_draft_row(v, DRAFT_ONE);
    tick_clock(v, BASE_UNIX_SEC + EXTEND_SECS as i64, EXTEND_SECS);
    discard_draft_row(v, DRAFT_TWO);
    tick_clock(v, BASE_UNIX_SEC + (EXTEND_SECS * 2) as i64, EXTEND_SECS);
    assert_undo_state(v, w, true, 2);
    click_id(v, SIDEBAR_DISCARD_UNDO_ID);
    assert!(support::bounds_of(v, &draft_row_id(DRAFT_ONE)).is_some());
    assert!(support::bounds_of(v, &draft_row_id(DRAFT_TWO)).is_some());
    let tree = support::a11y_tree(v);
    assert!(tree.contains(FIRST_TEXT) && tree.contains(SECOND_TEXT));
    assert_undo_state(v, w, false, 0);

    discard_draft_row(v, DRAFT_ONE);
    let end_sec = BASE_UNIX_SEC + (EXTEND_SECS * 2) as i64 + UNDO_SECS as i64;
    tick_clock(v, end_sec, UNDO_SECS);
    assert_undo_state(v, w, false, 0);
    assert!(support::bounds_of(v, &draft_row_id(DRAFT_ONE)).is_none());
}

// 09 B70, B71, A36: mouse discard, undo with choices, extended 5s timer and expiry.
#[gpui::test]
fn a36_mouse_discard_non_open_draft_undo_two_discards_and_five_second_expiry(
    cx: &mut TestAppContext,
) {
    let drafts = vec![
        draft_with_choices(DRAFT_ONE, D1_MS, FIRST_TEXT),
        draft_item(DRAFT_TWO, D2_MS, SECOND_TEXT),
    ];
    let (_, w, mut v) =
        open_discard_window(cx, "a36-mouse", drafts, SavedThreadTexts::default(), true);
    apply_catalog(
        &mut v,
        w,
        catalog_with(vec![thread_row(THREAD_ID, "Alpha", BASE_UNIX_SEC)]),
    );
    open_thread_view(&mut v, w, THREAD_ID);
    assert!(!timer_active(&mut v, w));
    hover_id(&mut v, &draft_row_id(DRAFT_ONE));
    let discard_id = draft_discard_id(DRAFT_ONE);
    assert!(support::bounds_of(&mut v, &discard_id).is_some());
    assert!(has_aria_label(
        &support::a11y_tree(&mut v),
        DISCARD_DRAFT_LABEL
    ));
    click_id(&mut v, &discard_id);
    assert!(support::bounds_of(&mut v, &draft_row_id(DRAFT_ONE)).is_none());
    assert!(!has_dialog_role(&support::a11y_tree(&mut v)));
    assert!(with_main_view(&mut v, w, |view, _, cx| view
        .notice_texts(cx)
        .is_empty()));
    assert_eq!(route(&mut v, w), thread_route(THREAD_ID));
    assert_undo_state(&mut v, w, true, 1);

    click_id(&mut v, SIDEBAR_DISCARD_UNDO_ID);
    assert!(support::bounds_of(&mut v, &draft_row_id(DRAFT_ONE)).is_some());
    assert_undo_state(&mut v, w, false, 0);
    click_id(&mut v, &draft_row_id(DRAFT_ONE));
    assert_eq!(composer_text(&mut v, w).as_deref(), Some(FIRST_TEXT));
    let tree = support::a11y_tree(&mut v);
    assert!(tree.contains(MODEL_TWO_LABEL) && tree.contains(MODE_ACCEPT_LABEL));
    check_two_discards_and_expiry(&mut v, w);
}

// 09 B70, A36 and 08 B38: discarding the open draft opens home and replaces history.
#[gpui::test]
fn a36_mouse_discard_open_draft_opens_home_and_replaces_history(cx: &mut TestAppContext) {
    let drafts = vec![draft_item(DRAFT_ONE, D1_MS, OPEN_TEXT)];
    let (_, w, mut v) =
        open_discard_window(cx, "a36-open", drafts, SavedThreadTexts::default(), false);
    apply_catalog(
        &mut v,
        w,
        catalog_with(vec![thread_row(THREAD_ID, "Alpha", BASE_UNIX_SEC)]),
    );
    click_id(&mut v, &draft_row_id(DRAFT_ONE));
    let history_len = with_main_view(&mut v, w, |view, _, _| view.route_history().entries().len());
    discard_draft_row(&mut v, DRAFT_ONE);
    let next_len = with_main_view(&mut v, w, |view, _, _| view.route_history().entries().len());
    assert_eq!(next_len, history_len);
    let Route::Draft { draft_id } = route(&mut v, w) else {
        panic!("expected a new empty draft route");
    };
    assert_ne!(draft_id, DRAFT_ONE);
    assert_eq!(composer_text(&mut v, w).as_deref(), Some(""));
}

// 09 B71, B72, A36 and 14 B166: thread draft mark, discard, and undo conflict notice.
#[gpui::test]
fn a36_thread_draft_mark_discard_and_undo_conflict_notice(cx: &mut TestAppContext) {
    let (_, w, mut v) = open_discard_window(
        cx,
        "a36-mark",
        Vec::new(),
        SavedThreadTexts::default(),
        false,
    );
    apply_catalog(&mut v, w, two_threads_catalog());
    open_thread_view(&mut v, w, THREAD_ID);
    type_in_composer(&mut v, w, UNSENT_TEXT);
    assert!(support::bounds_of(&mut v, &thread_draft_mark_id(THREAD_ID)).is_none());
    open_thread_view(&mut v, w, OTHER_THREAD_ID);
    assert!(support::bounds_of(&mut v, &thread_draft_mark_id(THREAD_ID)).is_some());
    assert!(has_aria_pair(
        &support::a11y_tree(&mut v),
        "Alpha",
        THREAD_DRAFT_MARK
    ));
    hover_id(&mut v, &thread_row_id(THREAD_ID));
    let discard_id = thread_discard_id(THREAD_ID);
    assert!(support::bounds_of(&mut v, &discard_id).is_some());
    assert!(has_aria_label(
        &support::a11y_tree(&mut v),
        DISCARD_THREAD_TEXT_LABEL
    ));
    click_id(&mut v, &discard_id);
    assert!(support::bounds_of(&mut v, &thread_draft_mark_id(THREAD_ID)).is_none());
    assert_eq!(route(&mut v, w), thread_route(OTHER_THREAD_ID));
    assert_undo_state(&mut v, w, true, 1);

    open_thread_view(&mut v, w, THREAD_ID);
    type_in_composer(&mut v, w, REPLACE_TEXT);
    click_id(&mut v, SIDEBAR_DISCARD_UNDO_ID);
    assert_eq!(composer_text(&mut v, w).as_deref(), Some(REPLACE_TEXT));
    let notices = with_main_view(&mut v, w, |view, _, cx| view.notice_texts(cx));
    assert!(notices.contains(&UNDO_CONFLICT_NOTICE_ONE.to_string()));
}

fn press_on_handle(
    v: &mut VisualTestContext,
    w: AnyWindowHandle,
    h: &FocusHandle,
    key: &'static str,
) {
    focus_handle(v, w, h);
    support::press(v, key);
    draw_settled(v);
}

// 09 B70, B71, B72, A36: keyboard discard and undo work without opening the row.
#[gpui::test]
fn a36_keyboard_discard_and_undo_do_not_open_row_with_enter_or_space(cx: &mut TestAppContext) {
    let drafts = vec![draft_item(DRAFT_ONE, D1_MS, FIRST_TEXT)];
    let texts = thread_texts_for(&[(THREAD_ID, UNSENT_TEXT)]);
    let (_, w, mut v) = open_discard_window(cx, "a36-kbd", drafts, texts, false);
    apply_catalog(&mut v, w, two_threads_catalog());
    open_thread_view(&mut v, w, OTHER_THREAD_ID);

    let d_row = with_main_view(&mut v, w, |view, _, _| {
        view.draft_row_focus_handle(DRAFT_ONE).unwrap()
    });
    focus_handle(&mut v, w, &d_row);
    assert!(support::bounds_of(&mut v, &draft_discard_id(DRAFT_ONE)).is_some());
    let d_btn = with_main_view(&mut v, w, |view, _, _| {
        view.draft_discard_focus_handle(DRAFT_ONE).unwrap()
    });
    press_on_handle(&mut v, w, &d_btn, "enter");
    assert!(support::bounds_of(&mut v, &draft_row_id(DRAFT_ONE)).is_none());
    assert_eq!(route(&mut v, w), thread_route(OTHER_THREAD_ID));
    assert_undo_state(&mut v, w, true, 1);

    let undo = with_main_view(&mut v, w, |view, _, _| {
        view.discard_undo_focus_handle().clone()
    });
    press_on_handle(&mut v, w, &undo, "space");
    assert!(support::bounds_of(&mut v, &draft_row_id(DRAFT_ONE)).is_some());
    assert_eq!(route(&mut v, w), thread_route(OTHER_THREAD_ID));
    assert_undo_state(&mut v, w, false, 0);

    let t_row = with_main_view(&mut v, w, |view, _, _| {
        view.thread_row_focus_handle(THREAD_ID).unwrap()
    });
    focus_handle(&mut v, w, &t_row);
    assert!(support::bounds_of(&mut v, &thread_discard_id(THREAD_ID)).is_some());
    let t_btn = with_main_view(&mut v, w, |view, _, _| {
        view.thread_discard_focus_handle(THREAD_ID).unwrap()
    });
    press_on_handle(&mut v, w, &t_btn, "space");
    assert!(support::bounds_of(&mut v, &thread_draft_mark_id(THREAD_ID)).is_none());
    assert_eq!(route(&mut v, w), thread_route(OTHER_THREAD_ID));
    assert_undo_state(&mut v, w, true, 1);
}

fn check_tie_order(visual: &mut VisualTestContext) {
    let low_y = support::bounds_of(visual, &thread_row_id(THREAD_LOW))
        .expect("low bounds")
        .origin
        .y;
    let high_y = support::bounds_of(visual, &thread_row_id(THREAD_HIGH))
        .expect("high bounds")
        .origin
        .y;
    assert!(low_y < high_y, "expected {THREAD_LOW} before {THREAD_HIGH}");
}

fn discard_open_and_undo_with_new_text(
    v: &mut VisualTestContext,
    w: AnyWindowHandle,
    first_id: &str,
) {
    type_in_composer(v, w, OPEN_TEXT);
    open_thread_view(v, w, THREAD_HIGH);
    click_id(v, &draft_row_id(first_id));
    discard_draft_row(v, first_id);
    let Route::Draft {
        draft_id: second_id,
    } = route(v, w)
    else {
        panic!("expected a new empty draft route");
    };
    assert_ne!(second_id, first_id);
    assert_eq!(composer_text(v, w).as_deref(), Some(""));
    type_in_composer(v, w, NEW_TEXT);
    click_id(v, SIDEBAR_DISCARD_UNDO_ID);
    assert!(support::bounds_of(v, &draft_row_id(first_id)).is_some());
    assert!(support::a11y_tree(v).contains(OPEN_TEXT));
    assert_eq!(
        route(v, w),
        Route::Draft {
            draft_id: second_id
        }
    );
    assert_eq!(composer_text(v, w).as_deref(), Some(NEW_TEXT));
    click_id(v, &draft_row_id(first_id));
    assert_eq!(composer_text(v, w).as_deref(), Some(OPEN_TEXT));
    assert!(support::a11y_tree(v).contains(MODE_ACCEPT_LABEL));
}

// 09 B3, B17, B36, B71, A39: empty draft mode reuse, discard open, undo, and tie order.
#[gpui::test]
fn a39_empty_draft_mode_reuse_discard_open_type_new_and_undo_plus_tie_order(
    cx: &mut TestAppContext,
) {
    let (_, w, mut v) =
        open_discard_window(cx, "a39-tie", Vec::new(), SavedThreadTexts::default(), true);
    let tie = catalog_with(vec![
        thread_row(THREAD_HIGH, "Tie beta", BASE_UNIX_SEC),
        thread_row(THREAD_LOW, "Tie alpha", BASE_UNIX_SEC),
    ]);
    apply_catalog(&mut v, w, tie);
    check_tie_order(&mut v);
    let Route::Draft { draft_id: first_id } = route(&mut v, w) else {
        panic!("expected initial empty draft route");
    };
    open_mode_list(&mut v);
    click_id(&mut v, MODE_ROW_ACCEPT);
    assert!(support::a11y_tree(&mut v).contains(MODE_ACCEPT_LABEL));
    open_thread_view(&mut v, w, THREAD_HIGH);
    click_id(&mut v, SIDEBAR_NEW_THREAD_ID);
    assert_eq!(
        route(&mut v, w),
        Route::Draft {
            draft_id: first_id.clone()
        }
    );
    assert!(support::a11y_tree(&mut v).contains(MODE_ACCEPT_LABEL));
    discard_open_and_undo_with_new_text(&mut v, w, &first_id);
}

fn check_send_after_discard(
    v: &mut VisualTestContext,
    w: AnyWindowHandle,
    call: &Arc<RecordingSendCall>,
) {
    open_thread_view(v, w, OTHER_THREAD_ID);
    discard_thread_row(v, THREAD_ID);
    assert_undo_state(v, w, true, 1);
    open_thread_view(v, w, THREAD_ID);
    type_in_composer(v, w, SEND_TEXT);
    support::press(v, "enter");
    let requests = wait_send_calls(v, w, call, 1);
    assert_eq!(requests[0].1.text, SEND_TEXT);
    draw_settled(v);
    assert_undo_state(v, w, false, 0);
}

fn check_remote_delete_clears_undo(v: &mut VisualTestContext, w: AnyWindowHandle) {
    open_thread_view(v, w, THREAD_ID);
    type_in_composer(v, w, UNSENT_TEXT);
    open_thread_view(v, w, OTHER_THREAD_ID);
    discard_thread_row(v, THREAD_ID);
    assert_undo_state(v, w, true, 1);
    apply_catalog(
        v,
        w,
        catalog_with(vec![thread_row(OTHER_THREAD_ID, "Beta", BASE_UNIX_SEC)]),
    );
    assert_undo_state(v, w, false, 0);
}

fn check_env_identity_change_clears_undo(v: &mut VisualTestContext, w: AnyWindowHandle) {
    with_main_view(v, w, |view, window, cx| {
        view.open_route(Route::Unknown, window, cx)
    });
    draw_settled(v);
    discard_draft_row(v, DRAFT_ONE);
    discard_thread_row(v, OTHER_THREAD_ID);
    assert_undo_state(v, w, true, 2);
    with_main_view(v, w, |view, _, cx| {
        view.apply_shell_event(support::connected_snapshot(ENV_TWO_ID), Duration::ZERO, cx);
    });
    draw_settled(v);
    assert_undo_state(v, w, false, 0);
    with_main_view(v, w, |view, _, cx| {
        view.apply_shell_event(
            support::connected_snapshot(ENVIRONMENT_ID),
            Duration::ZERO,
            cx,
        );
    });
    draw_settled(v);
    assert!(support::bounds_of(v, &draft_row_id(DRAFT_ONE)).is_none());
    assert!(support::bounds_of(v, &thread_draft_mark_id(OTHER_THREAD_ID)).is_none());
}

fn check_restart_within_five_seconds(cx: &mut TestAppContext) {
    let drafts = vec![draft_item(DRAFT_RESTART, D1_MS, FIRST_TEXT)];
    let (dir, w, mut v) = open_discard_window(
        cx,
        "rule9-restart",
        drafts,
        SavedThreadTexts::default(),
        false,
    );
    apply_catalog(
        &mut v,
        w,
        catalog_with(vec![thread_row(OTHER_THREAD_ID, "Beta", BASE_UNIX_SEC)]),
    );
    open_thread_view(&mut v, w, OTHER_THREAD_ID);
    discard_draft_row(&mut v, DRAFT_RESTART);
    assert_undo_state(&mut v, w, true, 1);
    drop(v);
    cx.update(|app| app.shutdown());

    let (reopened, mut v2) = open_window_at(cx, &dir, BASE_UNIX_SEC + RESTART_SECS, false);
    apply_catalog(
        &mut v2,
        reopened,
        catalog_with(vec![thread_row(OTHER_THREAD_ID, "Beta", BASE_UNIX_SEC)]),
    );
    assert!(support::bounds_of(&mut v2, &draft_row_id(DRAFT_RESTART)).is_none());
    assert_undo_state(&mut v2, reopened, false, 0);
    drop(v2);
    cx.update(|app| app.shutdown());
}

// 09 B71 and 14 B161: send, remote delete, env identity change, and restart clear undo.
#[gpui::test]
fn rule9_events_send_after_discard_remote_delete_and_env_identity_change(cx: &mut TestAppContext) {
    let drafts = vec![draft_item(DRAFT_ONE, D1_MS, FIRST_TEXT)];
    let texts = thread_texts_for(&[(THREAD_ID, UNSENT_TEXT), (OTHER_THREAD_ID, OTHER_UNSENT)]);
    let (dir, w, mut v) = open_discard_window(cx, "rule9-events", drafts, texts, false);
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut v, w, |view, _, _| view.set_send_call(call.clone()));
    apply_catalog(&mut v, w, two_threads_catalog());
    check_send_after_discard(&mut v, w, &call);
    check_remote_delete_clears_undo(&mut v, w);
    check_env_identity_change_clears_undo(&mut v, w);
    drop(v);
    cx.update(|app| app.shutdown());
    check_restart_within_five_seconds(cx);
}
