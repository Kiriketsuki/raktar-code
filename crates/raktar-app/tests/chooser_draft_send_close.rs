//! Window tests that close an open list when a draft starts to send.
//! Spec 10 B28, B31, B86 and B91.

mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext, px, size};
use raktar_app::chooser_texts;
use raktar_app::composer_host::CreateThreadCall;
use raktar_app::composer_view::ComposerEvent;
use raktar_app::local_state::Draft;
use raktar_app::route_view::Route;
use raktar_app::send_machine::SendState;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_client::CreateThreadInput;
use support::agent::agent_environment;
use support::composer::{
    ENVIRONMENT_ID, PROJECT_ID, TempDir, composer_focused, connected_snapshot, live_catalog,
    open_window, wait_for, with_main_view,
};

const DRAFT_ID: &str = "draft-1";
const DRAFT_TEXT: &str = "hello";
const PROVIDER_ID: &str = "local";
const MODEL_ID: &str = "m0";
const MODEL_COUNT: usize = 4;
const CREATED_AT_MS: i64 = 1;
const WINDOW_WIDTH: f32 = 1200.0;
const WINDOW_HEIGHT: f32 = 600.0;
const SETTLE_DRAWS: usize = 3;
const POLL_STEP: Duration = Duration::from_secs(1);
const EXPECTED_REQUESTS: usize = 1;

struct RecordingCreateCall {
    requests: Mutex<Vec<CreateThreadInput>>,
}

impl RecordingCreateCall {
    fn new() -> Self {
        Self {
            requests: Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<CreateThreadInput> {
        self.requests.lock().expect("requests lock").clone()
    }
}

impl CreateThreadCall for RecordingCreateCall {
    fn start_create_thread(&self, _command_id: String, input: CreateThreadInput) {
        self.requests.lock().expect("requests lock").push(input);
    }
}

struct DraftSession {
    _dir: TempDir,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    call: Arc<RecordingCreateCall>,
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

fn open_parts_empty(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main_view(visual, window, |view, _window, cx| {
        view.open_parts().read_with(cx, |parts, _| parts.is_empty())
    })
}

fn wait_create_calls(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingCreateCall>,
) -> Vec<CreateThreadInput> {
    let call_for_wait = Arc::clone(call);
    let ready = wait_for(|| {
        with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(POLL_STEP, cx);
        });
        call_for_wait.requests().len() >= EXPECTED_REQUESTS
    });
    assert!(ready, "create thread call starts");
    call.requests()
}

fn sample_draft() -> Draft {
    Draft {
        draft_id: DRAFT_ID.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms: CREATED_AT_MS,
        text: DRAFT_TEXT.to_string(),
        configured_provider: Some(PROVIDER_ID.to_string()),
        model: Some(MODEL_ID.to_string()),
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn setup_draft_with_open_list(
    cx: &mut TestAppContext,
    name: &str,
    control_selector: &'static str,
) -> DraftSession {
    let (dir, window, mut visual) = open_window(cx, name, |dir| {
        let drafts = BTreeMap::from([(DRAFT_ID.to_string(), sample_draft())]);
        FileStateStore::new(dir.path())
            .save_drafts(&drafts)
            .expect("save drafts");
    });
    let call = Arc::new(RecordingCreateCall::new());
    visual.simulate_resize(size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.set_create_thread_call(call.clone());
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.apply_catalog_data(live_catalog(&[]), cx);
    });
    support::agent::apply_environment(&mut visual, window, agent_environment("ready", MODEL_COUNT));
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
    click(&mut visual, control_selector);
    DraftSession {
        _dir: dir,
        window,
        visual,
        call,
    }
}

fn assert_list_closed_after_send(
    session: &mut DraftSession,
    list_selector: &'static str,
    requests: &[CreateThreadInput],
) {
    assert!(
        session.visual.debug_bounds(list_selector).is_none(),
        "list closes when draft starts to send"
    );
    assert!(
        open_parts_empty(&mut session.visual, session.window),
        "open parts is empty after close"
    );
    assert!(
        composer_focused(&mut session.visual, session.window),
        "composer regains focus after close"
    );
    let send_state = with_main_view(&mut session.visual, session.window, |view, _window, _cx| {
        view.draft_send_state(DRAFT_ID)
    });
    assert!(
        matches!(send_state, SendState::Sent(_)),
        "draft stays in promoting send state"
    );
    assert_eq!(requests.len(), EXPECTED_REQUESTS);
    let text = requests[0]
        .first_message
        .as_ref()
        .map(|message| message.text.as_str());
    assert_eq!(text, Some(DRAFT_TEXT));
}

fn assert_draft_send_closes_list(
    cx: &mut TestAppContext,
    name: &str,
    control_selector: &'static str,
    list_selector: &'static str,
) {
    let mut session = setup_draft_with_open_list(cx, name, control_selector);
    assert!(
        session.visual.debug_bounds(list_selector).is_some(),
        "list is open before send"
    );
    assert!(
        !composer_focused(&mut session.visual, session.window),
        "popup holds focus before send"
    );
    assert!(
        !open_parts_empty(&mut session.visual, session.window),
        "open parts records the list"
    );
    with_main_view(&mut session.visual, session.window, |view, _window, cx| {
        let composer = view.composer_view().expect("composer view");
        composer.update(cx, |_, cx| cx.emit(ComposerEvent::Send));
    });
    let requests = wait_create_calls(&mut session.visual, session.window, &session.call);
    draw_settled(&mut session.visual);
    assert_list_closed_after_send(&mut session, list_selector, &requests);
}

#[gpui::test]
fn draft_send_closes_open_model_list(cx: &mut TestAppContext) {
    assert_draft_send_closes_list(
        cx,
        "draft-send-model-list",
        chooser_texts::CHOOSER_CONTROL_ID,
        chooser_texts::CHOOSER_LIST_ID,
    );
}

#[gpui::test]
fn draft_send_closes_open_mode_list(cx: &mut TestAppContext) {
    assert_draft_send_closes_list(
        cx,
        "draft-send-mode-list",
        chooser_texts::MODE_CONTROL_ID,
        chooser_texts::MODE_LIST_ID,
    );
}
