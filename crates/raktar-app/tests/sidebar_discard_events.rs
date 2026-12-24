mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AnyWindowHandle, FocusHandle, Modifiers, TestAppContext, VisualTestContext};
use jiff::Timestamp;
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadRow};
use raktar_app::chooser_texts;
use raktar_app::composer_host::CreateThreadCall;
use raktar_app::draft_rows_view::draft_row_id;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::local_state::{Draft, SavedThreadTexts, ThreadTextEntry};
use raktar_app::local_time::PresentTime;
use raktar_app::main_window::{install_quit_observer, open_main_window};
use raktar_app::notices::NoticeKind;
use raktar_app::permission_mode_view::SetPermissionModeCall;
use raktar_app::route_view::{Route, ThreadData};
use raktar_app::shell_runner::ShellEvent;
use raktar_app::sidebar_discard_host::{
    SIDEBAR_DISCARD_UNDO_ID, draft_discard_id, thread_discard_id, thread_draft_mark_id,
};
use raktar_app::sidebar_discard_texts::{THREAD_DRAFT_MARK, UNDO_CONFLICT_NOTICE_ONE};
use raktar_app::sidebar_view::SIDEBAR_SETTINGS_ID;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::system_clock::AppClock;
use raktar_app::thread_list_view::thread_row_id;
use raktar_client::{
    CatalogPhase, ClientError, CreateThreadInput, PermissionMode, SetThreadPermissionModeInput,
    ThreadPhase,
};
use raktar_wire::{ErrorPayload, ErrorTag};
use serde_json::{Value, json};
use support::composer::{
    ENVIRONMENT_ID, OTHER_THREAD_ID, PROJECT_ID, RecordingSendCall, THREAD_ID, TempDir,
    composer_text, composer_undo_depth, install_runtime, reconnecting_snapshot, set_composer_text,
    thread_data, thread_route, wait_for, wait_send_calls, with_main_view,
};

const BASE_UNIX_SEC: i64 = 1_798_126_320;
const RESTART_SECS: i64 = 1;
const DRAW_PASSES: usize = 3;
const DRAFT_ONE: &str = "d1";
const D1_MS: i64 = 2_000;
const PROJECT_TITLE: &str = "Harbor Notes";
const ALPHA_TITLE: &str = "Alpha";
const BETA_TITLE: &str = "Beta";
const LOCAL_PROVIDER: &str = "local";
const MODEL_ONE: &str = "m1";
const MODEL_TWO: &str = "m2";
const MODE_ASK_FIRST: &str = "ask_first";
const MODE_ACCEPT_EDITS: &str = "accept_edits";
const MODE_ROW_ACCEPT: &str = "permission-mode-row-1";
const LOCAL_MODES: [&str; 3] = ["ask_first", "accept_edits", "unrestricted"];
const FIRST_TEXT: &str = "First draft text";
const OPEN_TEXT: &str = "Open draft body";
const EXTRA_TEXT: &str = " extra";
const UNSENT_TEXT: &str = "Unsent thread text";
const OTHER_UNSENT: &str = "Other thread unsent";
const COPY_MSG_ID: &str = "m-copy";
const COPY_TEXT: &str = "Saved send copy";
const FIRST_SEND_TEXT: &str = "first";
const SECOND_SEND_TEXT: &str = "second";
const REPLACE_TEXT: &str = "Replacement reply";
const OLD_MARK_LABEL: &str = "Unsent draft";
const REFUSED_MESSAGE: &str = "mode change refused";

#[derive(Default)]
struct RecordingModeCall(Mutex<Vec<(String, SetThreadPermissionModeInput)>>);
impl SetPermissionModeCall for RecordingModeCall {
    fn start_set_permission_mode(&self, id: String, input: SetThreadPermissionModeInput) {
        self.0.lock().expect("calls lock").push((id, input));
    }
}

#[derive(Default)]
struct RecordingCreateCall(Mutex<Vec<(String, CreateThreadInput)>>);
impl CreateThreadCall for RecordingCreateCall {
    fn start_create_thread(&self, id: String, input: CreateThreadInput) {
        self.0.lock().expect("requests lock").push((id, input));
    }
}

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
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
    Draft {
        configured_provider: Some(LOCAL_PROVIDER.to_string()),
        model: Some(MODEL_TWO.to_string()),
        permission_mode: Some(MODE_ACCEPT_EDITS.to_string()),
        ..draft_item(id, created_at_ms, text)
    }
}

fn text_entry(text: &str, message_id: Option<&str>) -> ThreadTextEntry {
    ThreadTextEntry {
        text: text.to_string(),
        message_id: message_id.map(str::to_string),
        notice_offered: false,
        sent_this_run: false,
    }
}

fn saved_texts(entries: Vec<(&str, Vec<ThreadTextEntry>)>) -> SavedThreadTexts {
    let threads = entries
        .into_iter()
        .map(|(id, list)| (id.into(), list))
        .collect();
    SavedThreadTexts {
        environments: BTreeMap::from([(ENVIRONMENT_ID.into(), threads)]),
    }
}

fn thread_texts_for(entries: &[(&str, &str)]) -> SavedThreadTexts {
    saved_texts(
        entries
            .iter()
            .map(|(id, t)| (*id, vec![text_entry(t, None)]))
            .collect(),
    )
}

fn local_environment() -> EnvironmentViewData {
    let record = json!({
        "provider_id": LOCAL_PROVIDER, "status": "ready", "found": true, "version": null,
        "sign_in_status": "unknown", "message": null, "checked_at": "2027-01-01T00:00:00Z",
        "models": [{"id": MODEL_ONE, "name": "First", "default_flag": false},
                   {"id": MODEL_TWO, "name": "Second", "default_flag": false}],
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
        thread_row(THREAD_ID, ALPHA_TITLE, BASE_UNIX_SEC + 1),
        thread_row(OTHER_THREAD_ID, BETA_TITLE, BASE_UNIX_SEC),
    ])
}

fn mode_projection(mode: &str, position: u64) -> Value {
    json!({"thread": {"thread_id": THREAD_ID, "provider": LOCAL_PROVIDER, "model": MODEL_ONE, "permission_mode": mode}, "runs": [], "items": [], "position": position})
}

fn absent_thread_data(id: &str, rev: u64, phase: ThreadPhase) -> ThreadData {
    let mut data = thread_data(id, json!({}));
    data.revision = rev;
    data.phase = phase;
    data.has_projection = false;
    data.absent = true;
    data.title = None;
    data.projection = None;
    data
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
        store
            .save_drafts(
                &drafts
                    .into_iter()
                    .map(|d| (d.draft_id.clone(), d))
                    .collect(),
            )
            .expect("save drafts");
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

fn open_thread_with(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    thread_id: &str,
    projection: Value,
) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(thread_route(thread_id), window, cx);
        view.apply_thread_data(Some(thread_data(thread_id, projection)), cx);
    });
    draw_settled(visual);
}

fn open_thread_view(visual: &mut VisualTestContext, window: AnyWindowHandle, thread_id: &str) {
    open_thread_with(visual, window, thread_id, json!({"runs": [], "items": []}));
}

fn route(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Route {
    with_main_view(visual, window, |view, _, _| view.route().clone())
}

fn assert_undo_state(v: &mut VisualTestContext, w: AnyWindowHandle, active: bool, count: usize) {
    let (timer, total) = with_main_view(v, w, |view, _, _| {
        (view.discard_undo_timer_active(), view.discard_undo_count())
    });
    assert_eq!((timer, total), (active, count));
    assert_eq!(v.debug_bounds(SIDEBAR_DISCARD_UNDO_ID).is_some(), active);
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

fn focus_composer(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        let composer = view.composer_view().expect("composer view");
        let handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
        window.focus(&handle, cx);
    });
    draw_settled(visual);
}

fn type_in_composer(visual: &mut VisualTestContext, window: AnyWindowHandle, text: &str) {
    focus_composer(visual, window);
    visual.simulate_input(text);
    draw_settled(visual);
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

fn a11y_nodes(tree: &str) -> Vec<Value> {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree");
    root.get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|nodes| nodes.values().cloned())
        .collect()
}

fn node_label(node: &Value) -> Option<&str> {
    node.get("aria")
        .and_then(|aria| aria.get("label"))
        .and_then(Value::as_str)
        .or_else(|| node.get("label").and_then(Value::as_str))
        .or_else(|| node.get("name").and_then(Value::as_str))
}

fn wait_create_calls(
    v: &mut VisualTestContext,
    w: AnyWindowHandle,
    call: &Arc<RecordingCreateCall>,
    count: usize,
) {
    let wait_call = Arc::clone(call);
    let ready = wait_for(|| {
        with_main_view(v, w, |view, _, cx| view.poll_at(Duration::from_secs(1), cx));
        wait_call.0.lock().expect("requests lock").len() >= count
    });
    assert!(ready, "create thread call arrives");
}

fn apply_absent(
    v: &mut VisualTestContext,
    w: AnyWindowHandle,
    id: &str,
    rev: u64,
    phase: ThreadPhase,
) {
    with_main_view(v, w, |view, _, cx| {
        view.apply_thread_data(Some(absent_thread_data(id, rev, phase)), cx);
    });
    draw_settled(v);
}

fn assert_copy_saved(dir: &TempDir) {
    let state = FileStateStore::new(dir.path()).load_state();
    let entries = &state.thread_texts.environments[ENVIRONMENT_ID][THREAD_ID];
    assert!(
        entries
            .iter()
            .any(|e| e.message_id.as_deref() == Some(COPY_MSG_ID) && e.text == COPY_TEXT)
    );
}

// Z1: absent live thread keeps unsent text and send copy, and deleted other thread keeps undo.
#[gpui::test]
fn z1_absent_thread_data_keeps_unsent_text_and_send_copy_and_other_thread_deleted_keeps_undo(
    cx: &mut TestAppContext,
) {
    let t1 = vec![
        text_entry(UNSENT_TEXT, None),
        text_entry(COPY_TEXT, Some(COPY_MSG_ID)),
    ];
    let texts = saved_texts(vec![
        (THREAD_ID, t1),
        (OTHER_THREAD_ID, vec![text_entry(OTHER_UNSENT, None)]),
    ]);
    let (dir, w, mut v) = open_discard_window(cx, "z1-absent", Vec::new(), texts, false);
    apply_catalog(&mut v, w, two_threads_catalog());
    open_thread_view(&mut v, w, THREAD_ID);
    apply_absent(&mut v, w, THREAD_ID, 2, ThreadPhase::Live);
    let mut live = thread_data(THREAD_ID, json!({"runs": [], "items": []}));
    live.revision = 3;
    with_main_view(&mut v, w, |view, _, cx| {
        view.apply_thread_data(Some(live), cx)
    });
    draw_settled(&mut v);
    assert_eq!(composer_text(&mut v, w).as_deref(), Some(UNSENT_TEXT));
    discard_thread_row(&mut v, OTHER_THREAD_ID);
    assert_undo_state(&mut v, w, true, 1);
    apply_absent(&mut v, w, OTHER_THREAD_ID, 4, ThreadPhase::Deleted);
    assert_undo_state(&mut v, w, true, 1);
    drop(v);
    cx.update(|app| app.shutdown());
    assert_copy_saved(&dir);
}

// Z3: refused permission mode change before send keeps discard undo active.
#[gpui::test]
fn z3_refused_mode_change_before_send_keeps_discard_undo(cx: &mut TestAppContext) {
    let texts = thread_texts_for(&[(THREAD_ID, UNSENT_TEXT)]);
    let (dir, w, mut v) = open_discard_window(cx, "z3-mode-refused", Vec::new(), texts, true);
    let mode_call = Arc::new(RecordingModeCall::default());
    let send_call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut v, w, |view, _, _| {
        view.set_set_permission_mode_call(mode_call.clone());
        view.set_send_call(send_call.clone());
    });
    apply_catalog(&mut v, w, two_threads_catalog());
    open_thread_view(&mut v, w, OTHER_THREAD_ID);
    discard_thread_row(&mut v, THREAD_ID);
    assert_undo_state(&mut v, w, true, 1);

    open_thread_with(&mut v, w, THREAD_ID, mode_projection(MODE_ASK_FIRST, 1));
    open_mode_list(&mut v);
    click_id(&mut v, MODE_ROW_ACCEPT);
    type_in_composer(&mut v, w, FIRST_SEND_TEXT);
    support::press(&mut v, "enter");
    draw_settled(&mut v);
    let calls = mode_call.0.lock().expect("calls lock").clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1.permission_mode, PermissionMode::AcceptEdits);
    assert!(send_call.requests().is_empty());

    let err = ClientError::server(ErrorPayload::new(ErrorTag::Conflict, REFUSED_MESSAGE));
    let event = ShellEvent::SetThreadPermissionMode {
        command_id: calls[0].0.clone(),
        result: Err(err),
    };
    with_main_view(&mut v, w, |view, _, cx| {
        view.apply_shell_event(event, Duration::ZERO, cx)
    });
    draw_settled(&mut v);
    assert_undo_state(&mut v, w, true, 1);
    click_id(&mut v, SIDEBAR_DISCARD_UNDO_ID);
    assert_eq!(composer_text(&mut v, w).as_deref(), Some(FIRST_SEND_TEXT));
    let notices = with_main_view(&mut v, w, |view, _, cx| view.notice_texts(cx));
    assert!(notices.contains(&UNDO_CONFLICT_NOTICE_ONE.to_string()));
}

fn assert_z9_mark_a11y(tree: &str) {
    let nodes = a11y_nodes(tree);
    let has_role = |n: &Value, expected: &str| {
        n.get("aria")
            .and_then(|aria| aria.get("role"))
            .and_then(Value::as_str)
            .is_some_and(|r| r.eq_ignore_ascii_case(expected))
    };
    let has_row = nodes.iter().any(|n| {
        has_role(n, "button")
            && node_label(n)
                .is_some_and(|l| l.contains(ALPHA_TITLE) && l.contains(THREAD_DRAFT_MARK))
    });
    assert!(has_row, "expected thread row button label to include mark");
    assert!(
        !nodes.iter().any(|n| node_label(n) == Some(OLD_MARK_LABEL)),
        "unexpected old label"
    );
    let has_role_label = nodes
        .iter()
        .any(|n| has_role(n, "label") && node_label(n) == Some(THREAD_DRAFT_MARK));
    assert!(!has_role_label, "draft mark must not expose label role");
}

// Z4 and Z9: draft mark shows during save while discard stays hidden, then discard appears.
#[gpui::test]
fn z4_z9_thread_mark_shows_while_saving_discard_appears_after_save_and_mark_has_no_a11y_role(
    cx: &mut TestAppContext,
) {
    let (dir, w, mut v) = open_discard_window(
        cx,
        "z4-z9-saving",
        Vec::new(),
        SavedThreadTexts::default(),
        false,
    );
    let send_call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut v, w, |view, _, _| {
        view.set_send_call(send_call.clone());
    });
    apply_catalog(&mut v, w, two_threads_catalog());
    open_thread_view(&mut v, w, THREAD_ID);
    type_in_composer(&mut v, w, FIRST_SEND_TEXT);
    support::press(&mut v, "enter");
    type_in_composer(&mut v, w, SECOND_SEND_TEXT);
    open_thread_view(&mut v, w, OTHER_THREAD_ID);
    hover_id(&mut v, &thread_row_id(THREAD_ID));

    assert!(support::bounds_of(&mut v, &thread_draft_mark_id(THREAD_ID)).is_some());
    assert!(support::bounds_of(&mut v, &thread_discard_id(THREAD_ID)).is_none());
    assert_z9_mark_a11y(&support::a11y_tree(&mut v));

    let requests = wait_send_calls(&mut v, w, &send_call, 1);
    assert_eq!(requests[0].1.text, FIRST_SEND_TEXT);
    draw_settled(&mut v);
    assert!(support::bounds_of(&mut v, &thread_draft_mark_id(THREAD_ID)).is_some());
    assert!(support::bounds_of(&mut v, &thread_discard_id(THREAD_ID)).is_some());
}

// Z5 and Z13b: discard control hides outside hover and focus and stays hidden after mouse undo.
#[gpui::test]
fn z5_z13b_discard_control_hides_before_and_after_hover_and_focus_and_after_mouse_undo(
    cx: &mut TestAppContext,
) {
    let drafts = vec![draft_item(DRAFT_ONE, D1_MS, FIRST_TEXT)];
    let texts = thread_texts_for(&[(THREAD_ID, UNSENT_TEXT)]);
    let (_, w, mut v) = open_discard_window(cx, "z5-z13b-hide", drafts, texts, false);
    apply_catalog(&mut v, w, two_threads_catalog());
    open_thread_view(&mut v, w, OTHER_THREAD_ID);
    assert!(support::bounds_of(&mut v, &draft_discard_id(DRAFT_ONE)).is_none());
    assert!(support::bounds_of(&mut v, &thread_discard_id(THREAD_ID)).is_none());

    hover_id(&mut v, &draft_row_id(DRAFT_ONE));
    assert!(support::bounds_of(&mut v, &draft_discard_id(DRAFT_ONE)).is_some());
    hover_id(&mut v, SIDEBAR_SETTINGS_ID);
    assert!(support::bounds_of(&mut v, &draft_discard_id(DRAFT_ONE)).is_none());

    let draft_focus = with_main_view(&mut v, w, |view, _, _| {
        view.draft_row_focus_handle(DRAFT_ONE).unwrap()
    });
    focus_handle(&mut v, w, &draft_focus);
    assert!(support::bounds_of(&mut v, &draft_discard_id(DRAFT_ONE)).is_some());
    let new_focus = with_main_view(&mut v, w, |view, _, _| {
        view.new_thread_button_focus().clone()
    });
    focus_handle(&mut v, w, &new_focus);
    assert!(support::bounds_of(&mut v, &draft_discard_id(DRAFT_ONE)).is_none());

    hover_id(&mut v, &thread_row_id(THREAD_ID));
    assert!(support::bounds_of(&mut v, &thread_discard_id(THREAD_ID)).is_some());
    click_id(&mut v, &thread_discard_id(THREAD_ID));
    hover_id(&mut v, SIDEBAR_DISCARD_UNDO_ID);
    click_id(&mut v, SIDEBAR_DISCARD_UNDO_ID);
    assert!(support::bounds_of(&mut v, &thread_draft_mark_id(THREAD_ID)).is_some());
    assert!(support::bounds_of(&mut v, &thread_discard_id(THREAD_ID)).is_none());
}

// Z11: discarding the open draft while reconnecting stays on home and clears composer state.
#[gpui::test]
fn z11_discard_open_draft_while_reconnecting_clears_composer_text_and_undo_history(
    cx: &mut TestAppContext,
) {
    let drafts = vec![draft_item(DRAFT_ONE, D1_MS, OPEN_TEXT)];
    let (_, w, mut v) = open_discard_window(
        cx,
        "z11-reconnecting",
        drafts,
        SavedThreadTexts::default(),
        false,
    );
    apply_catalog(&mut v, w, catalog_with(Vec::new()));
    click_id(&mut v, &draft_row_id(DRAFT_ONE));
    type_in_composer(&mut v, w, EXTRA_TEXT);
    assert!(composer_undo_depth(&mut v, w) > 0);
    let mut held = catalog_with(Vec::new());
    held.phase = CatalogPhase::Held;
    with_main_view(&mut v, w, |view, _, cx| {
        view.apply_shell_event(reconnecting_snapshot(), Duration::ZERO, cx);
    });
    apply_catalog(&mut v, w, held);
    discard_draft_row(&mut v, DRAFT_ONE);
    assert_eq!(route(&mut v, w), Route::Home);
    assert_eq!(composer_text(&mut v, w).as_deref(), Some(""));
    assert_eq!(composer_undo_depth(&mut v, w), 0);
}

// Z13a: undo without conflict restores both a closed thread and an open empty thread.
#[gpui::test]
fn z13a_undo_thread_text_without_conflict_restores_closed_and_open_thread(cx: &mut TestAppContext) {
    let texts = thread_texts_for(&[(THREAD_ID, UNSENT_TEXT)]);
    let (_, w, mut v) = open_discard_window(cx, "z13a-restore", Vec::new(), texts, false);
    apply_catalog(&mut v, w, two_threads_catalog());
    open_thread_view(&mut v, w, OTHER_THREAD_ID);
    discard_thread_row(&mut v, THREAD_ID);
    click_id(&mut v, SIDEBAR_DISCARD_UNDO_ID);
    assert!(support::bounds_of(&mut v, &thread_draft_mark_id(THREAD_ID)).is_some());
    open_thread_view(&mut v, w, THREAD_ID);
    assert_eq!(composer_text(&mut v, w).as_deref(), Some(UNSENT_TEXT));

    open_thread_view(&mut v, w, OTHER_THREAD_ID);
    discard_thread_row(&mut v, THREAD_ID);
    open_thread_view(&mut v, w, THREAD_ID);
    assert_eq!(composer_text(&mut v, w).as_deref(), Some(""));
    click_id(&mut v, SIDEBAR_DISCARD_UNDO_ID);
    assert_eq!(route(&mut v, w), thread_route(THREAD_ID));
    assert_eq!(composer_text(&mut v, w).as_deref(), Some(UNSENT_TEXT));
    assert!(support::bounds_of(&mut v, &thread_draft_mark_id(THREAD_ID)).is_none());
}

fn check_mixed_undo_error_kind(v: &mut VisualTestContext, w: AnyWindowHandle) {
    open_thread_view(v, w, OTHER_THREAD_ID);
    discard_draft_row(v, DRAFT_ONE);
    discard_thread_row(v, THREAD_ID);
    assert_undo_state(v, w, true, 2);
    open_thread_view(v, w, THREAD_ID);
    type_in_composer(v, w, REPLACE_TEXT);
    click_id(v, SIDEBAR_DISCARD_UNDO_ID);
    assert_eq!(composer_text(v, w).as_deref(), Some(REPLACE_TEXT));
    assert!(support::bounds_of(v, &draft_row_id(DRAFT_ONE)).is_some());
    assert!(support::a11y_tree(v).contains(FIRST_TEXT));
    let kinds = with_main_view(v, w, |view, _, cx| view.notice_kinds(cx));
    assert!(kinds.contains(&NoticeKind::Error));
}

fn check_second_discard_same_composer(v: &mut VisualTestContext, w: AnyWindowHandle) {
    open_thread_view(v, w, THREAD_ID);
    set_composer_text(v, w, FIRST_SEND_TEXT);
    open_thread_view(v, w, OTHER_THREAD_ID);
    discard_thread_row(v, THREAD_ID);
    open_thread_view(v, w, THREAD_ID);
    type_in_composer(v, w, SECOND_SEND_TEXT);
    open_thread_view(v, w, OTHER_THREAD_ID);
    discard_thread_row(v, THREAD_ID);
    click_id(v, SIDEBAR_DISCARD_UNDO_ID);
    open_thread_view(v, w, THREAD_ID);
    assert_eq!(composer_text(v, w).as_deref(), Some(SECOND_SEND_TEXT));
}

fn check_draft_send_prune(v: &mut VisualTestContext, w: AnyWindowHandle) {
    let create_call = Arc::new(RecordingCreateCall::default());
    with_main_view(v, w, |view, _, _| {
        view.set_create_thread_call(create_call.clone());
    });
    discard_draft_row(v, DRAFT_ONE);
    assert_undo_state(v, w, true, 1);
    with_main_view(v, w, |view, _, cx| {
        view.seed_picture_drafts(vec![draft_with_choices(DRAFT_ONE, D1_MS, FIRST_TEXT)], cx);
    });
    draw_settled(v);
    click_id(v, &draft_row_id(DRAFT_ONE));
    focus_composer(v, w);
    support::press(v, "enter");
    wait_create_calls(v, w, &create_call, 1);
    assert_undo_state(v, w, false, 0);
}

// Z13e: mixed undo emits error kind, second discard wins, and draft send prunes undo.
#[gpui::test]
fn z13e_mixed_undo_error_kind_second_discard_same_composer_and_draft_send_prune(
    cx: &mut TestAppContext,
) {
    let drafts = vec![draft_with_choices(DRAFT_ONE, D1_MS, FIRST_TEXT)];
    let texts = thread_texts_for(&[(THREAD_ID, UNSENT_TEXT)]);
    let (_, w, mut v) = open_discard_window(cx, "z13e-mixed", drafts, texts, true);
    apply_catalog(&mut v, w, two_threads_catalog());
    check_mixed_undo_error_kind(&mut v, w);
    check_second_discard_same_composer(&mut v, w);
    check_draft_send_prune(&mut v, w);
}

fn check_same_identity_reconnect_keeps_undo(v: &mut VisualTestContext, w: AnyWindowHandle) {
    open_thread_view(v, w, OTHER_THREAD_ID);
    discard_draft_row(v, DRAFT_ONE);
    assert_undo_state(v, w, true, 1);
    with_main_view(v, w, |view, _, cx| {
        view.apply_shell_event(reconnecting_snapshot(), Duration::ZERO, cx);
        view.apply_shell_event(
            support::connected_snapshot(ENVIRONMENT_ID),
            Duration::ZERO,
            cx,
        );
    });
    draw_settled(v);
    assert_undo_state(v, w, true, 1);
    click_id(v, SIDEBAR_DISCARD_UNDO_ID);
    assert!(support::bounds_of(v, &draft_row_id(DRAFT_ONE)).is_some());
}

fn check_thread_discard_restart_loses_text(
    cx: &mut TestAppContext,
    dir: &TempDir,
    mut v: VisualTestContext,
    w: AnyWindowHandle,
) {
    discard_thread_row(&mut v, THREAD_ID);
    assert_undo_state(&mut v, w, true, 1);
    drop(v);
    cx.update(|app| app.shutdown());

    let (reopened, mut v2) = open_window_at(cx, dir, BASE_UNIX_SEC + RESTART_SECS, false);
    apply_catalog(&mut v2, reopened, two_threads_catalog());
    assert!(support::bounds_of(&mut v2, &thread_draft_mark_id(THREAD_ID)).is_none());
    assert_undo_state(&mut v2, reopened, false, 0);
    open_thread_view(&mut v2, reopened, THREAD_ID);
    assert_eq!(composer_text(&mut v2, reopened).as_deref(), Some(""));
    drop(v2);
    cx.update(|app| app.shutdown());
}

// Z13f: same-identity reconnect keeps undo, and restart drops discarded thread text.
#[gpui::test]
fn z13f_same_identity_reconnect_keeps_undo_and_thread_discard_restart_loses_text(
    cx: &mut TestAppContext,
) {
    let drafts = vec![draft_item(DRAFT_ONE, D1_MS, FIRST_TEXT)];
    let texts = thread_texts_for(&[(THREAD_ID, UNSENT_TEXT)]);
    let (dir, w, mut v) = open_discard_window(cx, "z13f-reconnect", drafts, texts, false);
    apply_catalog(&mut v, w, two_threads_catalog());
    check_same_identity_reconnect_keeps_undo(&mut v, w);
    check_thread_discard_restart_loses_text(cx, &dir, v, w);
}
