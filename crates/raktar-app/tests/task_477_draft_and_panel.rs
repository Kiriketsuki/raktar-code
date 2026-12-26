//! Integration tests for draft display, save retry, narrow work panel, and warning agent send.
//! Group B rows 40, 41, 51, and 101.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Bounds, Hsla, Modifiers, Pixels, TestAppContext, TextRun, VisualTestContext,
    px, rgb, size,
};
use raktar_app::chooser_texts;
use raktar_app::composer_host::CreateThreadCall;
use raktar_app::composer_texts;
use raktar_app::draft_view::{DRAFT_COMPOSER_ID, DRAFT_HEADING_ID};
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::local_state::{Draft, LOCAL_STATE_WRITE_FAILED_NOTICE_TEXT};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadRow};
use raktar_app::shell_runner::ShellEvent;
use raktar_app::storage::{DRAFTS_FILE, FileStateStore, LocalStateStore, TEMP_FILE_SUFFIX};
use raktar_app::texts;
use raktar_app::theme::{TOP_BAR_HEIGHT, TOP_BAR_TEXT_SIZE};
use raktar_app::top_bar::TOP_BAR_THREAD_TITLE_ID;
use raktar_app::work_panel_view::{
    WORK_PANEL_OVERLAY_DIM_ID, WORK_PANEL_PANEL_ID, WORK_PANEL_TOGGLE_ID,
};
use raktar_client::{CatalogPhase, CreateThreadInput};
use serde_json::{Value, json};
use support::composer::{
    ENVIRONMENT_ID, PROJECT_ID, RecordingSendCall, THREAD_ID, TempDir, composer_text, live_catalog,
    open_window, set_composer_text, settle_poll, setup_thread, wait_for, wait_send_calls,
    with_main_view,
};
use support::recording_text_system::{RecordingTextSystem, test_context};

const DRAFT_ID: &str = "draft-477";
const PROJECT_TITLE: &str = "Harbor";
const OLDER_DRAFT_TEXT: &str = "older text";
const TYPED_SUFFIX: &str = " updated";
const UPDATED_DRAFT_TEXT: &str = "older text updated";
const WARNING_DRAFT_TEXT: &str = "hello warning";
const WARNING_THREAD_TEXT: &str = "thread warning";
const WARNING_MESSAGE: &str = "Slow startup";
const LOCAL_PROVIDER_ID: &str = "local";
const LOCAL_AGENT_NAME: &str = "Local agent";
const MODEL_ONE_ID: &str = "m1";
const MODEL_ONE_NAME: &str = "First";
const PERMISSION_UNRESTRICTED: &str = "unrestricted";
const LOCAL_MODES: [&str; 3] = ["ask_first", "accept_edits", "unrestricted"];
const STATUS_WARNING: &str = "warning";
const CHECKED_AT: &str = "2027-01-01T00:00:00Z";
const CREATED_AT_MS: i64 = 1;
const DRAW_PASSES: usize = 3;
const POLL_STEP: Duration = Duration::from_secs(1);
const NARROW_WIDTH_420: f32 = 420.0;
const NARROW_WIDTH_400: f32 = 400.0;
const NARROW_HEIGHT: f32 = 700.0;
const EXPECTED_PANEL_WIDTH_420: f32 = 370.0;
const EXPECTED_PANEL_WIDTH_400: f32 = 352.0;
const PIXEL_TOLERANCE: f32 = 1.0;
const SEND_SELECTOR: &str = "composer-send";
const ROLE_BUTTON: &str = "Button";
const TOP_BAR_PROJECT_NAME_ID: &str = "top-bar-project-name";
const TEXT_COLOR_BLACK: u32 = 0x000000;

struct RecordingCreateCall {
    requests: Mutex<Vec<(String, CreateThreadInput)>>,
}

impl RecordingCreateCall {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            requests: Mutex::new(Vec::new()),
        })
    }

    fn requests(&self) -> Vec<(String, CreateThreadInput)> {
        self.requests.lock().expect("requests lock").clone()
    }
}

impl CreateThreadCall for RecordingCreateCall {
    fn start_create_thread(&self, command_id: String, input: CreateThreadInput) {
        self.requests
            .lock()
            .expect("requests lock")
            .push((command_id, input));
    }
}

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
}

fn make_draft(text: &str) -> Draft {
    Draft {
        draft_id: DRAFT_ID.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms: CREATED_AT_MS,
        text: text.to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn save_draft(root: &Path, draft: Draft) {
    let map = BTreeMap::from([(draft.draft_id.clone(), draft)]);
    FileStateStore::new(root)
        .save_drafts(&map)
        .expect("save seeded draft");
}

fn catalog_with_project(title: &str) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: title.to_string(),
            workspace_root: String::new(),
            updated_at: CHECKED_AT.parse().ok(),
        }]
        .into(),
        threads: vec![ThreadRow::plain(THREAD_ID, PROJECT_ID, "Release plan")].into(),
    }
}

fn warning_environment() -> EnvironmentViewData {
    let record = json!({
        "provider_id": LOCAL_PROVIDER_ID,
        "status": STATUS_WARNING,
        "found": true,
        "version": null,
        "sign_in_status": "unknown",
        "message": WARNING_MESSAGE,
        "checked_at": CHECKED_AT,
        "models": [{"id": MODEL_ONE_ID, "name": MODEL_ONE_NAME, "default_flag": true}],
        "permission_modes": LOCAL_MODES
    });
    let settings = LocalAgentSettings {
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        enabled: true,
        display_name: Some(LOCAL_AGENT_NAME.to_string()),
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

fn open_seeded_draft(
    cx: &mut TestAppContext,
    name: &str,
    text: &str,
    catalog: CatalogData,
    environment: Option<EnvironmentViewData>,
    recorder: Option<&RecordingTextSystem>,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let seeded = make_draft(text);
    let (dir, window, mut visual) = open_window(cx, name, move |dir| {
        save_draft(dir.path(), seeded);
    });
    if let Some(recorder) = recorder {
        recorder.clear();
    }
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            support::connected_snapshot(ENVIRONMENT_ID),
            Duration::ZERO,
            cx,
        );
        view.poll_at(Duration::ZERO, cx);
        view.apply_catalog_data(catalog, cx);
        if let Some(env) = environment {
            view.apply_shell_event(ShellEvent::Environment(env), Duration::ZERO, cx);
            view.poll_at(Duration::ZERO, cx);
        }
    });
    draw_settled(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Draft {
                draft_id: DRAFT_ID.to_string(),
            },
            window,
            cx,
        );
    });
    support::activate(&mut visual);
    draw_settled(&mut visual);
    (dir, window, visual)
}

fn find_node_by_id<'a>(root: &'a Value, target_id: &str) -> Option<&'a Value> {
    root.get("nodes")
        .and_then(Value::as_object)?
        .values()
        .find(|node| {
            node.get("element_id")
                .and_then(Value::as_str)
                .is_some_and(|raw| support::normalize_element_id(raw) == target_id)
        })
}

fn node_aria_str<'a>(node: &'a Value, field: &str) -> Option<&'a str> {
    node.get("aria")
        .and_then(|aria| aria.get(field))
        .and_then(Value::as_str)
}

fn send_button_description(tree: &str) -> Option<String> {
    let root: Value = serde_json::from_str(tree).ok()?;
    root.get("nodes")?.as_object()?.values().find_map(|node| {
        let aria = node.get("aria")?;
        if aria.get("role")?.as_str() != Some(ROLE_BUTTON)
            || aria.get("label")?.as_str() != Some(composer_texts::SEND_ARIA_LABEL)
        {
            return None;
        }
        aria.get("description")?.as_str().map(str::to_string)
    })
}

fn assert_send_enabled(tree: &str) {
    if let Some(description) = send_button_description(tree) {
        assert!(
            !description.contains("Disabled"),
            "send button is disabled: {description:?}"
        );
        assert!(
            !description.contains(composer_texts::SEND_DISABLED_PROVIDER),
            "send button disabled by provider: {description:?}"
        );
    }
}

fn assert_approx(label: &str, left: f32, right: f32) {
    let diff = (left - right).abs();
    assert!(
        diff <= PIXEL_TOLERANCE,
        "{label}: left {left}, right {right}, diff {diff}, tolerance {PIXEL_TOLERANCE}"
    );
}

fn assert_positive(label: &str, bounds: Bounds<Pixels>) {
    assert!(
        bounds.size.width.as_f32() > 0.0 && bounds.size.height.as_f32() > 0.0,
        "{label} has non-positive bounds: {bounds:?}"
    );
}

fn assert_narrow_panel_geometry(
    visual: &mut VisualTestContext,
    window_width: f32,
    expected_panel_width: f32,
) {
    visual.simulate_resize(size(px(window_width), px(NARROW_HEIGHT)));
    visual.run_until_parked();
    draw_settled(visual);
    let panel = visual
        .debug_bounds(WORK_PANEL_PANEL_ID)
        .expect("narrow work panel bounds");
    let dim = visual
        .debug_bounds(WORK_PANEL_OVERLAY_DIM_ID)
        .expect("narrow overlay dim bounds");
    let expected_left = window_width - expected_panel_width;
    assert_approx(
        "panel width",
        panel.size.width.as_f32(),
        expected_panel_width,
    );
    assert_approx("panel right", panel.right().as_f32(), window_width);
    assert_approx("panel left", panel.origin.x.as_f32(), expected_left);
    assert_approx("dim width", dim.size.width.as_f32(), expected_left);
}

fn wait_create_calls(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingCreateCall>,
    count: usize,
) -> Vec<(String, CreateThreadInput)> {
    let waiting = Arc::clone(call);
    let ready = wait_for(|| {
        with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(POLL_STEP, cx);
        });
        waiting.requests().len() >= count
    });
    assert!(ready, "create thread call did not arrive");
    call.requests()
}

fn thread_projection() -> Value {
    json!({
        "thread": {
            "thread_id": THREAD_ID,
            "title": "Release plan",
            "provider": LOCAL_PROVIDER_ID,
            "model": MODEL_ONE_ID,
            "permission_mode": PERMISSION_UNRESTRICTED
        },
        "runs": [],
        "items": []
    })
}

fn assert_draft_send_with_warning_agent(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_seeded_draft(
        cx,
        "spec10-a22-warning-draft",
        WARNING_DRAFT_TEXT,
        live_catalog(&[]),
        Some(warning_environment()),
        None,
    );
    let call = RecordingCreateCall::new();
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_create_thread_call(call.clone());
    });
    assert!(
        visual
            .debug_bounds(chooser_texts::AGENT_NOTICE_ID)
            .is_some()
    );
    assert_send_enabled(&support::a11y_tree(&mut visual));
    support::press(&mut visual, "enter");
    let requests = wait_create_calls(&mut visual, window, &call, 1);
    let first_message = requests[0].1.first_message.as_ref().expect("first message");
    assert_eq!(first_message.text, WARNING_DRAFT_TEXT);
    visual.update(|window, _| window.remove_window());
    drop(visual);
    cx.run_until_parked();
}

fn assert_thread_send_with_warning_agent(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "spec10-a22-warning-thread", |_| {});
    setup_thread(&mut visual, window, thread_projection());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::Environment(warning_environment()),
            Duration::ZERO,
            cx,
        );
        view.poll_at(Duration::ZERO, cx);
    });
    draw_settled(&mut visual);
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    assert!(
        visual
            .debug_bounds(chooser_texts::AGENT_NOTICE_ID)
            .is_some()
    );
    set_composer_text(&mut visual, window, WARNING_THREAD_TEXT);
    assert_send_enabled(&support::a11y_tree(&mut visual));
    let send = visual
        .debug_bounds(SEND_SELECTOR)
        .expect("composer send bounds");
    visual.simulate_click(send.center(), Modifiers::none());
    draw_settled(&mut visual);
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    assert_eq!(requests[0].1.text, WARNING_THREAD_TEXT);
}

fn shaped_top_bar_width(visual: &mut VisualTestContext, text: &str) -> f32 {
    visual.update(|window, _cx| {
        let runs = [TextRun {
            len: text.len(),
            font: window.text_style().font(),
            color: Hsla::from(rgb(TEXT_COLOR_BLACK)),
            background_color: None,
            underline: None,
            strikethrough: None,
        }];
        window
            .text_system()
            .layout_line(text, px(TOP_BAR_TEXT_SIZE), &runs, None)
            .width
            .as_f32()
    })
}

fn assert_draft_top_bar_title(visual: &mut VisualTestContext, tree: &Value) {
    let project_bounds = visual
        .debug_bounds(TOP_BAR_PROJECT_NAME_ID)
        .expect("top bar project name bounds");
    let title_bounds = visual
        .debug_bounds(TOP_BAR_THREAD_TITLE_ID)
        .expect("top bar title bounds");
    assert_positive("top-bar-thread-title", title_bounds);
    assert!(
        title_bounds.origin.y.as_f32() < TOP_BAR_HEIGHT,
        "title y {:?} is below top bar {TOP_BAR_HEIGHT}",
        title_bounds.origin.y
    );
    assert!(
        project_bounds.right().as_f32() < title_bounds.origin.x.as_f32(),
        "project right {:?} does not sit left of title x {:?}",
        project_bounds.right(),
        title_bounds.origin.x
    );
    let expected_width = shaped_top_bar_width(visual, texts::DRAFT_NEW_THREAD_TEXT);
    assert!(expected_width > 0.0, "expected positive shaped width");
    assert_approx(
        "top-bar-thread-title width",
        title_bounds.size.width.as_f32(),
        expected_width,
    );
    assert_eq!(
        visual.window_title().as_deref(),
        Some(texts::APP_DISPLAY_NAME)
    );
    let project_node =
        find_node_by_id(tree, TOP_BAR_PROJECT_NAME_ID).expect("top bar project name a11y node");
    assert_eq!(node_aria_str(project_node, "value"), Some(PROJECT_TITLE));
}

// Row 40 (10 A1, B2, B3): draft shows New thread in top bar and project heading.
#[test]
fn spec10_a1_b2_b3_draft_draws_new_thread_in_top_bar_and_project_heading() {
    let (recorder, mut cx) = test_context("spec10_a1_b2_b3");
    let (_dir, _window, mut visual) = open_seeded_draft(
        &mut cx,
        "spec10-a1-draft-title-heading",
        "",
        catalog_with_project(PROJECT_TITLE),
        None,
        Some(&recorder),
    );
    assert!(recorder.has_line(texts::DRAFT_NEW_THREAD_TEXT));
    assert!(recorder.has_line(PROJECT_TITLE));
    assert!(recorder.lines().iter().any(|line| {
        const FONT_SIZE_TOL: f32 = 0.1;
        line.text == texts::DRAFT_NEW_THREAD_TEXT
            && (line.font_size.as_f32() - TOP_BAR_TEXT_SIZE).abs() <= FONT_SIZE_TOL
    }));
    let tree: Value = serde_json::from_str(&support::a11y_tree(&mut visual)).expect("parse tree");
    assert_draft_top_bar_title(&mut visual, &tree);
    let heading = visual
        .debug_bounds(DRAFT_HEADING_ID)
        .expect("draft heading bounds");
    let composer = visual
        .debug_bounds(DRAFT_COMPOSER_ID)
        .expect("draft composer bounds");
    assert_positive("draft-heading", heading);
    assert!(
        heading.bottom().as_f32() <= composer.origin.y.as_f32() + PIXEL_TOLERANCE,
        "heading bottom {:?} overlaps composer top {:?}",
        heading.bottom(),
        composer.origin.y
    );
    let heading_node = find_node_by_id(&tree, DRAFT_HEADING_ID).expect("draft heading a11y node");
    assert_eq!(node_aria_str(heading_node, "label"), Some(PROJECT_TITLE));
}

fn disk_draft_text(root: &Path) -> Option<String> {
    let raw = fs::read_to_string(root.join(DRAFTS_FILE)).ok()?;
    let drafts: BTreeMap<String, Draft> = serde_json::from_str(&raw).ok()?;
    drafts.get(DRAFT_ID).map(|draft| draft.text.clone())
}

// Row 41 (14 A12, E12): failed draft write keeps typed text and writes on retry.
#[gpui::test]
fn spec14_a12_e12_failed_draft_write_keeps_text_and_writes_on_retry(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_seeded_draft(
        cx,
        "spec14-a12-e12-draft-write-fail",
        OLDER_DRAFT_TEXT,
        live_catalog(&[THREAD_ID]),
        None,
        None,
    );
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some(OLDER_DRAFT_TEXT)
    );
    let blocker = dir.path().join(format!("{DRAFTS_FILE}{TEMP_FILE_SUFFIX}"));
    fs::create_dir_all(&blocker).expect("block draft temp path");
    visual.simulate_input(TYPED_SUFFIX);
    draw_settled(&mut visual);
    let noticed = wait_for(|| {
        settle_poll(&mut visual, window);
        support::a11y_tree(&mut visual).contains(LOCAL_STATE_WRITE_FAILED_NOTICE_TEXT)
    });
    assert!(noticed, "write failure notice did not appear");
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some(UPDATED_DRAFT_TEXT)
    );
    assert_eq!(
        disk_draft_text(dir.path()).as_deref(),
        Some(OLDER_DRAFT_TEXT)
    );
    fs::remove_dir(&blocker).expect("remove draft temp blocker");
    let saved = wait_for(|| {
        settle_poll(&mut visual, window);
        disk_draft_text(dir.path()).as_deref() == Some(UPDATED_DRAFT_TEXT)
    });
    assert!(saved, "retry did not write updated draft text");
    assert_eq!(
        disk_draft_text(dir.path()).as_deref(),
        Some(UPDATED_DRAFT_TEXT)
    );
}

// Row 51 (16 A16, B53): narrow window under 436 px gives work panel 88 percent width.
#[gpui::test]
fn spec16_a16_b53_narrow_window_under_436_gives_work_panel_88_percent_width(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_window(cx, "spec16-a16-narrow-panel", |_| {});
    setup_thread(&mut visual, window, thread_projection());
    let toggle = visual
        .debug_bounds(WORK_PANEL_TOGGLE_ID)
        .expect("work panel toggle bounds");
    visual.simulate_click(toggle.center(), Modifiers::none());
    draw_settled(&mut visual);
    assert_narrow_panel_geometry(&mut visual, NARROW_WIDTH_420, EXPECTED_PANEL_WIDTH_420);
    assert_narrow_panel_geometry(&mut visual, NARROW_WIDTH_400, EXPECTED_PANEL_WIDTH_400);
}

// Row 101 (10 A22, B10, B84): warning agent keeps send active in draft and thread.
#[gpui::test]
fn spec10_a22_b10_b84_send_stays_active_with_warning_agent(cx: &mut TestAppContext) {
    assert_draft_send_with_warning_agent(cx);
    assert_thread_send_with_warning_agent(cx);
}
