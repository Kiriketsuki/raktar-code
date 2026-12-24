//! Window tests for the permission mode place of a draft and a thread.
//! Spec 10 B9, B12, B13, B78 to B80, A19, A20 and 08 B60.

mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext, px, size,
};
use raktar_app::chooser_texts;
use raktar_app::composer_host::CreateThreadCall;
use raktar_app::control_look::install_focus_origin;
use raktar_app::draft_view::DRAFT_COMPOSER_ID;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::local_state::Draft;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::theme::{
    TEXT_FIELD_MAX_HEIGHT, TOP_BAR_HEIGHT, Theme, WINDOW_MIN_HEIGHT, WINDOW_MIN_WIDTH,
};
use raktar_client::{CreateThreadInput, CreateThreadReply, PermissionMode};
use serde_json::{Value, json};
use support::composer::*;

const DRAFT_ID: &str = "draft-1";
const SEND_ID: &str = "composer-send";
const AGENT_NOTICE_ID: &str = "agent-notice";
const BANNER_ID: &str = "standing-notice";
const LOCAL_MODES: [&str; 3] = ["ask_first", "accept_edits", "unrestricted"];
const PLACE_TOLERANCE: f32 = 1.0;
const SETTLE_DRAWS: usize = 3;
const RECONNECT_START: Duration = Duration::from_secs(1);
const RECONNECT_SHOWN: Duration = Duration::from_secs(4);
const EXTRA_LINES: usize = 15;

#[derive(Default)]
struct RecordingCreate {
    calls: Mutex<Vec<(String, CreateThreadInput)>>,
}

impl RecordingCreate {
    fn calls(&self) -> Vec<(String, CreateThreadInput)> {
        self.calls.lock().expect("create calls").clone()
    }
}

impl CreateThreadCall for RecordingCreate {
    fn start_create_thread(&self, command_id: String, input: CreateThreadInput) {
        self.calls
            .lock()
            .expect("create calls")
            .push((command_id, input));
    }
}

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..SETTLE_DRAWS {
        support::draw(visual);
    }
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect(selector);
    visual.simulate_click(bounds.center(), Modifiers::none());
    draw_settled(visual);
}

fn seeded_draft(text: &str) -> Draft {
    Draft {
        draft_id: DRAFT_ID.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms: 1,
        text: text.to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn local_env(status: &str, message: Option<&str>) -> EnvironmentViewData {
    let record = json!({
        "provider_id": "local",
        "status": status,
        "found": status == "ready",
        "version": null,
        "sign_in_status": "unknown",
        "message": message,
        "checked_at": "2027-01-01T00:00:00Z",
        "models": [
            {"id": "m1", "name": "First", "default_flag": true},
            {"id": "m2", "name": "Second", "default_flag": false}
        ],
        "permission_modes": LOCAL_MODES
    });
    let settings = LocalAgentSettings {
        provider_id: "local".to_string(),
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

fn open_draft(
    cx: &mut TestAppContext,
    name: &str,
    text: &str,
    env: EnvironmentViewData,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
    let draft = seeded_draft(text);
    let (dir, window, mut visual) = open_window(cx, name, move |dir| {
        let map = BTreeMap::from([(DRAFT_ID.to_string(), draft)]);
        FileStateStore::new(dir.path())
            .save_drafts(&map)
            .expect("save drafts");
    });
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
        view.apply_catalog_data(live_catalog(&[]), cx);
        view.apply_shell_event(ShellEvent::Environment(env), Duration::ZERO, cx);
    });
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

fn node_element_id(node: &Value) -> Option<&str> {
    node.get("element_id")
        .and_then(Value::as_str)
        .map(support::normalize_element_id)
}

fn count_a11y_id(tree: &str, target: &str) -> usize {
    let root: Value = serde_json::from_str(tree).expect("a11y json");
    root.get("nodes")
        .and_then(Value::as_object)
        .map(|nodes| {
            nodes
                .values()
                .filter(|node| node_element_id(node) == Some(target))
                .count()
        })
        .unwrap_or(0)
}

fn a11y_label_for_id(tree: &str, target: &str) -> Option<String> {
    let root: Value = serde_json::from_str(tree).ok()?;
    root.get("nodes")?.as_object()?.values().find_map(|node| {
        if node_element_id(node) != Some(target) {
            return None;
        }
        node.get("aria")?.get("label")?.as_str().map(str::to_string)
    })
}

fn focused_a11y_id(visual: &mut VisualTestContext) -> Option<String> {
    let tree = support::a11y_tree(visual);
    let root: Value = serde_json::from_str(&tree).ok()?;
    let key = root.get("gpui_focus")?.as_str()?;
    node_element_id(root.get("nodes")?.get(key)?).map(str::to_string)
}

fn assert_approx(label: &str, actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() <= PLACE_TOLERANCE,
        "{label}: actual={actual}, expected={expected}, tolerance={PLACE_TOLERANCE}"
    );
}

fn assert_inside_window(
    label: &str,
    bounds: Bounds<Pixels>,
    width: f32,
    height: f32,
    top_min: f32,
) {
    let left = bounds.left().as_f32();
    let right = bounds.right().as_f32();
    let top = bounds.top().as_f32();
    let bottom = bounds.bottom().as_f32();
    assert!(
        left >= -PLACE_TOLERANCE && right <= width + PLACE_TOLERANCE,
        "{label} horizontal out of window [0, {width}]: left={left}, right={right}"
    );
    assert!(
        top >= top_min - PLACE_TOLERANCE && bottom <= height + PLACE_TOLERANCE,
        "{label} vertical out of window [{top_min}, {height}]: top={top}, bottom={bottom}"
    );
}

fn assert_draft_below_place(visual: &mut VisualTestContext) {
    let field = visual.debug_bounds(DRAFT_COMPOSER_ID).expect("draft field");
    let chooser = visual
        .debug_bounds(chooser_texts::CHOOSER_CONTROL_ID)
        .expect("draft chooser");
    let send = visual.debug_bounds(SEND_ID).expect("draft send");
    let mode = visual
        .debug_bounds(chooser_texts::MODE_CONTROL_ID)
        .expect("draft mode");
    assert!(
        field.bottom().as_f32() <= send.top().as_f32() + PLACE_TOLERANCE,
        "send row must sit below field: field_bottom={}, send_top={}",
        field.bottom().as_f32(),
        send.top().as_f32()
    );
    assert_approx(
        "draft chooser and send share a row",
        chooser.center().y.as_f32(),
        send.center().y.as_f32(),
    );
    assert!(
        chooser.right().as_f32() <= send.left().as_f32() + PLACE_TOLERANCE,
        "chooser must sit left of send: chooser_right={}, send_left={}",
        chooser.right().as_f32(),
        send.left().as_f32()
    );
    assert_approx(
        "draft send right matches field",
        send.right().as_f32(),
        field.right().as_f32(),
    );
    assert!(
        mode.top().as_f32() >= send.bottom().as_f32() - PLACE_TOLERANCE,
        "draft mode must sit below composer row: mode_top={}, send_bottom={}",
        mode.top().as_f32(),
        send.bottom().as_f32()
    );
    assert_approx(
        "draft mode right matches field",
        mode.right().as_f32(),
        field.right().as_f32(),
    );
    let tree = support::a11y_tree(visual);
    assert_eq!(count_a11y_id(&tree, chooser_texts::MODE_CONTROL_ID), 1);
}

fn assert_thread_beside_place(visual: &mut VisualTestContext) {
    let field = visual.debug_bounds("text-field").expect("thread field");
    let chooser = visual
        .debug_bounds(chooser_texts::CHOOSER_CONTROL_ID)
        .expect("thread chooser");
    let mode = visual
        .debug_bounds(chooser_texts::MODE_CONTROL_ID)
        .expect("thread mode");
    let send = visual.debug_bounds(SEND_ID).expect("thread send");
    assert_approx(
        "thread mode shares row with send",
        mode.center().y.as_f32(),
        send.center().y.as_f32(),
    );
    assert!(
        chooser.right().as_f32() <= mode.left().as_f32() + PLACE_TOLERANCE,
        "thread mode must sit right of chooser: chooser_right={}, mode_left={}",
        chooser.right().as_f32(),
        mode.left().as_f32()
    );
    assert!(
        mode.right().as_f32() <= send.left().as_f32() + PLACE_TOLERANCE,
        "thread mode must sit left of send: mode_right={}, send_left={}",
        mode.right().as_f32(),
        send.left().as_f32()
    );
    assert_approx(
        "thread send right matches field",
        send.right().as_f32(),
        field.right().as_f32(),
    );
    let tree = support::a11y_tree(visual);
    assert_eq!(count_a11y_id(&tree, chooser_texts::MODE_CONTROL_ID), 1);
}

fn reply_for_first_send(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    create: &Arc<RecordingCreate>,
) {
    let ready = wait_for(|| {
        with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(Duration::from_secs(1), cx);
        });
        !create.calls().is_empty()
    });
    assert!(ready, "first send create call must start");
    draw_settled(visual);
    let tree = support::a11y_tree(visual);
    assert_eq!(
        count_a11y_id(&tree, chooser_texts::MODE_CONTROL_ID),
        1,
        "promoting frame must show at most one mode control"
    );
    let (command_id, input) = create.calls()[0].clone();
    assert_eq!(input.permission_mode, PermissionMode::AskFirst);
    let thread_id = input.thread_id.expect("thread id");
    let projection = json!({
        "thread": {
            "thread_id": thread_id,
            "title": input.title,
            "provider": input.provider_id,
            "model": input.model,
            "permission_mode": "ask_first"
        },
        "runs": [],
        "items": [],
        "position": 1
    });
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(live_catalog(&[&thread_id]), cx);
        view.apply_create_thread_result(
            &command_id,
            Ok(CreateThreadReply {
                thread_id: thread_id.clone(),
                projection,
                repeat: false,
                cursor: 1,
            }),
            cx,
        );
    });
    draw_settled(visual);
}

fn assert_chooser_and_below_sync(visual: &mut VisualTestContext) {
    click(visual, chooser_texts::MODE_CONTROL_ID);
    click(visual, "permission-mode-row-0");
    let tree = support::a11y_tree(visual);
    assert_eq!(
        a11y_label_for_id(&tree, chooser_texts::MODE_CONTROL_ID).as_deref(),
        Some("Permission mode: Ask first")
    );
    click(visual, chooser_texts::CHOOSER_CONTROL_ID);
    let tree = support::a11y_tree(visual);
    assert_eq!(
        a11y_label_for_id(&tree, chooser_texts::CHOOSER_MODE_CONTROL_ID).as_deref(),
        Some("Permission mode: Ask first")
    );
    click(visual, chooser_texts::CHOOSER_MODE_CONTROL_ID);
    click(visual, "permission-mode-row-1");
    let tree = support::a11y_tree(visual);
    assert_eq!(
        a11y_label_for_id(&tree, chooser_texts::MODE_CONTROL_ID).as_deref(),
        Some("Permission mode: Accept edits")
    );
    click(visual, chooser_texts::MODE_CONTROL_ID);
    click(visual, "permission-mode-row-0");
}

#[gpui::test]
fn a20_draft_mode_below_composer_syncs_and_switches_on_first_send(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_draft(cx, "a20-full", "hello", local_env("ready", None));
    let create = Arc::new(RecordingCreate::default());
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_create_thread_call(create.clone());
    });
    assert_draft_below_place(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert_eq!(
        a11y_label_for_id(&tree, chooser_texts::MODE_CONTROL_ID).as_deref(),
        Some("Permission mode: Unrestricted")
    );

    assert_chooser_and_below_sync(&mut visual);
    click(&mut visual, SEND_ID);
    reply_for_first_send(&mut visual, window, &create);

    assert_thread_beside_place(&mut visual);
    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    click(&mut visual, "permission-mode-row-2");
    assert!(
        visual
            .debug_bounds(chooser_texts::MODE_CONTROL_ID)
            .is_none(),
        "thread default mode must show in chooser only"
    );
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_MODE_CONTROL_ID)
            .is_some()
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("First"), "thread model missing: {tree}");
    assert!(
        tree.contains(chooser_texts::MODEL_LOCKED_REASON),
        "locked model reason missing: {tree}"
    );
}

#[gpui::test]
fn b79_smallest_window_and_tall_draft_keep_mode_control_and_popup_inside(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) =
        open_draft(cx, "small-draft-mode", "hello", local_env("ready", None));
    let min_w = WINDOW_MIN_WIDTH as f32;
    let min_h = WINDOW_MIN_HEIGHT as f32;
    visual.simulate_resize(size(px(min_w), px(min_h)));
    draw_settled(&mut visual);

    assert_draft_below_place(&mut visual);
    let send = visual.debug_bounds(SEND_ID).expect("small send");
    let mode = visual
        .debug_bounds(chooser_texts::MODE_CONTROL_ID)
        .expect("small mode");
    assert_inside_window("small send", send, min_w, min_h, TOP_BAR_HEIGHT);
    assert_inside_window("small mode", mode, min_w, min_h, TOP_BAR_HEIGHT);

    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    let list = visual
        .debug_bounds(chooser_texts::MODE_LIST_ID)
        .expect("small mode list");
    assert_inside_window("small mode list", list, min_w, min_h, TOP_BAR_HEIGHT);
    assert!(
        list.bottom().as_f32() <= mode.top().as_f32() + PLACE_TOLERANCE,
        "small window popup must open above control: list_bottom={}, mode_top={}",
        list.bottom().as_f32(),
        mode.top().as_f32()
    );
    support::press(&mut visual, "escape");
    draw_settled(&mut visual);

    for _ in 0..EXTRA_LINES {
        support::press(&mut visual, "shift-enter");
    }
    draw_settled(&mut visual);
    let field = visual.debug_bounds(DRAFT_COMPOSER_ID).expect("tall field");
    assert_approx(
        "tall field capped",
        field.size.height.as_f32(),
        TEXT_FIELD_MAX_HEIGHT,
    );
    let tall_mode = visual
        .debug_bounds(chooser_texts::MODE_CONTROL_ID)
        .expect("tall mode");
    assert_inside_window("tall mode", tall_mode, min_w, min_h, TOP_BAR_HEIGHT);
    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    let tall_list = visual
        .debug_bounds(chooser_texts::MODE_LIST_ID)
        .expect("tall mode list");
    assert_inside_window("tall mode list", tall_list, min_w, min_h, TOP_BAR_HEIGHT);
    let _ = window;
}

#[gpui::test]
fn b79_narrow_thread_keeps_mode_beside_chooser_without_pushing_send(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
    let (_dir, window, mut visual) = open_window(cx, "narrow-thread-mode", |_| {});
    let min_w = WINDOW_MIN_WIDTH as f32;
    let min_h = WINDOW_MIN_HEIGHT as f32;
    visual.simulate_resize(size(px(min_w), px(min_h)));
    let projection = json!({
        "thread": {
            "thread_id": THREAD_ID,
            "provider": "local",
            "model": "m1",
            "permission_mode": "accept_edits"
        },
        "runs": [],
        "items": [],
        "position": 1
    });
    setup_thread(&mut visual, window, projection);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::Environment(local_env("ready", None)),
            Duration::ZERO,
            cx,
        );
    });
    draw_settled(&mut visual);

    assert_thread_beside_place(&mut visual);
    let send = visual.debug_bounds(SEND_ID).expect("narrow thread send");
    let mode = visual
        .debug_bounds(chooser_texts::MODE_CONTROL_ID)
        .expect("narrow thread mode");
    assert_inside_window("narrow thread send", send, min_w, min_h, TOP_BAR_HEIGHT);
    assert_inside_window("narrow thread mode", mode, min_w, min_h, TOP_BAR_HEIGHT);
    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    let list = visual
        .debug_bounds(chooser_texts::MODE_LIST_ID)
        .expect("narrow thread mode list");
    let field = visual
        .debug_bounds("text-field")
        .expect("narrow thread field");
    assert_approx(
        "thread mode list left matches control",
        list.left().as_f32(),
        mode.left().as_f32(),
    );
    assert!(
        list.bottom().as_f32() <= field.top().as_f32() + PLACE_TOLERANCE,
        "thread mode list must stay above field: list_bottom={}, field_top={}",
        list.bottom().as_f32(),
        field.top().as_f32()
    );
}

#[gpui::test]
fn a19_b77_b81_draft_notices_keep_places_and_are_not_covered(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_draft(
        cx,
        "draft-notices-place",
        "hello",
        local_env("warning", Some("check path")),
    );
    let before = visual
        .debug_bounds(DRAFT_COMPOSER_ID)
        .expect("field before");
    let notice = visual.debug_bounds(AGENT_NOTICE_ID).expect("agent notice");
    assert!(
        notice.bottom().as_f32() <= before.top().as_f32() + PLACE_TOLERANCE,
        "agent notice must stay above draft composer: notice_bottom={}, field_top={}",
        notice.bottom().as_f32(),
        before.top().as_f32()
    );

    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(reconnecting_snapshot(), RECONNECT_START, cx);
        view.poll_at(RECONNECT_START, cx);
        view.poll_at(RECONNECT_SHOWN, cx);
    });
    draw_settled(&mut visual);

    let after = visual.debug_bounds(DRAFT_COMPOSER_ID).expect("field after");
    let mode = visual
        .debug_bounds(chooser_texts::MODE_CONTROL_ID)
        .expect("mode below composer");
    let banner = visual.debug_bounds(BANNER_ID).expect("connection banner");
    assert_approx(
        "composer y unchanged by banner",
        after.top().as_f32(),
        before.top().as_f32(),
    );
    assert!(
        banner.top().as_f32() >= mode.bottom().as_f32() - PLACE_TOLERANCE,
        "connection banner must sit below mode control without overlap: banner_top={}, mode_bottom={}",
        banner.top().as_f32(),
        mode.bottom().as_f32()
    );

    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    let list = visual
        .debug_bounds(chooser_texts::MODE_LIST_ID)
        .expect("mode list with banner");
    assert!(
        list.bottom().as_f32() <= mode.top().as_f32() + PLACE_TOLERANCE,
        "mode list must not cover banner: list_bottom={}, mode_top={}",
        list.bottom().as_f32(),
        mode.top().as_f32()
    );
    assert!(
        list.top().as_f32() >= notice.bottom().as_f32() - PLACE_TOLERANCE,
        "mode list must not cover agent notice: list_top={}, notice_bottom={}",
        list.top().as_f32(),
        notice.bottom().as_f32()
    );
}

#[gpui::test]
fn b60_draft_tab_order_visits_field_chooser_send_then_below_mode(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_draft(
        cx,
        "draft-tab-order",
        "ready to send",
        local_env("ready", None),
    );
    assert!(composer_focused(&mut visual, window));

    support::press(&mut visual, "tab");
    draw_settled(&mut visual);
    assert_eq!(
        focused_a11y_id(&mut visual).as_deref(),
        Some(chooser_texts::CHOOSER_CONTROL_ID)
    );

    support::press(&mut visual, "tab");
    draw_settled(&mut visual);
    assert_eq!(focused_a11y_id(&mut visual).as_deref(), Some(SEND_ID));

    support::press(&mut visual, "tab");
    draw_settled(&mut visual);
    assert_eq!(
        focused_a11y_id(&mut visual).as_deref(),
        Some(chooser_texts::MODE_CONTROL_ID)
    );

    support::press(&mut visual, "shift-tab");
    draw_settled(&mut visual);
    assert_eq!(focused_a11y_id(&mut visual).as_deref(), Some(SEND_ID));

    support::press(&mut visual, "tab");
    draw_settled(&mut visual);
    support::press(&mut visual, "enter");
    draw_settled(&mut visual);
    assert!(
        visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_some(),
        "Enter on below mode control must open mode list"
    );
    support::press(&mut visual, "home");
    support::press(&mut visual, "enter");
    draw_settled(&mut visual);
    assert!(
        visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_none(),
        "Enter on mode row must close mode list"
    );
    assert!(composer_focused(&mut visual, window));
    let tree = support::a11y_tree(&mut visual);
    assert_eq!(
        a11y_label_for_id(&tree, chooser_texts::MODE_CONTROL_ID).as_deref(),
        Some("Permission mode: Ask first")
    );
}
