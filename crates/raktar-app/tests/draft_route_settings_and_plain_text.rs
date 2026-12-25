mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Bounds, ClipboardItem, EntityInputHandler, Image, ImageFormat, Modifiers,
    Pixels, TestAppContext, VisualTestContext, px, size,
};
use raktar_app::chooser_texts;
use raktar_app::composer_host::CreateThreadCall;
use raktar_app::composer_texts;
use raktar_app::draft_view::{DRAFT_COMPOSER_ID, DRAFT_HEADING_ID, DRAFT_VIEW_ID};
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::local_state::Draft;
use raktar_app::providers_texts;
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadRow};
use raktar_app::shell_runner::ShellEvent;
use raktar_app::shortcuts::Platform;
use raktar_app::sidebar_view::{
    SIDEBAR_FOOTER_ID, SIDEBAR_HEADER_ID, SIDEBAR_LIST_ID, SIDEBAR_PANEL_ID, SIDEBAR_SETTINGS_ID,
    SIDEBAR_TOGGLE_ID,
};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::texts;
use raktar_app::thread_list_view::SIDEBAR_NEW_THREAD_ID;
use raktar_app::work_panel_view::WORK_PANEL_TOGGLE_ID;
use raktar_client::{CatalogPhase, CreateThreadInput};
use serde_json::{Map, Value, json};
use support::composer::{
    ENVIRONMENT_ID, PROJECT_ID, RecordingSendCall, THREAD_ID, TempDir, composer_focused,
    composer_text, live_catalog, open_window, setup_thread, wait_for, wait_send_calls,
    with_main_view,
};

const DRAFT_ID: &str = "draft-1";
const PROJECT_TITLE: &str = "Harbor Notes";
const THREAD_TITLE_PREFIX: &str = "Thread row ";
const OVERFLOW_THREAD_COUNT: usize = 40;
const DRAFT_ROUTE_TEXT: &str = "draft route body";
const NONBLANK_TEXT: &str = "hello";
const LOCAL_PROVIDER_ID: &str = "local";
const LOCAL_AGENT_NAME: &str = "Local agent";
const MODEL_ONE_ID: &str = "m1";
const MODEL_ONE_NAME: &str = "First";
const PERMISSION_UNRESTRICTED: &str = "unrestricted";
const LOCAL_MODES: [&str; 3] = ["ask_first", "accept_edits", "unrestricted"];
const STATUS_READY: &str = "ready";
const STATUS_DISABLED: &str = "disabled";
const STATUS_ERROR: &str = "error";
const ERROR_MESSAGE: &str = "wrong path";
const PROVIDERS_PAGE_ID: &str = "settings-page-providers";
const SEND_SELECTOR: &str = "composer-send";
const ROLE_BUTTON: &str = "Button";
const ROLE_COMPLEMENTARY: &str = "Complementary";
const WINDOW_MINIMIZE_ID: &str = "window-minimize";
const WINDOW_MAXIMIZE_ID: &str = "window-maximize";
const WINDOW_CLOSE_ID: &str = "window-close";
const PASTE_MACOS: &str = "cmd-v";
const PASTE_OTHER: &str = "ctrl-v";
const DRAFT_PLAIN_PASTE: &str = "plain words";
const DRAFT_HTML_PASTE: &str = "<b>plain words</b>";
const DRAFT_SECOND_PLAIN: &str = " **bold**";
const DRAFT_SECOND_HTML: &str = "<i>bold</i>";
const DRAFT_COMBINED_TEXT: &str = "plain words **bold**";
const THREAD_PLAIN_PASTE: &str = "thread plain";
const THREAD_HTML_PASTE: &str = "<h1>thread plain</h1>";
const NARROW_WINDOW_WIDTH: f32 = 600.0;
const NARROW_WINDOW_HEIGHT: f32 = 700.0;
const PIXEL_TOLERANCE: f32 = 1.0;
const CHECKED_AT: &str = "2027-01-01T00:00:00Z";
const POLL_STEP: Duration = Duration::from_secs(1);

const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

struct RecordingCreateCall {
    requests: Mutex<Vec<(String, CreateThreadInput)>>,
}

impl RecordingCreateCall {
    fn new() -> Self {
        Self {
            requests: Mutex::new(Vec::new()),
        }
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

fn draft(provider: Option<&str>, model: Option<&str>, mode: Option<&str>, text: &str) -> Draft {
    Draft {
        draft_id: DRAFT_ID.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms: 1,
        text: text.to_string(),
        configured_provider: provider.map(str::to_string),
        model: model.map(str::to_string),
        permission_mode: mode.map(str::to_string),
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn save_draft(dir: &TempDir, seeded: Draft) {
    let map = BTreeMap::from([(seeded.draft_id.clone(), seeded)]);
    FileStateStore::new(dir.path())
        .save_drafts(&map)
        .expect("save draft");
}

fn local_environment(status: &str, message: Option<&str>, enabled: bool) -> EnvironmentViewData {
    let record = json!({
        "provider_id": LOCAL_PROVIDER_ID,
        "status": status,
        "found": status == STATUS_READY,
        "version": null,
        "sign_in_status": "unknown",
        "message": message,
        "checked_at": CHECKED_AT,
        "models": [{"id": MODEL_ONE_ID, "name": MODEL_ONE_NAME, "default_flag": true}],
        "permission_modes": LOCAL_MODES
    });
    let settings = LocalAgentSettings {
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        enabled,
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

fn overflow_catalog() -> CatalogData {
    let threads = (0..OVERFLOW_THREAD_COUNT)
        .map(|index| {
            ThreadRow::plain(
                format!("thread-{index:02}"),
                PROJECT_ID,
                format!("{THREAD_TITLE_PREFIX}{index:02}"),
            )
        })
        .collect::<Vec<_>>();
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: PROJECT_TITLE.to_string(),
            workspace_root: String::new(),
            updated_at: CHECKED_AT.parse().ok(),
        }]
        .into(),
        threads: threads.into(),
    }
}

fn send_event(visual: &mut VisualTestContext, window: AnyWindowHandle, event: ShellEvent) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(event, Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
}

fn setup_draft(
    cx: &mut TestAppContext,
    name: &str,
    seeded: Draft,
    catalog: CatalogData,
    environment: EnvironmentViewData,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, name, move |dir| {
        save_draft(dir, seeded);
    });
    send_event(
        &mut visual,
        window,
        support::connected_snapshot(ENVIRONMENT_ID),
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(catalog, cx);
    });
    send_event(&mut visual, window, ShellEvent::Environment(environment));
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
    support::draw(&mut visual);
    (dir, window, visual)
}

fn route_of(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Route {
    with_main_view(visual, window, |view, _window, _cx| view.route().clone())
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect(selector);
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
    support::draw(visual);
}

fn bounds_left(bounds: Bounds<Pixels>) -> f32 {
    bounds.origin.x.as_f32()
}

fn bounds_right(bounds: Bounds<Pixels>) -> f32 {
    bounds.origin.x.as_f32() + bounds.size.width.as_f32()
}

fn assert_positive_bounds(
    visual: &mut VisualTestContext,
    selector: &'static str,
) -> Bounds<Pixels> {
    let bounds = visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing bounds for {selector}"));
    let width = bounds.size.width.as_f32();
    let height = bounds.size.height.as_f32();
    assert!(
        width > 0.0 && height > 0.0,
        "{selector} has non-positive size: width {width}, height {height}"
    );
    bounds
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

fn assert_send_disabled_with(tree: &str, reason: &str) {
    let desc = send_button_description(tree).expect("send button disabled description");
    assert!(
        desc.contains("Disabled"),
        "send button missing Disabled state: {desc:?}"
    );
    assert!(
        desc.contains(reason),
        "send button missing reason {reason:?}: {desc:?}"
    );
}

fn collect_sidebar_node_ids(nodes: &Map<String, Value>) -> BTreeSet<String> {
    let mut stack = nodes
        .iter()
        .filter_map(|(key, node)| {
            let role = node.pointer("/aria/role").and_then(Value::as_str);
            let label = node.pointer("/aria/label").and_then(Value::as_str);
            (role == Some(ROLE_COMPLEMENTARY) && label == Some(texts::SIDEBAR_ARIA_LABEL))
                .then(|| key.clone())
        })
        .collect::<Vec<_>>();
    let mut ids = BTreeSet::new();
    while let Some(key) = stack.pop() {
        if !ids.insert(key.clone()) {
            continue;
        }
        let Some(children) = nodes
            .get(&key)
            .and_then(|node| node.get("children"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        for child in children {
            if let Some(child_key) = child.as_str() {
                stack.push(child_key.to_string());
            }
        }
    }
    ids
}

fn is_chrome_button(id: &str, exclude_work_panel_toggle: bool) -> bool {
    matches!(
        id,
        SIDEBAR_TOGGLE_ID | WINDOW_MINIMIZE_ID | WINDOW_MAXIMIZE_ID | WINDOW_CLOSE_ID
    ) || (exclude_work_panel_toggle && id == WORK_PANEL_TOGGLE_ID)
}

fn collect_composer_buttons(tree: &str, exclude_work_panel_toggle: bool) -> BTreeSet<String> {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree json");
    let nodes = root
        .get("nodes")
        .and_then(Value::as_object)
        .expect("a11y nodes map");
    let sidebar_ids = collect_sidebar_node_ids(nodes);
    assert!(
        !sidebar_ids.is_empty(),
        "sidebar node missing from a11y tree"
    );
    nodes
        .iter()
        .filter(|(key, _)| !sidebar_ids.contains(*key))
        .filter_map(|(_, node)| {
            if node.pointer("/aria/role").and_then(Value::as_str) != Some(ROLE_BUTTON) {
                return None;
            }
            let raw_id = node.get("element_id").and_then(Value::as_str)?;
            let id = support::normalize_element_id(raw_id);
            (!is_chrome_button(id, exclude_work_panel_toggle)).then(|| id.to_string())
        })
        .collect()
}

fn paste_shortcut() -> &'static str {
    match Platform::current() {
        Platform::MacOs => PASTE_MACOS,
        Platform::Other => PASTE_OTHER,
    }
}

fn paste_via_shortcut(visual: &mut VisualTestContext, item: ClipboardItem) {
    visual.update(|_window, cx| {
        cx.write_to_clipboard(item);
    });
    support::press(visual, paste_shortcut());
    support::draw(visual);
}

fn paste_directly(visual: &mut VisualTestContext, window: AnyWindowHandle, item: ClipboardItem) {
    with_main_view(visual, window, |view, window, cx| {
        let composer = view.composer_view().expect("composer view");
        let field = composer.read_with(cx, |composer, _| composer.field().clone());
        field.update(cx, |field, cx| {
            EntityInputHandler::paste(field, item, window, cx);
        });
    });
    support::draw(visual);
}

fn wait_create_calls(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingCreateCall>,
    count: usize,
) -> Vec<(String, CreateThreadInput)> {
    let call_for_wait = Arc::clone(call);
    let ready = wait_for(|| {
        with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(POLL_STEP, cx);
        });
        call_for_wait.requests().len() >= count
    });
    assert!(ready, "create thread call arrives");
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

fn assert_sidebar_and_draft_bounds(visual: &mut VisualTestContext) {
    let sidebar = assert_positive_bounds(visual, SIDEBAR_PANEL_ID);
    assert_positive_bounds(visual, SIDEBAR_HEADER_ID);
    assert_positive_bounds(visual, SIDEBAR_LIST_ID);
    assert_positive_bounds(visual, SIDEBAR_FOOTER_ID);
    assert_positive_bounds(visual, SIDEBAR_NEW_THREAD_ID);
    assert_positive_bounds(visual, SIDEBAR_SETTINGS_ID);
    let draft_view = assert_positive_bounds(visual, DRAFT_VIEW_ID);
    assert_positive_bounds(visual, DRAFT_HEADING_ID);
    assert_positive_bounds(visual, DRAFT_COMPOSER_ID);
    let sidebar_right = bounds_right(sidebar);
    let draft_left = bounds_left(draft_view);
    assert!(
        sidebar_right <= draft_left + PIXEL_TOLERANCE,
        "sidebar right {sidebar_right} overlaps draft left {draft_left} (tolerance {PIXEL_TOLERANCE})"
    );
}

fn assert_image_paste_ignored(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    expected_text: &str,
) {
    let image = Image::from_bytes(ImageFormat::Png, PNG_1X1.to_vec());
    paste_via_shortcut(visual, ClipboardItem::new_image(&image));
    paste_directly(visual, window, ClipboardItem::new_image(&image));
    assert_eq!(
        composer_text(visual, window).as_deref(),
        Some(expected_text)
    );
}

// Draft route names one draft id and shows the sidebar beside draft content. Spec 10 A1, B2.
#[gpui::test]
fn b2_a1_draft_route_shows_sidebar_and_draft_content(cx: &mut TestAppContext) {
    let seeded = draft(
        Some(LOCAL_PROVIDER_ID),
        Some(MODEL_ONE_ID),
        Some(PERMISSION_UNRESTRICTED),
        DRAFT_ROUTE_TEXT,
    );
    let (_dir, window, mut visual) = setup_draft(
        cx,
        "draft-route-sidebar",
        seeded,
        overflow_catalog(),
        local_environment(STATUS_READY, None, true),
    );
    let expected_route = Route::Draft {
        draft_id: DRAFT_ID.to_string(),
    };
    assert_eq!(route_of(&mut visual, window), expected_route);
    assert_sidebar_and_draft_bounds(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::SIDEBAR_ARIA_LABEL));
    assert!(tree.contains(THREAD_TITLE_PREFIX));
    assert!(tree.contains(PROJECT_TITLE));
    assert!(tree.contains(DRAFT_ROUTE_TEXT));
    visual.simulate_resize(size(px(NARROW_WINDOW_WIDTH), px(NARROW_WINDOW_HEIGHT)));
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    click(&mut visual, SIDEBAR_TOGGLE_ID);
    assert_positive_bounds(&mut visual, SIDEBAR_PANEL_ID);
    assert_eq!(route_of(&mut visual, window), expected_route);
    assert_positive_bounds(&mut visual, DRAFT_VIEW_ID);
}

// Disabled local agent shows chooser settings control and opens providers page. Spec 10 A4, B10, E4.
#[gpui::test]
fn b10_e4_a4_provider_settings_control_opens_providers_page(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = setup_draft(
        cx,
        "draft-disabled-provider",
        draft(None, None, None, NONBLANK_TEXT),
        live_catalog(&[]),
        local_environment(STATUS_DISABLED, None, false),
    );
    assert!(
        visual
            .debug_bounds(chooser_texts::AGENT_NOTICE_ID)
            .is_none()
    );
    let tree = support::a11y_tree(&mut visual);
    assert_send_disabled_with(&tree, composer_texts::SEND_DISABLED_PROVIDER);
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_SETTINGS_ID)
            .is_some()
    );
    click(&mut visual, chooser_texts::CHOOSER_SETTINGS_ID);
    assert_positive_bounds(&mut visual, PROVIDERS_PAGE_ID);
    let page_tree = support::a11y_tree(&mut visual);
    assert!(page_tree.contains(providers_texts::FORM_HEADING));
    assert!(page_tree.contains(providers_texts::EXECUTABLE_LABEL));
    assert!(page_tree.contains(providers_texts::ENABLED_LABEL));
}

// Error local agent chooser settings control opens providers page. Spec 10 A4, B10, B84.
#[gpui::test]
fn b10_b84_a4_error_agent_chooser_settings_opens_providers_page(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = setup_draft(
        cx,
        "draft-error-provider",
        draft(None, None, None, NONBLANK_TEXT),
        live_catalog(&[]),
        local_environment(STATUS_ERROR, Some(ERROR_MESSAGE), true),
    );
    assert_positive_bounds(&mut visual, chooser_texts::CHOOSER_SETTINGS_ID);
    click(&mut visual, chooser_texts::CHOOSER_SETTINGS_ID);
    assert_positive_bounds(&mut visual, PROVIDERS_PAGE_ID);
    let page_tree = support::a11y_tree(&mut visual);
    assert!(page_tree.contains(providers_texts::FORM_HEADING));
    assert!(page_tree.contains(providers_texts::EXECUTABLE_LABEL));
}

fn formatted_clipboard(plain: &str, html: &str) -> ClipboardItem {
    ClipboardItem::new_string_with_metadata(plain.to_string(), html.to_string())
}

fn assert_composer_buttons(
    visual: &mut VisualTestContext,
    exclude_work_panel_toggle: bool,
    expected_ids: &[&str],
) {
    let expected = expected_ids
        .iter()
        .map(|id| (*id).to_string())
        .collect::<BTreeSet<_>>();
    let actual = collect_composer_buttons(&support::a11y_tree(visual), exclude_work_panel_toggle);
    assert_eq!(actual, expected);
}

fn assert_composer_text(visual: &mut VisualTestContext, window: AnyWindowHandle, expected: &str) {
    assert_eq!(composer_text(visual, window).as_deref(), Some(expected));
}

// Draft composer strips formatting and ignores images on paste. Spec 10 A6, B16.
#[gpui::test]
fn b16_a6_draft_composer_takes_plain_text_only_on_formatted_and_image_paste(
    cx: &mut TestAppContext,
) {
    let seeded = draft(
        Some(LOCAL_PROVIDER_ID),
        Some(MODEL_ONE_ID),
        Some(PERMISSION_UNRESTRICTED),
        "",
    );
    let (_dir, window, mut visual) = setup_draft(
        cx,
        "draft-plain-text",
        seeded,
        live_catalog(&[]),
        local_environment(STATUS_READY, None, true),
    );
    let call = Arc::new(RecordingCreateCall::new());
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_create_thread_call(call.clone());
    });
    paste_via_shortcut(
        &mut visual,
        formatted_clipboard(DRAFT_PLAIN_PASTE, DRAFT_HTML_PASTE),
    );
    assert_composer_text(&mut visual, window, DRAFT_PLAIN_PASTE);
    paste_directly(
        &mut visual,
        window,
        formatted_clipboard(DRAFT_SECOND_PLAIN, DRAFT_SECOND_HTML),
    );
    assert_composer_text(&mut visual, window, DRAFT_COMBINED_TEXT);
    assert_image_paste_ignored(&mut visual, window, DRAFT_COMBINED_TEXT);
    assert_composer_buttons(
        &mut visual,
        false,
        &[
            chooser_texts::CHOOSER_CONTROL_ID,
            SEND_SELECTOR,
            chooser_texts::MODE_CONTROL_ID,
        ],
    );
    support::press(&mut visual, "enter");
    let requests = wait_create_calls(&mut visual, window, &call, 1);
    let first_message = requests[0].1.first_message.as_ref().expect("first message");
    assert_eq!(first_message.text, DRAFT_COMBINED_TEXT);
}

// Thread composer strips formatting and ignores images on paste. Spec 10 A6, B16.
#[gpui::test]
fn b16_a6_thread_composer_takes_plain_text_only_on_formatted_and_image_paste(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual) = open_window(cx, "thread-plain-text", |_| {});
    setup_thread(&mut visual, window, thread_projection());
    send_event(
        &mut visual,
        window,
        ShellEvent::Environment(local_environment(STATUS_READY, None, true)),
    );
    support::activate(&mut visual);
    support::draw(&mut visual);
    assert!(composer_focused(&mut visual, window));
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    paste_via_shortcut(
        &mut visual,
        formatted_clipboard(THREAD_PLAIN_PASTE, THREAD_HTML_PASTE),
    );
    assert_composer_text(&mut visual, window, THREAD_PLAIN_PASTE);
    assert_image_paste_ignored(&mut visual, window, THREAD_PLAIN_PASTE);
    assert_composer_buttons(
        &mut visual,
        true,
        &[chooser_texts::CHOOSER_CONTROL_ID, SEND_SELECTOR],
    );
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    assert_eq!(requests[0].1.text, THREAD_PLAIN_PASTE);
}
