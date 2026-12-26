mod support;

use support::agent::{agent_environment, apply_environment};
use support::composer::*;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::composer_host::CreateThreadCall;
use raktar_app::composer_texts;
use raktar_app::first_send_texts;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::local_state::Draft;
use raktar_app::route_view::Route;
use raktar_app::send_machine::SendState;
use raktar_app::shell_runner::{ShellEvent, ShellSnapshot};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::texts;
use raktar_app::thread_list_view::SIDEBAR_NEW_THREAD_ID;
use raktar_client::{
    ClientError, ConnectionState, ConnectionUpdate, CreateThreadInput, CreateThreadReply,
    FailureReason,
};
use serde_json::{Value, json};

const AGENT_READY_STATUS: &str = "ready";
const AGENT_MODEL_COUNT: usize = 2;
const PROJECT_TITLE: &str = "Harbor Notes";
const DRAFT_NOTE_TEXT: &str = "draft note";
const KEEP_DRAFT_TEXT: &str = "keep draft text";
const GONE_PROJECT_ID: &str = "gone-project";
const GONE_DRAFT_ID: &str = "draft-gone";
const GONE_DRAFT_TEXT: &str = "keep gone draft";
const WAITING_DRAFT_ID: &str = "draft-waiting";
const WAITING_DRAFT_TEXT: &str = "waiting first send";
const PROJECT_MISSING_NOTICE_ID: &str = "draft-project-missing";
const BANNER_SELECTOR: &str = "standing-notice";
const SEND_SELECTOR: &str = "composer-send";
const EARLY_BOX_SELECTOR: &str = "timeline-early-box";
const FIRST_NOTICE_SELECTOR: &str = "notice-item-0";
const ROLE_BUTTON: &str = "Button";
const DEFAULT_PERMISSION_MODE: &str = "unrestricted";
const RECONNECT_BEFORE_BANNER: Duration = Duration::from_millis(1999);
const RECONNECT_AT_BANNER: Duration = Duration::from_millis(2000);
const FAILED_START: Duration = Duration::from_secs(3);
const WAIT_POLL_STEP: Duration = Duration::from_secs(1);
const WAIT_POLL_10S: Duration = Duration::from_secs(10);
const WAIT_POLL_60S: Duration = Duration::from_secs(60);
const WAIT_POLL_70S: Duration = Duration::from_secs(70);
const REPLY_CURSOR: i64 = 1;
const REPLY_RUN_ID: &str = "r1";
const REPLY_TIME: &str = "2026-12-23T18:00:00Z";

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

fn saved_draft(draft_id: &str, project_id: &str, text: &str) -> Draft {
    Draft {
        draft_id: draft_id.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: project_id.to_string(),
        created_at_ms: 1,
        text: text.to_string(),
        configured_provider: None,
        model: None,
        permission_mode: Some(DEFAULT_PERMISSION_MODE.to_string()),
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn failed_snapshot() -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Failed,
        failure: Some(ClientError::protocol_with(
            FailureReason::EnvironmentMismatch,
            "environment mismatch",
        )),
        retry_delay: None,
        address_generation: 0,
        identity: Some(ENVIRONMENT_ID.to_string()),
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    })
}

fn open_connected_window(
    cx: &mut TestAppContext,
    name: &str,
    prepare: impl FnOnce(&TempDir),
    threads: &[&str],
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, name, prepare);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    apply_environment(
        &mut visual,
        window,
        agent_environment(AGENT_READY_STATUS, AGENT_MODEL_COUNT),
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(live_catalog(threads), cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn open_draft(visual: &mut VisualTestContext, window: AnyWindowHandle, draft_id: &str) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(
            Route::Draft {
                draft_id: draft_id.to_string(),
            },
            window,
            cx,
        );
    });
    support::activate(visual);
    support::draw(visual);
}

fn attach_create_call(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
) -> Arc<RecordingCreateCall> {
    let call = Arc::new(RecordingCreateCall::new());
    with_main_view(visual, window, |view, _window, _cx| {
        view.set_create_thread_call(call.clone());
    });
    call
}

fn click_id(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
    support::draw(visual);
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
        "missing Disabled state: {desc:?}"
    );
    assert!(desc.contains(reason), "missing reason {reason:?}: {desc:?}");
}

fn focus_composer(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        if let Some(composer) = view.composer_view() {
            composer.update(cx, |composer, cx| composer.focus(window, cx));
        }
    });
    support::draw(visual);
}

fn assert_draft_send_blocked(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingCreateCall>,
    draft_id: &str,
    expected_text: &str,
) {
    focus_composer(visual, window);
    assert!(composer_focused(visual, window));
    support::press(visual, "enter");
    support::draw(visual);
    click_id(visual, SEND_SELECTOR);
    assert!(call.requests().is_empty());
    let state = with_main_view(visual, window, |view, _window, _cx| {
        view.draft_send_state(draft_id)
    });
    assert_eq!(state, SendState::Idle);
    assert_eq!(
        composer_text(visual, window).as_deref(),
        Some(expected_text)
    );
}

fn wait_create_call(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingCreateCall>,
) -> (String, CreateThreadInput) {
    let call_for_wait = Arc::clone(call);
    let ready = wait_for(|| {
        with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(WAIT_POLL_STEP, cx);
        });
        !call_for_wait.requests().is_empty()
    });
    assert!(ready, "create thread call arrives");
    call.requests()[0].clone()
}

fn reply_for(input: &CreateThreadInput, text: &str) -> CreateThreadReply {
    let thread_id = input.thread_id.clone().expect("thread id");
    let message_id = input
        .first_message
        .as_ref()
        .and_then(|message| message.message_id.clone())
        .expect("message id");
    CreateThreadReply {
        cursor: REPLY_CURSOR,
        thread_id: thread_id.clone(),
        projection: json!({
            "thread": {"thread_id": thread_id, "title": text},
            "runs": [{"run_id": REPLY_RUN_ID, "status": "running"}],
            "items": [{
                "item_id": message_id,
                "thread_id": thread_id,
                "run_id": REPLY_RUN_ID,
                "ordinal": 1,
                "type": "message",
                "status": "completed",
                "body": {
                    "role": "user",
                    "maker": "user",
                    "text": text,
                    "created_at": REPLY_TIME
                },
                "updated_at": REPLY_TIME
            }]
        }),
        repeat: false,
    }
}

fn assert_waiting_early_row(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    draft_id: &str,
    message_id: &str,
) {
    let route = with_main_view(visual, window, |view, _window, _cx| view.route().clone());
    assert_eq!(
        route,
        Route::Draft {
            draft_id: draft_id.to_string(),
        }
    );
    let state = with_main_view(visual, window, |view, _window, _cx| {
        view.draft_send_state(draft_id)
    });
    assert!(matches!(state, SendState::Sent(_)));
    let early = with_main_view(visual, window, |view, _window, cx| {
        view.timeline_early_message_id(cx)
    });
    assert_eq!(early.as_deref(), Some(message_id));
    let row_selector = format!("timeline-row-{message_id}");
    assert!(support::bounds_of(visual, &row_selector).is_some());
    assert!(visual.debug_bounds(EARLY_BOX_SELECTOR).is_some());
    let notices = with_main_view(visual, window, |view, _window, cx| view.notice_ids(cx));
    assert!(notices.is_empty());
    assert!(visual.debug_bounds(FIRST_NOTICE_SELECTOR).is_none());
}

fn open_new_draft_from_thread(visual: &mut VisualTestContext, window: AnyWindowHandle) -> String {
    click_id(visual, SIDEBAR_NEW_THREAD_ID);
    match with_main_view(visual, window, |view, _window, _cx| view.route().clone()) {
        Route::Draft { draft_id } => draft_id,
        other => panic!("expected draft route, got {other:?}"),
    }
}

fn assert_saved_new_draft(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    dir: &TempDir,
    draft_id: &str,
) {
    let saved = wait_for(|| {
        settle_poll(visual, window);
        FileStateStore::new(dir.path())
            .load_state()
            .drafts
            .get(draft_id)
            .is_some_and(|item| item.text == DRAFT_NOTE_TEXT)
    });
    assert!(saved, "draft note saved to disk");
    let stored = FileStateStore::new(dir.path()).load_state();
    let draft = stored.drafts.get(draft_id).expect("saved draft");
    assert_eq!(draft.project_id, PROJECT_ID);
    assert_eq!(draft.environment_id, ENVIRONMENT_ID);
    assert_eq!(draft.promotion_target, None);
    assert_eq!(draft.first_message_id, None);
}

fn open_connected_thread_window(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, name, |_| {});
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    apply_environment(
        &mut visual,
        window,
        agent_environment(AGENT_READY_STATUS, AGENT_MODEL_COUNT),
    );
    open_thread(
        &mut visual,
        window,
        THREAD_ID,
        json!({"runs": [], "items": []}),
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(live_catalog(&[THREAD_ID]), cx);
    });
    support::activate(&mut visual);
    support::draw(&mut visual);
    (dir, window, visual)
}

// New draft starts without promotion state and sends no command. 10 A1, B1, B4.
#[gpui::test]
fn a1_b1_b4_new_draft_has_no_promotion_target_and_sends_no_command(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_connected_thread_window(cx, "kept-10-new-draft");
    let create_call = attach_create_call(&mut visual, window);
    let send_call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(send_call.clone());
    });
    let draft_id = open_new_draft_from_thread(&mut visual, window);
    let top = with_main_view(&mut visual, window, |view, _window, cx| {
        view.top_bar_content(cx)
    });
    assert_eq!(top.project_title.as_deref(), Some(PROJECT_TITLE));
    assert_eq!(
        top.thread_title.as_deref(),
        Some(texts::DRAFT_NEW_THREAD_TEXT)
    );
    assert!(create_call.requests().is_empty());
    assert!(send_call.requests().is_empty());
    visual.simulate_input(DRAFT_NOTE_TEXT);
    support::draw(&mut visual);
    assert_saved_new_draft(&mut visual, window, &dir, &draft_id);
    assert!(create_call.requests().is_empty());
    assert!(send_call.requests().is_empty());
}

// Disconnected filled draft delays reconnecting banner, shows failed banner at once, and keeps text. 10 A6, E9, 14 B9.
#[gpui::test]
fn a6_e9_disconnected_filled_draft_shows_banner_blocks_send_and_keeps_text(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_connected_thread_window(cx, "kept-10-disconnected-draft");
    let call = attach_create_call(&mut visual, window);
    let draft_id = open_new_draft_from_thread(&mut visual, window);
    visual.simulate_input(KEEP_DRAFT_TEXT);
    support::draw(&mut visual);
    check_reconnecting_banner(&mut visual, window, &call, &draft_id);
    check_failed_banner(&mut visual, window, &call, &draft_id);
}

fn check_reconnecting_banner(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingCreateCall>,
    draft_id: &str,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(reconnecting_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
    assert!(visual.debug_bounds(BANNER_SELECTOR).is_none());
    assert_send_disabled_with(
        &support::a11y_tree(visual),
        composer_texts::SEND_DISABLED_CONNECTION,
    );
    assert_draft_send_blocked(visual, window, call, draft_id, KEEP_DRAFT_TEXT);
    with_main_view(visual, window, |view, _window, cx| {
        view.poll_at(RECONNECT_BEFORE_BANNER, cx);
    });
    support::draw(visual);
    assert!(visual.debug_bounds(BANNER_SELECTOR).is_none());
    assert_send_disabled_with(
        &support::a11y_tree(visual),
        composer_texts::SEND_DISABLED_CONNECTION,
    );
    assert_draft_send_blocked(visual, window, call, draft_id, KEEP_DRAFT_TEXT);
    with_main_view(visual, window, |view, _window, cx| {
        view.poll_at(RECONNECT_AT_BANNER, cx);
    });
    support::draw(visual);
    assert!(visual.debug_bounds(BANNER_SELECTOR).is_some());
    let tree = support::a11y_tree(visual);
    assert!(tree.contains("Reconnecting"));
    assert_send_disabled_with(&tree, composer_texts::SEND_DISABLED_CONNECTION);
    assert_draft_send_blocked(visual, window, call, draft_id, KEEP_DRAFT_TEXT);
}

fn check_failed_banner(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingCreateCall>,
    draft_id: &str,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), FAILED_START, cx);
        view.poll_at(FAILED_START, cx);
    });
    support::draw(visual);
    assert!(visual.debug_bounds(BANNER_SELECTOR).is_none());
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(failed_snapshot(), FAILED_START, cx);
        view.poll_at(FAILED_START, cx);
    });
    support::draw(visual);
    assert!(visual.debug_bounds(BANNER_SELECTOR).is_some());
    let tree = support::a11y_tree(visual);
    assert!(tree.contains("Failed"));
    assert_send_disabled_with(&tree, composer_texts::SEND_DISABLED_CONNECTION);
    assert_draft_send_blocked(visual, window, call, draft_id, KEEP_DRAFT_TEXT);
    let route = with_main_view(visual, window, |view, _window, _cx| view.route().clone());
    assert_eq!(
        route,
        Route::Draft {
            draft_id: draft_id.to_string(),
        }
    );
}

fn assert_gone_draft_kept(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    dir: &TempDir,
    call: &Arc<RecordingCreateCall>,
) {
    assert!(call.requests().is_empty());
    let state = with_main_view(visual, window, |view, _window, _cx| {
        view.draft_send_state(GONE_DRAFT_ID)
    });
    assert_eq!(state, SendState::Idle);
    let route = with_main_view(visual, window, |view, _window, _cx| view.route().clone());
    assert_eq!(
        route,
        Route::Draft {
            draft_id: GONE_DRAFT_ID.to_string(),
        }
    );
    assert_eq!(
        composer_text(visual, window).as_deref(),
        Some(GONE_DRAFT_TEXT)
    );
    let stored = FileStateStore::new(dir.path()).load_state();
    let draft = stored.drafts.get(GONE_DRAFT_ID).expect("kept draft");
    assert_eq!(draft.text, GONE_DRAFT_TEXT);
    assert_eq!(draft.promotion_target, None);
}

// Draft for a missing project shows a notice on first send and stays saved. 10 A6, E5.
#[gpui::test]
fn a6_e5_gone_project_draft_first_send_shows_notice_sends_nothing_and_keeps_draft(
    cx: &mut TestAppContext,
) {
    let seeded = saved_draft(GONE_DRAFT_ID, GONE_PROJECT_ID, GONE_DRAFT_TEXT);
    let (dir, window, mut visual) = open_connected_window(
        cx,
        "kept-10-gone-project",
        move |dir| {
            let drafts = BTreeMap::from([(GONE_DRAFT_ID.to_string(), seeded)]);
            FileStateStore::new(dir.path())
                .save_drafts(&drafts)
                .expect("save draft");
        },
        &[],
    );
    let call = attach_create_call(&mut visual, window);
    open_draft(&mut visual, window, GONE_DRAFT_ID);
    assert_send_disabled_with(
        &support::a11y_tree(&mut visual),
        composer_texts::SEND_DISABLED_PROJECT,
    );
    assert!(composer_focused(&mut visual, window));
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let notices = with_main_view(&mut visual, window, |view, _window, cx| view.notice_ids(cx));
    assert!(notices.iter().any(|id| id == PROJECT_MISSING_NOTICE_ID));
    assert!(
        support::a11y_tree(&mut visual).contains(first_send_texts::DRAFT_PROJECT_UNAVAILABLE_TEXT)
    );
    click_id(&mut visual, SEND_SELECTOR);
    assert_gone_draft_kept(&mut visual, window, &dir, &call);
}

fn assert_draft_accepted_and_removed(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    dir: &TempDir,
    draft_id: &str,
    command_id: &str,
    input: &CreateThreadInput,
    text: &str,
) {
    let thread_id = input.thread_id.clone().expect("thread id");
    let reply = reply_for(input, text);
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_create_thread_result(command_id, Ok(reply), cx);
    });
    support::draw(visual);
    let route = with_main_view(visual, window, |view, _window, _cx| view.route().clone());
    assert_eq!(
        route,
        Route::Thread {
            environment_id: ENVIRONMENT_ID.to_string(),
            thread_id,
        }
    );
    let early = with_main_view(visual, window, |view, _window, cx| {
        view.timeline_early_message_id(cx)
    });
    assert_eq!(early, None);
    let removed = wait_for(|| {
        settle_poll(visual, window);
        !FileStateStore::new(dir.path())
            .load_state()
            .drafts
            .contains_key(draft_id)
    });
    assert!(removed, "draft leaves state store after acceptance");
}

// Waiting first send keeps the early row and shows no notice past 70 seconds. 10 A23, B86.
#[gpui::test]
fn a23_b86_waiting_first_send_shows_early_row_and_no_notice_past_70_seconds(
    cx: &mut TestAppContext,
) {
    let seeded = saved_draft(WAITING_DRAFT_ID, PROJECT_ID, WAITING_DRAFT_TEXT);
    let (dir, window, mut visual) = open_connected_window(
        cx,
        "kept-10-waiting-first-send",
        move |dir| {
            let drafts = BTreeMap::from([(WAITING_DRAFT_ID.to_string(), seeded)]);
            FileStateStore::new(dir.path())
                .save_drafts(&drafts)
                .expect("save draft");
        },
        &[],
    );
    let call = attach_create_call(&mut visual, window);
    open_draft(&mut visual, window, WAITING_DRAFT_ID);
    support::press(&mut visual, "enter");
    let (command_id, input) = wait_create_call(&mut visual, window, &call);
    let message_id = input
        .first_message
        .as_ref()
        .and_then(|message| message.message_id.clone())
        .expect("message id");
    for elapsed in [WAIT_POLL_10S, WAIT_POLL_60S, WAIT_POLL_70S] {
        with_main_view(&mut visual, window, |view, _window, cx| {
            view.poll_at(elapsed, cx);
        });
        support::draw(&mut visual);
    }
    assert_waiting_early_row(&mut visual, window, WAITING_DRAFT_ID, &message_id);
    assert_draft_accepted_and_removed(
        &mut visual,
        window,
        &dir,
        WAITING_DRAFT_ID,
        &command_id,
        &input,
        WAITING_DRAFT_TEXT,
    );
}
