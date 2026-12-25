mod support;

use support::composer::*;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AnyWindowHandle, EntityInputHandler, TestAppContext, VisualTestContext};
use raktar_app::composer_host::CreateThreadCall;
use raktar_app::draft_view::{DRAFT_HEADING_ID, DRAFT_VIEW_ID};
use raktar_app::local_state::{
    Draft, LocalState, PromotionTarget, SavedThreadTexts, ThreadTextKey,
};
use raktar_app::promoting_draft_recovery::PromotingAnswer;
use raktar_app::saved_text::set_thread_text;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::text_field::Position;
use raktar_client::{ClientError, CreateThreadInput, CreateThreadReply, SendMessageReply};
use serde_json::{Value, json};

const DRAFT_ID: &str = "draft-1";
const NEW_THREAD_ID: &str = "thread-old";

fn draft(id: &str, text: &str) -> Draft {
    Draft {
        draft_id: id.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms: 1,
        text: text.to_string(),
        configured_provider: Some("local".to_string()),
        model: Some("model-1".to_string()),
        permission_mode: Some("unrestricted".to_string()),
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn send_event(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    event: ShellEvent,
    now: Duration,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(event, now, cx);
        view.poll_at(now, cx);
    });
    support::draw(visual);
}

fn open_draft(visual: &mut VisualTestContext, window: AnyWindowHandle, draft_id: &str) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(
            raktar_app::route_view::Route::Draft {
                draft_id: draft_id.to_string(),
            },
            window,
            cx,
        );
    });
    support::activate(visual);
    support::draw(visual);
}

fn base_window(
    cx: &mut TestAppContext,
    name: &str,
    drafts: Vec<Draft>,
    thread_texts: Option<SavedThreadTexts>,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, name, move |dir| {
        let map: BTreeMap<String, Draft> = drafts
            .into_iter()
            .map(|item| (item.draft_id.clone(), item))
            .collect();
        FileStateStore::new(dir.path())
            .save_drafts(&map)
            .expect("save drafts");
        if let Some(thread_texts) = thread_texts {
            FileStateStore::new(dir.path())
                .save_thread_texts(&thread_texts)
                .expect("save thread texts");
        }
    });
    send_event(
        &mut visual,
        window,
        support::connected_snapshot(ENVIRONMENT_ID),
        Duration::ZERO,
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(live_catalog(&[]), cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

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

fn wait_create_calls(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingCreateCall>,
    count: usize,
) -> Vec<(String, CreateThreadInput)> {
    let call_for_wait = Arc::clone(call);
    let ready = wait_for(|| {
        with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(Duration::from_secs(1), cx);
        });
        call_for_wait.requests().len() >= count
    });
    assert!(ready, "create thread call arrives");
    call.requests()
}

fn start_send(
    cx: &mut TestAppContext,
    name: &str,
) -> (
    TempDir,
    AnyWindowHandle,
    VisualTestContext,
    Arc<RecordingCreateCall>,
    String,
    CreateThreadInput,
) {
    let (dir, window, mut visual) = base_window(cx, name, vec![draft(DRAFT_ID, "first")], None);
    open_draft(&mut visual, window, DRAFT_ID);
    let call = Arc::new(RecordingCreateCall::new());
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_create_thread_call(call.clone());
    });
    support::press(&mut visual, "enter");
    let requests = wait_create_calls(&mut visual, window, &call, 1);
    (
        dir,
        window,
        visual,
        call,
        requests[0].0.clone(),
        requests[0].1.clone(),
    )
}

fn reply_for(input: &CreateThreadInput, text: &str) -> CreateThreadReply {
    let thread_id = input.thread_id.clone().expect("thread id");
    let message_id = input
        .first_message
        .as_ref()
        .and_then(|message| message.message_id.clone())
        .expect("message id");
    CreateThreadReply {
        cursor: 1,
        thread_id: thread_id.clone(),
        projection: json!({
            "thread": {"thread_id": thread_id, "title": "hello 世界"},
            "runs": [{"run_id": "r1", "status": "running"}],
            "items": [user_item_for(&thread_id, &message_id, text)]
        }),
        repeat: false,
    }
}

fn user_item_for(thread_id: &str, message_id: &str, text: &str) -> Value {
    json!({
        "item_id": message_id,
        "thread_id": thread_id,
        "run_id": "r1",
        "ordinal": 1,
        "type": "message",
        "status": "completed",
        "body": {"role": "user", "maker": "user", "text": text,
                 "created_at": "2026-12-23T18:00:00Z"},
        "updated_at": "2026-12-23T18:00:00Z"
    })
}

fn saved_thread_text(thread_id: &str, text: &str) -> SavedThreadTexts {
    let key = ThreadTextKey::new(ENVIRONMENT_ID, thread_id);
    set_thread_text(LocalState::default(), &key, text).thread_texts
}

fn composer_field_cursor(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Position {
    with_main_view(visual, window, |view, _window, cx| {
        let composer = view.composer_view().expect("composer");
        let field = composer.read_with(cx, |composer, _| composer.field().clone());
        field.read_with(cx, |field, _| field.cursor())
    })
}

fn composer_field_key(visual: &mut VisualTestContext, window: AnyWindowHandle, text: &str) {
    let field = with_main_view(visual, window, |view, _window, cx| {
        view.composer_view()
            .map(|composer| composer.read_with(cx, |composer, _| composer.field().clone()))
            .expect("composer field")
    });
    field.update_in(visual, |field, window, cx| {
        field.replace_and_mark_text_in_range(None, text, None, window, cx);
    });
}

fn composer_composing(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
) -> (bool, Option<(Position, Position)>) {
    with_main_view(visual, window, |view, _window, cx| {
        let composer = view.composer_view().expect("composer");
        let field = composer.read_with(cx, |composer, _| composer.field().clone());
        field.read_with(cx, |field, _| {
            (field.is_composing(), field.composition_range())
        })
    })
}

#[gpui::test]
fn o1_typed_text_survives_leave_and_accepted_reply(cx: &mut TestAppContext) {
    let (dir, window, mut visual, _call, command_id, input) = start_send(cx, "o1-leave-reply");
    visual.simulate_input("typed");
    support::draw(&mut visual);
    open_thread(
        &mut visual,
        window,
        OTHER_THREAD_ID,
        json!({"runs": [], "items": []}),
    );
    let reply = reply_for(&input, "first");
    let thread_id = reply.thread_id.clone();
    let projection = reply.projection.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_create_thread_result(&command_id, Ok(reply), cx);
    });
    support::draw(&mut visual);
    let saved = wait_for(|| {
        settle_poll(&mut visual, window);
        !FileStateStore::new(dir.path())
            .load_state()
            .drafts
            .contains_key(DRAFT_ID)
    });
    assert!(saved, "draft goes away on the reply");
    open_thread(&mut visual, window, &thread_id, projection);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("typed"));
}

#[gpui::test]
fn o1_typed_text_survives_leave_and_return_before_reply(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _call, command_id, input) = start_send(cx, "o1-leave-return");
    visual.simulate_input("typed");
    support::draw(&mut visual);
    open_thread(
        &mut visual,
        window,
        OTHER_THREAD_ID,
        json!({"runs": [], "items": []}),
    );
    open_draft(&mut visual, window, DRAFT_ID);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("typed"));
    let reply = reply_for(&input, "first");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_create_thread_result(&command_id, Ok(reply), cx);
    });
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("typed"));
    assert!(composer_focused(&mut visual, window));
}

#[gpui::test]
fn o1_leave_then_failure_keeps_typed_text_in_draft_and_offers_first_copy(cx: &mut TestAppContext) {
    let (dir, window, mut visual, _call, command_id, input) = start_send(cx, "o1-leave-fail");
    visual.simulate_input("typed");
    support::draw(&mut visual);
    open_thread(
        &mut visual,
        window,
        OTHER_THREAD_ID,
        json!({"runs": [], "items": []}),
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_create_thread_result(&command_id, Err(ClientError::runtime("refused")), cx);
    });
    support::draw(&mut visual);
    let key = ThreadTextKey::new(ENVIRONMENT_ID, input.thread_id.clone().expect("thread id"));
    let saved = wait_for(|| {
        settle_poll(&mut visual, window);
        let state = FileStateStore::new(dir.path()).load_state();
        state
            .drafts
            .get(DRAFT_ID)
            .is_some_and(|draft| draft.text == "typed" && draft.promotion_target.is_none())
            && state.thread_texts.unsent_text(&key).is_none()
    });
    assert!(saved, "draft holds typed text and the thread entry is gone");
    open_draft(&mut visual, window, DRAFT_ID);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("typed"));
    let copy = visual.debug_bounds("notice-copy-0").expect("copy control");
    visual.simulate_click(copy.center(), gpui::Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        visual.read_from_clipboard().and_then(|item| item.text()),
        Some("first".to_string())
    );
}

#[gpui::test]
fn o1_restart_unknown_thread_keeps_typed_text_and_offers_first_copy(cx: &mut TestAppContext) {
    let mut item = draft(DRAFT_ID, "saved");
    item.promotion_target = Some(PromotionTarget {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: NEW_THREAD_ID.to_string(),
    });
    item.first_message_id = Some("message-old".to_string());
    let typed = saved_thread_text(NEW_THREAD_ID, "typed");
    let (dir, window, mut visual) = base_window(cx, "o1-restart-typed", vec![item], Some(typed));
    open_draft(&mut visual, window, DRAFT_ID);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("typed"));
    send_event(
        &mut visual,
        window,
        ShellEvent::ThreadLookup {
            environment_id: Some(ENVIRONMENT_ID.to_string()),
            thread_id: NEW_THREAD_ID.to_string(),
            answer: PromotingAnswer::UnknownThread,
        },
        Duration::ZERO,
    );
    let key = ThreadTextKey::new(ENVIRONMENT_ID, NEW_THREAD_ID);
    let saved = wait_for(|| {
        settle_poll(&mut visual, window);
        let state = FileStateStore::new(dir.path()).load_state();
        state
            .drafts
            .get(DRAFT_ID)
            .is_some_and(|draft| draft.text == "typed" && draft.promotion_target.is_none())
            && state.thread_texts.unsent_text(&key).is_none()
    });
    assert!(saved, "typed text moves into the restored draft");
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("typed"));
    let copy = visual.debug_bounds("notice-copy-0").expect("copy control");
    visual.simulate_click(copy.center(), gpui::Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        visual.read_from_clipboard().and_then(|item| item.text()),
        Some("saved".to_string())
    );
}

#[gpui::test]
fn q2_restored_open_draft_keeps_the_first_message(cx: &mut TestAppContext) {
    let mut item = draft(DRAFT_ID, "first message");
    item.promotion_target = Some(PromotionTarget {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: NEW_THREAD_ID.to_string(),
    });
    item.first_message_id = Some("message-old".to_string());
    let (_dir, window, mut visual) = base_window(cx, "q2-restore-open", vec![item], None);
    open_draft(&mut visual, window, DRAFT_ID);
    send_event(
        &mut visual,
        window,
        ShellEvent::ThreadLookup {
            environment_id: Some(ENVIRONMENT_ID.to_string()),
            thread_id: NEW_THREAD_ID.to_string(),
            answer: PromotingAnswer::UnknownThread,
        },
        Duration::ZERO,
    );
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("first message")
    );
    visual.simulate_input("x");
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("first messagex")
    );
}

#[gpui::test]
fn o2_acceptance_keeps_the_cursor_in_the_middle(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _call, command_id, input) = start_send(cx, "o2-cursor");
    visual.simulate_input("xy");
    support::press(&mut visual, "left");
    support::draw(&mut visual);
    let before = composer_field_cursor(&mut visual, window);
    assert_eq!(before, Position::new(0, 1));
    let reply = reply_for(&input, "first");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_create_thread_result(&command_id, Ok(reply), cx);
    });
    support::draw(&mut visual);
    assert_eq!(composer_field_cursor(&mut visual, window), before);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("xy"));
}

#[gpui::test]
fn o2_acceptance_keeps_an_open_composition(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _call, command_id, input) = start_send(cx, "o2-composition");
    composer_field_key(&mut visual, window, "に");
    support::draw(&mut visual);
    let before = composer_composing(&mut visual, window);
    assert!(before.0, "composition is open");
    let reply = reply_for(&input, "first");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_create_thread_result(&command_id, Ok(reply), cx);
    });
    support::draw(&mut visual);
    assert_eq!(composer_composing(&mut visual, window), before);
}

#[gpui::test]
fn o5_promoting_draft_shows_the_early_row_with_height(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual, _call, _command_id, _input) = start_send(cx, "o5-early-bounds");
    support::draw(&mut visual);
    assert!(
        visual.debug_bounds(DRAFT_HEADING_ID).is_none(),
        "promoting draft hides the heading"
    );
    let area = visual.debug_bounds(DRAFT_VIEW_ID).expect("draft view");
    let row = visual
        .debug_bounds("timeline-early-box")
        .expect("early row box");
    assert!(row.size.height.as_f32() > 1.0, "early row has height");
    assert!(row.origin.y.as_f32() >= area.origin.y.as_f32());
    assert!(
        row.origin.y.as_f32() + row.size.height.as_f32()
            <= area.origin.y.as_f32() + area.size.height.as_f32()
    );
}

#[gpui::test]
fn o7_early_row_waits_for_the_message_id(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "o7-early-wait", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    visual.simulate_input("hi");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    let message_id = requests[0].1.message_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_send_result(&requests[0].0, Ok(SendMessageReply { cursor: 1 }), cx);
    });
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(
            Some(thread_data(
                THREAD_ID,
                json!({"runs": [{"run_id": "r1", "status": "running"}], "items": []}),
            )),
            cx,
        );
    });
    support::draw(&mut visual);
    let early = with_main_view(&mut visual, window, |view, _window, cx| {
        view.timeline_early_message_id(cx)
    });
    assert_eq!(early.as_deref(), Some(message_id.as_str()));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(
            Some(thread_data(
                THREAD_ID,
                json!({"runs": [{"run_id": "r1", "status": "running"}],
                       "items": [user_item(&message_id, "hi")]}),
            )),
            cx,
        );
    });
    support::draw(&mut visual);
    let early = with_main_view(&mut visual, window, |view, _window, cx| {
        view.timeline_early_message_id(cx)
    });
    assert_eq!(early, None);
    assert!(visual.debug_bounds("timeline-early-box").is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("hi"));
}
