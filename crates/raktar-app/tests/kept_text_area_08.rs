mod support;

use support::agent::{agent_environment, apply_environment};
use support::composer::*;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::composer_host::CreateThreadCall;
use raktar_app::route_view::Route;
use raktar_app::thread_list_view::SIDEBAR_NEW_THREAD_ID;
use raktar_client::{CreateThreadInput, CreateThreadReply};
use serde_json::{Value, json};

const TEST_NAME: &str = "kept-08-first-send-history";
const AGENT_READY_STATUS: &str = "ready";
const AGENT_MODEL_COUNT: usize = 2;
const FIRST_MESSAGE_TEXT: &str = "first message";
const EXPECTED_HISTORY_LEN: usize = 3;
const POLL_STEP: Duration = Duration::from_secs(1);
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

fn history_entries(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Vec<Route> {
    with_main_view(visual, window, |view, _window, _cx| {
        view.route_history()
            .entries()
            .into_iter()
            .cloned()
            .collect()
    })
}

fn click_new_thread(visual: &mut VisualTestContext) {
    let button = visual
        .debug_bounds(SIDEBAR_NEW_THREAD_ID)
        .expect("new thread control");
    visual.simulate_click(button.center(), Modifiers::none());
    support::draw(visual);
    support::draw(visual);
}

fn wait_create_call(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingCreateCall>,
) -> (String, CreateThreadInput) {
    let call_for_wait = Arc::clone(call);
    let ready = wait_for(|| {
        with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(POLL_STEP, cx);
        });
        !call_for_wait.requests().is_empty()
    });
    assert!(ready, "create thread call arrives");
    call.requests()[0].clone()
}

fn message_item(thread_id: &str, message_id: &str, text: &str) -> Value {
    json!({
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
    })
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
            "items": [message_item(&thread_id, &message_id, text)]
        }),
        repeat: false,
    }
}

fn open_connected_thread(cx: &mut TestAppContext) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, TEST_NAME, |_| {});
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    apply_environment(
        &mut visual,
        window,
        agent_environment(AGENT_READY_STATUS, AGENT_MODEL_COUNT),
    );
    // Open the thread route before the live catalog so home keeps its entry instead of starting a draft.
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

fn open_new_draft_from_thread(visual: &mut VisualTestContext, window: AnyWindowHandle) -> String {
    click_new_thread(visual);
    match with_main_view(visual, window, |view, _window, _cx| view.route().clone()) {
        Route::Draft { draft_id } => draft_id,
        other => panic!("expected draft route, got {other:?}"),
    }
}

fn send_first_message(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingCreateCall>,
) -> String {
    visual.simulate_input(FIRST_MESSAGE_TEXT);
    support::draw(visual);
    support::press(visual, "enter");
    let (command_id, input) = wait_create_call(visual, window, call);
    let new_thread_id = input.thread_id.clone().expect("new thread id");
    let reply = reply_for(&input, FIRST_MESSAGE_TEXT);
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_create_thread_result(&command_id, Ok(reply), cx);
    });
    support::draw(visual);
    new_thread_id
}

// First send replaces the open draft entry in route history. 08 A21, B37, B38, 10 B30.
#[gpui::test]
fn a21_b37_b38_first_send_replaces_draft_in_route_history(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_connected_thread(cx);
    let draft_id = open_new_draft_from_thread(&mut visual, window);
    let before = history_entries(&mut visual, window);
    assert_eq!(before.len(), EXPECTED_HISTORY_LEN);
    assert_eq!(
        before,
        vec![
            Route::Home,
            thread_route(THREAD_ID),
            Route::Draft {
                draft_id: draft_id.clone(),
            },
        ]
    );
    let call = Arc::new(RecordingCreateCall::new());
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_create_thread_call(call.clone());
    });
    let new_thread_id = send_first_message(&mut visual, window, &call);
    let expected_route = Route::Thread {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: new_thread_id,
    };
    let current = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.route().clone()
    });
    assert_eq!(current, expected_route);
    let after = history_entries(&mut visual, window);
    assert_eq!(after.len(), EXPECTED_HISTORY_LEN);
    assert_eq!(
        after,
        vec![Route::Home, thread_route(THREAD_ID), expected_route]
    );
    assert!(!after.contains(&Route::Draft { draft_id }));
}
