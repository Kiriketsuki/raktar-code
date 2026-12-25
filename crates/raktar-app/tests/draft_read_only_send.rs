//! Window tests for read-only drafts without state-operate.
//! Spec 09 A40, 09 B18, 10 B61 and 10 E17.

mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::composer_host::CreateThreadCall;
use raktar_app::composer_texts;
use raktar_app::local_state::{Draft, PromotionTarget};
use raktar_app::preferences::{DevicePreferences, SendShortcut};
use raktar_app::promoting_draft_recovery::PromotingAnswer;
use raktar_app::route_view::Route;
use raktar_app::send_machine::SendState;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::shortcuts::Platform;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::thread_list_view::SIDEBAR_NEW_THREAD_ID;
use raktar_client::{ClientError, CreateThreadInput, FailureReason};
use support::agent::{agent_environment, apply_environment};
use support::composer::*;

const SEND_SELECTOR: &str = "composer-send";
const DRAFT_ID: &str = "draft-ro";
const DRAFT_TEXT: &str = "read only draft text";
const MULTILINE_FIRST: &str = "first line";
const MULTILINE_SECOND: &str = "second line";
const MULTILINE_FULL: &str = "first line\nsecond line";
const RETRY_TEXT: &str = "retry draft text";
const PREPARING_TEXT: &str = "preparing draft text";
const RESTART_TEXT: &str = "saved before restart";
const RESTART_THREAD_ID: &str = "thread-restart";
const RESTART_MESSAGE_ID: &str = "message-restart";
const PROVIDER_ID: &str = "local";
const MODEL_ID: &str = "m0";
const MODEL_COUNT: usize = 2;
const CREATED_AT_MS: i64 = 1;
const POLL_STEP: Duration = Duration::from_secs(1);
const PRIMARY_ENTER_MACOS: &str = "cmd-enter";
const PRIMARY_ENTER_OTHER: &str = "ctrl-enter";

#[derive(Default)]
struct RecordingCreateCall {
    requests: Mutex<Vec<(String, CreateThreadInput)>>,
}

impl RecordingCreateCall {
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

fn primary_enter() -> &'static str {
    match Platform::current() {
        Platform::MacOs => PRIMARY_ENTER_MACOS,
        Platform::Other => PRIMARY_ENTER_OTHER,
    }
}

fn focus_composer(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        let composer = view.composer_view().expect("composer view");
        let handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
        window.focus(&handle, cx);
    });
    support::draw(visual);
    assert!(composer_focused(visual, window), "composer holds focus");
}

fn poll_once(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, _window, cx| {
        view.poll_at(POLL_STEP, cx);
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
        poll_once(visual, window);
        call_for_wait.requests().len() >= count
    });
    assert!(ready, "create thread call arrives");
    call.requests()
}

fn saved_draft(text: &str, promoting: bool) -> Draft {
    Draft {
        draft_id: DRAFT_ID.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms: CREATED_AT_MS,
        text: text.to_string(),
        configured_provider: Some(PROVIDER_ID.to_string()),
        model: Some(MODEL_ID.to_string()),
        permission_mode: Some("unrestricted".to_string()),
        promotion_target: promoting.then(|| PromotionTarget {
            environment_id: ENVIRONMENT_ID.to_string(),
            thread_id: RESTART_THREAD_ID.to_string(),
        }),
        first_message_id: promoting.then(|| RESTART_MESSAGE_ID.to_string()),
        promotion_started_this_run: false,
    }
}

fn setup_read_only_new_draft(
    cx: &mut TestAppContext,
    name: &str,
) -> (
    TempDir,
    AnyWindowHandle,
    VisualTestContext,
    Arc<RecordingCreateCall>,
    String,
) {
    let (dir, window, mut visual) = open_window(cx, name, |_| {});
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
        view.apply_catalog_data(live_catalog(&[THREAD_ID]), cx);
        view.set_state_operate(false, window, cx);
        view.set_queue_can_operate(false, cx);
    });
    apply_environment(&mut visual, window, agent_environment("ready", MODEL_COUNT));
    let call = Arc::new(RecordingCreateCall::default());
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_create_thread_call(call.clone());
    });
    support::draw(&mut visual);
    let new_thread = visual
        .debug_bounds(SIDEBAR_NEW_THREAD_ID)
        .expect("new thread button");
    visual.simulate_click(new_thread.center(), Modifiers::none());
    support::draw(&mut visual);
    let draft_id = match with_main_view(&mut visual, window, |view, _window, _cx| {
        view.route().clone()
    }) {
        Route::Draft { draft_id } => draft_id,
        other => panic!("expected draft route, got {other:?}"),
    };
    assert!(call.requests().is_empty());
    (dir, window, visual, call, draft_id)
}

fn setup_seeded_draft(
    cx: &mut TestAppContext,
    name: &str,
    draft: Draft,
    can_operate: bool,
) -> (
    TempDir,
    AnyWindowHandle,
    VisualTestContext,
    Arc<RecordingCreateCall>,
) {
    let (dir, window, mut visual) = open_window(cx, name, move |dir| {
        let map = BTreeMap::from([(draft.draft_id.clone(), draft)]);
        FileStateStore::new(dir.path())
            .save_drafts(&map)
            .expect("save draft");
    });
    let call = Arc::new(RecordingCreateCall::default());
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
        view.apply_catalog_data(live_catalog(&[THREAD_ID]), cx);
        view.set_state_operate(can_operate, window, cx);
        view.set_queue_can_operate(can_operate, cx);
        view.set_create_thread_call(call.clone());
    });
    apply_environment(&mut visual, window, agent_environment("ready", MODEL_COUNT));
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
    (dir, window, visual, call)
}

fn assert_blocked_draft(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingCreateCall>,
    expected_calls: usize,
    draft_id: &str,
    expected_text: &str,
) {
    assert_eq!(call.requests().len(), expected_calls);
    assert_eq!(
        with_main_view(visual, window, |view, _window, _cx| {
            view.draft_send_state(draft_id)
        }),
        SendState::Idle
    );
    assert_eq!(
        composer_text(visual, window).as_deref(),
        Some(expected_text)
    );
    assert!(support::a11y_tree(visual).contains(composer_texts::SEND_DISABLED_SCOPE));
}

#[gpui::test]
fn a40_b18_b61_new_thread_without_state_operate_opens_draft_and_sends_nothing(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual, call, draft_id) =
        setup_read_only_new_draft(cx, "a40-no-operate");
    visual.simulate_input(DRAFT_TEXT);
    support::draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains(composer_texts::SEND_DISABLED_SCOPE));
    assert!(composer_focused(&mut visual, window));

    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    poll_once(&mut visual, window);
    assert_blocked_draft(&mut visual, window, &call, 0, &draft_id, DRAFT_TEXT);

    let send = visual.debug_bounds(SEND_SELECTOR).expect("send button");
    visual.simulate_click(send.center(), Modifiers::none());
    support::draw(&mut visual);
    poll_once(&mut visual, window);
    assert_blocked_draft(&mut visual, window, &call, 0, &draft_id, DRAFT_TEXT);
}

#[gpui::test]
fn b61_primary_modifier_enter_in_read_only_draft_sends_nothing(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, call, draft_id) =
        setup_read_only_new_draft(cx, "b61-primary-enter");
    visual.update(|_window, cx| {
        cx.set_global(
            DevicePreferences::defaults()
                .with_send_shortcut(SendShortcut::PrimaryModifierEnterAlways),
        );
    });
    support::draw(&mut visual);
    visual.simulate_input(MULTILINE_FIRST);
    support::press(&mut visual, "enter");
    visual.simulate_input(MULTILINE_SECOND);
    support::draw(&mut visual);
    assert!(composer_focused(&mut visual, window));
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some(MULTILINE_FULL)
    );

    support::press(&mut visual, primary_enter());
    support::draw(&mut visual);
    poll_once(&mut visual, window);
    assert_blocked_draft(&mut visual, window, &call, 0, &draft_id, MULTILINE_FULL);
}

#[gpui::test]
fn e17_b61_retry_after_failed_first_send_without_state_operate_sends_nothing(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual, call) =
        setup_seeded_draft(cx, "e17-retry", saved_draft(RETRY_TEXT, false), true);
    assert!(composer_focused(&mut visual, window));
    support::press(&mut visual, "enter");
    let first = wait_create_calls(&mut visual, window, &call, 1);

    with_main_view(&mut visual, window, |view, window, cx| {
        view.set_state_operate(false, window, cx);
        view.set_queue_can_operate(false, cx);
        let error = ClientError::transport(FailureReason::ConnectionBreak, "connection break");
        view.apply_create_thread_result(&first[0].0, Err(error), cx);
    });
    support::draw(&mut visual);
    poll_once(&mut visual, window);
    assert_blocked_draft(&mut visual, window, &call, 1, DRAFT_ID, RETRY_TEXT);
    assert!(support::a11y_tree(&mut visual).contains(composer_texts::SEND_NO_OPERATE_REASON));

    focus_composer(&mut visual, window);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    poll_once(&mut visual, window);
    assert_blocked_draft(&mut visual, window, &call, 1, DRAFT_ID, RETRY_TEXT);

    let send = visual.debug_bounds(SEND_SELECTOR).expect("send button");
    visual.simulate_click(send.center(), Modifiers::none());
    support::draw(&mut visual);
    poll_once(&mut visual, window);
    assert_blocked_draft(&mut visual, window, &call, 1, DRAFT_ID, RETRY_TEXT);
}

#[gpui::test]
fn e17_preparing_draft_send_fails_when_state_operate_drops_during_save(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, call) =
        setup_seeded_draft(cx, "e17-saving", saved_draft(PREPARING_TEXT, false), true);
    assert!(composer_focused(&mut visual, window));
    support::press(&mut visual, "enter");
    let saving = with_main_view(&mut visual, window, |view, window, cx| {
        let state = view.draft_send_state(DRAFT_ID);
        view.set_state_operate(false, window, cx);
        view.set_queue_can_operate(false, cx);
        state
    });
    assert!(matches!(saving, SendState::Saving(_)));
    wait_machines_done(&mut visual, window);
    assert_blocked_draft(&mut visual, window, &call, 0, DRAFT_ID, PREPARING_TEXT);
    assert!(support::a11y_tree(&mut visual).contains(composer_texts::SEND_NO_OPERATE_REASON));
}

#[gpui::test]
fn b61_b168_restart_during_first_send_without_state_operate_sends_nothing(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, call) =
        setup_seeded_draft(cx, "b61-restart", saved_draft(RESTART_TEXT, true), false);
    focus_composer(&mut visual, window);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    poll_once(&mut visual, window);
    assert!(call.requests().is_empty());

    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::ThreadLookup {
                environment_id: Some(ENVIRONMENT_ID.to_string()),
                thread_id: RESTART_THREAD_ID.to_string(),
                answer: PromotingAnswer::UnknownThread,
            },
            Duration::ZERO,
            cx,
        );
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    assert_blocked_draft(&mut visual, window, &call, 0, DRAFT_ID, RESTART_TEXT);

    focus_composer(&mut visual, window);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    poll_once(&mut visual, window);
    assert_blocked_draft(&mut visual, window, &call, 0, DRAFT_ID, RESTART_TEXT);

    let send = visual.debug_bounds(SEND_SELECTOR).expect("send button");
    visual.simulate_click(send.center(), Modifiers::none());
    support::draw(&mut visual);
    poll_once(&mut visual, window);
    assert_blocked_draft(&mut visual, window, &call, 0, DRAFT_ID, RESTART_TEXT);
}
