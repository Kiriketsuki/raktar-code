//! Window tests for X11 held-key handling through `MainWindow` with a stand-in keymap probe.
//! Covers spec 08 B26 to B28, B60, E10 and spec 12 B5, B6, B32.

mod support;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Context, DispatchEventResult, KeyDownEvent, KeyUpEvent, Keystroke,
    PlatformInput, TestAppContext, VisualTestContext, Window,
};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::catalog_data::ThreadData;
use raktar_app::control_look::install_focus_origin;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::thread_delete_host::DeleteThreadCall;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::x11_held_key::{install_window_keymap_probe, x11_query_warning_count};
use raktar_app::x11_held_key_rule::{ServerKeyState, TrackedKey};
use raktar_app::x11_keymap_probe::KeymapProbe;
use raktar_client::{ApprovalDecision, DeleteThreadInput, SendMessageReply, ThreadPhase};
use serde_json::{Value, json};
use support::agent::agent_environment;
use support::composer::{
    ENVIRONMENT_ID, RecordingSendCall, THREAD_ID, TempDir, composer_text, connected_snapshot,
    live_catalog,
};

const ZERO: Duration = Duration::ZERO;
const WINDOW_WIDTH: i32 = 1200;
const WINDOW_HEIGHT: i32 = 760;
const DRAW_FRAME_COUNT: usize = 3;
const TAB_LIMIT: usize = 60;
const REPEAT_PAIR_COUNT: usize = 3;
const EXTRA_QUERY_FAILURES: usize = 2;
const APPROVE_ID: &str = "timeline-approval-approve-req-1";
const DECLINE_ID: &str = "timeline-approval-decline-req-1";
const SEND_ID: &str = "composer-send";
const DIALOG_CONFIRM_ID: &str = "dialog-confirm";
const INITIAL_COMPOSER_TEXT: &str = "Hold guard message";
const FIRST_SEND_TEXT: &str = "first";
const SECOND_SEND_TEXT: &str = "second";
const MOVED_SEND_TEXT: &str = "moved";
const SPACE_BASE_TEXT: &str = "hi";
const SPACE_EXPECTED_TEXT: &str = "hi    ";

type AnswerCalls = Rc<RefCell<Vec<ApprovalAnswerCall>>>;
type SharedProbeState = Rc<RefCell<StubProbeState>>;

struct StubProbeState {
    answer: ServerKeyState,
    queries: Vec<TrackedKey>,
}

struct StubProbe {
    state: SharedProbeState,
}

impl KeymapProbe for StubProbe {
    fn query_key_state(&mut self, key: TrackedKey) -> ServerKeyState {
        let mut state = self.state.borrow_mut();
        state.queries.push(key);
        state.answer
    }
}

struct RecordingAnswerPort {
    calls: AnswerCalls,
}

impl ApprovalAnswerPort for RecordingAnswerPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.calls.borrow_mut().push(call);
        Ok(())
    }
}

#[derive(Default)]
struct RecordingDeleteCall {
    calls: Mutex<Vec<(String, DeleteThreadInput)>>,
}

impl RecordingDeleteCall {
    fn len(&self) -> usize {
        self.calls.lock().expect("delete calls").len()
    }
}

impl DeleteThreadCall for RecordingDeleteCall {
    fn start_delete_thread(&self, command_id: String, input: DeleteThreadInput) {
        self.calls
            .lock()
            .expect("delete calls")
            .push((command_id, input));
    }
}

struct X11Fixture {
    _dir: TempDir,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    answers: AnswerCalls,
    send_call: Arc<RecordingSendCall>,
    delete_call: Arc<RecordingDeleteCall>,
    probe_state: SharedProbeState,
}

impl X11Fixture {
    fn set_server(&self, answer: ServerKeyState) {
        self.probe_state.borrow_mut().answer = answer;
    }

    fn queries(&self) -> Vec<TrackedKey> {
        self.probe_state.borrow().queries.clone()
    }
}

fn with_main<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>) -> R,
) -> R {
    visual
        .update_window(window, |root, window, cx| {
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main window view");
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn draw_frames(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_FRAME_COUNT {
        support::draw(visual);
    }
}

fn focused_id(visual: &mut VisualTestContext) -> Option<String> {
    let tree = support::a11y_tree(visual);
    let root: Value = serde_json::from_str(&tree).ok()?;
    let key = root.get("gpui_focus")?.as_str()?;
    root.get("nodes")?
        .get(key)?
        .get("element_id")?
        .as_str()
        .map(support::normalize_element_id)
        .map(str::to_string)
}

fn tab_until_id(visual: &mut VisualTestContext, target: &str) {
    for _ in 0..TAB_LIMIT {
        if focused_id(visual).as_deref() == Some(target) {
            return;
        }
        support::press(visual, "tab");
        draw_frames(visual);
    }
    panic!("Tab did not reach {target}, last={:?}", focused_id(visual));
}

fn focus_sidebar_toggle(fixture: &mut X11Fixture) {
    with_main(&mut fixture.visual, fixture.window, |view, window, cx| {
        let other = view.sidebar_toggle_focus().clone();
        window.focus(&other, cx);
    });
    draw_frames(&mut fixture.visual);
}

fn focus_composer(fixture: &mut X11Fixture, text: &str) {
    with_main(&mut fixture.visual, fixture.window, |view, window, cx| {
        view.replace_composer_text(text, cx);
        let composer = view.composer_view().expect("composer");
        composer.update(cx, |comp, cx| comp.focus(window, cx));
    });
    draw_frames(&mut fixture.visual);
}

fn keystroke(key: &'static str, with_space_char: bool) -> Keystroke {
    let mut parsed = Keystroke::parse(key).expect("keystroke");
    if with_space_char {
        parsed.key_char = Some(" ".to_string());
    }
    parsed
}

fn dispatch_key_down(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    keystroke: Keystroke,
    prefer_character_input: bool,
) -> DispatchEventResult {
    let result = visual
        .update_window(window, |_root, window, cx| {
            window.dispatch_event(
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke,
                    is_held: false,
                    prefer_character_input,
                }),
                cx,
            )
        })
        .expect("dispatch key down");
    visual.run_until_parked();
    result
}

fn dispatch_key_up(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    keystroke: Keystroke,
) -> DispatchEventResult {
    let result = visual
        .update_window(window, |_root, window, cx| {
            window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx)
        })
        .expect("dispatch key up");
    visual.run_until_parked();
    result
}

fn dispatch_repeat_pair_same_frame(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    keystroke: Keystroke,
    prefer_character_input: bool,
) -> DispatchEventResult {
    let result = visual
        .update_window(window, |_root, window, cx| {
            let _ = window.dispatch_event(
                PlatformInput::KeyUp(KeyUpEvent {
                    keystroke: keystroke.clone(),
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke,
                    is_held: false,
                    prefer_character_input,
                }),
                cx,
            )
        })
        .expect("dispatch repeat pair");
    visual.run_until_parked();
    result
}

fn dispatch_repeat_pair_across_frames(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    keystroke: Keystroke,
) {
    let _ = dispatch_key_up(visual, window, keystroke.clone());
    let _ = dispatch_key_down(visual, window, keystroke, false);
}

fn dispatch_short_press(fixture: &mut X11Fixture, key: &'static str) {
    let ks = keystroke(key, false);
    fixture.set_server(ServerKeyState::Down);
    let _ = dispatch_key_down(&mut fixture.visual, fixture.window, ks.clone(), false);
    fixture.set_server(ServerKeyState::Up);
    let _ = dispatch_key_up(&mut fixture.visual, fixture.window, ks);
    draw_frames(&mut fixture.visual);
}

fn dispatch_mixed_repeats_and_release(fixture: &mut X11Fixture, key: &'static str) {
    let ks = keystroke(key, false);
    let _ = dispatch_repeat_pair_same_frame(&mut fixture.visual, fixture.window, ks.clone(), false);
    dispatch_repeat_pair_across_frames(&mut fixture.visual, fixture.window, ks.clone());
    let _ = dispatch_key_down(&mut fixture.visual, fixture.window, ks.clone(), false);
    fixture.set_server(ServerKeyState::Up);
    let _ = dispatch_key_up(&mut fixture.visual, fixture.window, ks);
    draw_frames(&mut fixture.visual);
}

fn build_idle_thread_data() -> ThreadData {
    ThreadData {
        thread_id: THREAD_ID.to_string(),
        revision: 2,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Thread".to_string()),
        note: None,
        projection: Some(Arc::new(json!({
            "thread": {
                "thread_id": THREAD_ID,
                "title": "Thread",
                "provider": "local",
                "model": "m0",
                "permission_mode": "ask_first"
            },
            "runs": [],
            "pending_requests": [],
            "items": []
        }))),
        item_overrides: None,
    }
}

fn build_approval_thread_data() -> ThreadData {
    ThreadData {
        thread_id: THREAD_ID.to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Thread".to_string()),
        note: None,
        projection: Some(Arc::new(json!({
            "thread": {
                "thread_id": THREAD_ID,
                "title": "Thread",
                "provider": "local",
                "model": "m0",
                "permission_mode": "ask_first"
            },
            "runs": [{"run_id": "r1", "ordinal": 1, "status": "running"}],
            "pending_requests": [{
                "request_id": "req-1",
                "kind": "command",
                "state": "pending",
                "answer_state": "live",
                "created_at": "2027-01-01T00:00:01Z"
            }],
            "items": [{
                "item_id": "request:req-1",
                "thread_id": THREAD_ID,
                "run_id": "r1",
                "ordinal": 1,
                "type": "approval_request",
                "status": "waiting",
                "body": {
                    "request_id": "req-1",
                    "kind": "command",
                    "detail": "cargo test",
                    "reason": "Run tests",
                    "paths_unknown": false,
                    "started_at": "2027-01-01T00:00:01Z"
                },
                "updated_at": "2027-01-01T00:00:01Z"
            }]
        }))),
        item_overrides: None,
    }
}

fn install_test_globals(cx: &mut TestAppContext, dir: &TempDir) {
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_WIDTH,
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(DevicePreferences::defaults());
        app.set_global(Theme::light());
        install_focus_origin(app);
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(FileStateStore::new(dir.path())),
            Instant::now(),
        ));
    });
}

fn configure_main_window(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    answers: AnswerCalls,
    send_call: Arc<RecordingSendCall>,
    delete_call: Arc<RecordingDeleteCall>,
    with_approval: bool,
) {
    let answer_port = RecordingAnswerPort { calls: answers };
    let data = if with_approval {
        build_approval_thread_data()
    } else {
        build_idle_thread_data()
    };
    with_main(visual, window, |view, window, cx| {
        view.apply_shell_event(connected_snapshot(), ZERO, cx);
        view.apply_shell_event(
            ShellEvent::Environment(agent_environment("ready", 2)),
            ZERO,
            cx,
        );
        view.welcome_start_without_agent(cx);
        view.poll_at(ZERO, cx);
        view.set_timeline_answer_port(Box::new(answer_port), cx);
        view.set_send_call(send_call);
        view.set_delete_call(delete_call);
        view.apply_catalog_data(live_catalog(&[THREAD_ID]), cx);
        view.open_route(
            Route::Thread {
                environment_id: ENVIRONMENT_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(data), cx);
        view.replace_composer_text(INITIAL_COMPOSER_TEXT, cx);
    });
    draw_frames(visual);
}

fn open_x11_fixture(
    cx: &mut TestAppContext,
    name: &str,
    x11_active: bool,
    with_approval: bool,
) -> X11Fixture {
    let dir = TempDir::new(name);
    install_test_globals(cx, &dir);
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);

    let probe_state: SharedProbeState = Rc::new(RefCell::new(StubProbeState {
        answer: ServerKeyState::Up,
        queries: Vec::new(),
    }));
    let probe = StubProbe {
        state: Rc::clone(&probe_state),
    };
    visual
        .update_window(window, |_root, window, cx| {
            install_window_keymap_probe(window, x11_active, Box::new(probe), cx);
        })
        .expect("install probe");

    let answers: AnswerCalls = Rc::new(RefCell::new(Vec::new()));
    let send_call = Arc::new(RecordingSendCall::new(dir.path()));
    let delete_call = Arc::new(RecordingDeleteCall::default());
    configure_main_window(
        &mut visual,
        window,
        Rc::clone(&answers),
        send_call.clone(),
        delete_call.clone(),
        with_approval,
    );
    X11Fixture {
        _dir: dir,
        window,
        visual,
        answers,
        send_call,
        delete_call,
        probe_state,
    }
}

fn assert_nothing_triggered(fixture: &X11Fixture, label: &str) {
    assert!(
        fixture.answers.borrow().is_empty(),
        "{label}: unexpected approval answer calls"
    );
    assert!(
        fixture.send_call.requests().is_empty(),
        "{label}: unexpected send calls"
    );
    assert_eq!(fixture.delete_call.len(), 0, "{label}: unexpected deletes");
}

#[gpui::test]
fn x11_held_enter_moved_to_approve_ignores_repeats_then_short_press_approves(
    cx: &mut TestAppContext,
) {
    let mut f = open_x11_fixture(cx, "x11-enter-approve", true, true);
    focus_sidebar_toggle(&mut f);
    f.set_server(ServerKeyState::Down);
    let _ = dispatch_key_down(&mut f.visual, f.window, keystroke("enter", false), false);
    tab_until_id(&mut f.visual, APPROVE_ID);
    dispatch_mixed_repeats_and_release(&mut f, "enter");
    assert_nothing_triggered(&f, "held enter moved to approve");

    dispatch_short_press(&mut f, "enter");
    assert_eq!(f.answers.borrow().len(), 1);
    assert_eq!(
        f.answers.borrow()[0].input.decision,
        ApprovalDecision::Approve
    );
}

#[gpui::test]
fn x11_held_space_moved_to_approve_ignores_repeats_then_short_press_approves(
    cx: &mut TestAppContext,
) {
    let mut f = open_x11_fixture(cx, "x11-space-approve", true, true);
    focus_sidebar_toggle(&mut f);
    f.set_server(ServerKeyState::Down);
    let _ = dispatch_key_down(&mut f.visual, f.window, keystroke("space", false), false);
    tab_until_id(&mut f.visual, APPROVE_ID);
    dispatch_mixed_repeats_and_release(&mut f, "space");
    assert_nothing_triggered(&f, "held space moved to approve");

    dispatch_short_press(&mut f, "space");
    assert_eq!(f.answers.borrow().len(), 1);
    assert_eq!(
        f.answers.borrow()[0].input.decision,
        ApprovalDecision::Approve
    );
}

#[gpui::test]
fn x11_long_press_on_approve_approves_once_then_short_press_works(cx: &mut TestAppContext) {
    let mut f = open_x11_fixture(cx, "x11-long-approve", true, true);
    tab_until_id(&mut f.visual, APPROVE_ID);
    let ks = keystroke("enter", false);
    f.set_server(ServerKeyState::Down);
    let _ = dispatch_key_down(&mut f.visual, f.window, ks.clone(), false);
    for _ in 0..REPEAT_PAIR_COUNT {
        let _ = dispatch_repeat_pair_same_frame(&mut f.visual, f.window, ks.clone(), false);
    }
    dispatch_repeat_pair_across_frames(&mut f.visual, f.window, ks.clone());
    f.set_server(ServerKeyState::Up);
    let _ = dispatch_key_up(&mut f.visual, f.window, ks);
    draw_frames(&mut f.visual);
    assert_eq!(f.answers.borrow().len(), 1);
    assert_eq!(
        f.answers.borrow()[0].input.decision,
        ApprovalDecision::Approve
    );

    // Clear the resolved request and verify a short press right after works.
    with_main(&mut f.visual, f.window, |view, _window, cx| {
        view.apply_thread_data(Some(build_idle_thread_data()), cx);
    });
    draw_frames(&mut f.visual);
    tab_until_id(&mut f.visual, SEND_ID);
    dispatch_short_press(&mut f, "enter");
    assert_eq!(f.send_call.requests().len(), 1);
}

#[gpui::test]
fn x11_held_space_moved_to_decline_ignores_repeats_then_short_press_declines(
    cx: &mut TestAppContext,
) {
    let mut f = open_x11_fixture(cx, "x11-space-decline", true, true);
    focus_sidebar_toggle(&mut f);
    f.set_server(ServerKeyState::Down);
    let _ = dispatch_key_down(&mut f.visual, f.window, keystroke("space", false), false);
    tab_until_id(&mut f.visual, DECLINE_ID);
    dispatch_mixed_repeats_and_release(&mut f, "space");
    assert_nothing_triggered(&f, "held space moved to decline");

    dispatch_short_press(&mut f, "space");
    assert_eq!(f.answers.borrow().len(), 1);
    assert_eq!(
        f.answers.borrow()[0].input.decision,
        ApprovalDecision::Decline
    );
}

#[gpui::test]
fn x11_long_press_on_decline_declines_once(cx: &mut TestAppContext) {
    let mut f = open_x11_fixture(cx, "x11-long-decline", true, true);
    tab_until_id(&mut f.visual, DECLINE_ID);
    let ks = keystroke("enter", false);
    f.set_server(ServerKeyState::Down);
    let _ = dispatch_key_down(&mut f.visual, f.window, ks.clone(), false);
    for _ in 0..REPEAT_PAIR_COUNT {
        let _ = dispatch_repeat_pair_same_frame(&mut f.visual, f.window, ks.clone(), false);
    }
    f.set_server(ServerKeyState::Up);
    let _ = dispatch_key_up(&mut f.visual, f.window, ks);
    draw_frames(&mut f.visual);
    assert_eq!(f.answers.borrow().len(), 1);
    assert_eq!(
        f.answers.borrow()[0].input.decision,
        ApprovalDecision::Decline
    );
}

#[gpui::test]
fn x11_held_space_moved_to_send_ignores_repeats_then_short_press_sends(cx: &mut TestAppContext) {
    let mut f = open_x11_fixture(cx, "x11-space-send", true, false);
    focus_sidebar_toggle(&mut f);
    f.set_server(ServerKeyState::Down);
    let _ = dispatch_key_down(&mut f.visual, f.window, keystroke("space", false), false);
    tab_until_id(&mut f.visual, SEND_ID);
    dispatch_mixed_repeats_and_release(&mut f, "space");
    assert_nothing_triggered(&f, "held space moved to send");

    dispatch_short_press(&mut f, "space");
    assert_eq!(f.send_call.requests().len(), 1);
}

#[gpui::test]
fn x11_held_space_in_composer_still_types_spaces(cx: &mut TestAppContext) {
    let mut f = open_x11_fixture(cx, "x11-composer-space", true, false);
    focus_composer(&mut f, SPACE_BASE_TEXT);
    let space = keystroke("space", true);
    f.set_server(ServerKeyState::Down);
    let first = dispatch_key_down(&mut f.visual, f.window, space.clone(), true);
    assert!(first.propagate && !first.default_prevented);
    f.visual.simulate_input(" ");
    for _ in 0..REPEAT_PAIR_COUNT {
        let repeat = dispatch_repeat_pair_same_frame(&mut f.visual, f.window, space.clone(), true);
        assert!(repeat.propagate && !repeat.default_prevented);
        f.visual.simulate_input(" ");
    }
    f.set_server(ServerKeyState::Up);
    let _ = dispatch_key_up(&mut f.visual, f.window, space);
    draw_frames(&mut f.visual);
    assert_eq!(
        composer_text(&mut f.visual, f.window).as_deref(),
        Some(SPACE_EXPECTED_TEXT)
    );
    assert_nothing_triggered(&f, "held space in composer");
}

#[gpui::test]
fn x11_held_enter_in_composer_sends_once(cx: &mut TestAppContext) {
    let mut f = open_x11_fixture(cx, "x11-composer-enter-once", true, false);
    focus_composer(&mut f, FIRST_SEND_TEXT);
    let enter = keystroke("enter", false);
    f.set_server(ServerKeyState::Down);
    let _ = dispatch_key_down(&mut f.visual, f.window, enter.clone(), false);
    draw_frames(&mut f.visual);
    assert_eq!(f.send_call.requests().len(), 1);

    // Finish the first send and refill while Enter stays down so only the guard stops repeats.
    let first_command_id = f.send_call.requests()[0].0.clone();
    with_main(&mut f.visual, f.window, |view, _window, cx| {
        view.apply_send_result(&first_command_id, Ok(SendMessageReply { cursor: 1 }), cx);
        view.replace_composer_text(SECOND_SEND_TEXT, cx);
    });
    draw_frames(&mut f.visual);
    for _ in 0..REPEAT_PAIR_COUNT {
        let _ = dispatch_repeat_pair_same_frame(&mut f.visual, f.window, enter.clone(), false);
    }
    let _ = dispatch_key_down(&mut f.visual, f.window, enter.clone(), false);
    f.set_server(ServerKeyState::Up);
    let _ = dispatch_key_up(&mut f.visual, f.window, enter);
    draw_frames(&mut f.visual);
    assert_eq!(f.send_call.requests().len(), 1);
    assert_eq!(
        composer_text(&mut f.visual, f.window).as_deref(),
        Some(SECOND_SEND_TEXT)
    );
    dispatch_short_press(&mut f, "enter");
    assert_eq!(f.send_call.requests().len(), 2);
}

#[gpui::test]
fn x11_held_enter_moved_into_composer_sends_nothing_then_short_press_sends(
    cx: &mut TestAppContext,
) {
    let mut f = open_x11_fixture(cx, "x11-composer-enter-moved", true, false);
    focus_sidebar_toggle(&mut f);
    f.set_server(ServerKeyState::Down);
    let _ = dispatch_key_down(&mut f.visual, f.window, keystroke("enter", false), false);
    focus_composer(&mut f, MOVED_SEND_TEXT);
    dispatch_mixed_repeats_and_release(&mut f, "enter");
    assert_nothing_triggered(&f, "held enter moved into composer");
    assert_eq!(
        composer_text(&mut f.visual, f.window).as_deref(),
        Some(MOVED_SEND_TEXT)
    );

    dispatch_short_press(&mut f, "enter");
    assert_eq!(f.send_call.requests().len(), 1);
}

#[gpui::test]
fn x11_held_key_in_delete_dialog_ignores_repeats_then_short_press_deletes(cx: &mut TestAppContext) {
    let mut f = open_x11_fixture(cx, "x11-delete-dialog", true, true);
    focus_sidebar_toggle(&mut f);
    f.set_server(ServerKeyState::Down);
    let _ = dispatch_key_down(&mut f.visual, f.window, keystroke("space", false), false);
    with_main(&mut f.visual, f.window, |view, window, cx| {
        view.set_confirm_before_delete(true);
        view.request_thread_delete(THREAD_ID, window, cx);
        assert!(view.is_delete_dialog_open(cx));
    });
    draw_frames(&mut f.visual);
    tab_until_id(&mut f.visual, DIALOG_CONFIRM_ID);
    dispatch_mixed_repeats_and_release(&mut f, "space");
    assert_nothing_triggered(&f, "held space in delete dialog");

    dispatch_short_press(&mut f, "space");
    assert_eq!(f.delete_call.len(), 1);
}

#[gpui::test]
fn x11_query_failure_acts_as_today_and_logs_one_warning(cx: &mut TestAppContext) {
    let mut f = open_x11_fixture(cx, "x11-query-failure", true, true);
    f.set_server(ServerKeyState::NoAnswer);
    tab_until_id(&mut f.visual, APPROVE_ID);
    let enter = keystroke("enter", false);
    let _ = dispatch_key_down(&mut f.visual, f.window, enter.clone(), false);
    let _ = dispatch_key_up(&mut f.visual, f.window, enter.clone());
    draw_frames(&mut f.visual);
    assert_eq!(f.answers.borrow().len(), 1);

    focus_sidebar_toggle(&mut f);
    for _ in 0..EXTRA_QUERY_FAILURES {
        let _ = dispatch_key_down(&mut f.visual, f.window, enter.clone(), false);
        let _ = dispatch_key_up(&mut f.visual, f.window, enter.clone());
    }
    draw_frames(&mut f.visual);
    let warnings = f.visual.update(|_window, cx| x11_query_warning_count(cx));
    assert_eq!(warnings, 1);
    assert!(f.queries().len() > EXTRA_QUERY_FAILURES);
}

#[gpui::test]
fn x11_probe_not_queried_on_non_x11(cx: &mut TestAppContext) {
    let mut f = open_x11_fixture(cx, "x11-inactive", false, true);
    focus_sidebar_toggle(&mut f);
    f.set_server(ServerKeyState::Down);
    for key in ["enter", "space"] {
        let ks = keystroke(key, false);
        let _ = dispatch_key_down(&mut f.visual, f.window, ks.clone(), false);
        let _ = dispatch_repeat_pair_same_frame(&mut f.visual, f.window, ks.clone(), false);
        let _ = dispatch_key_up(&mut f.visual, f.window, ks);
    }
    draw_frames(&mut f.visual);
    assert!(f.queries().is_empty());
}

#[gpui::test]
fn x11_probe_not_queried_on_other_keys(cx: &mut TestAppContext) {
    let mut f = open_x11_fixture(cx, "x11-other-keys", true, true);
    focus_sidebar_toggle(&mut f);
    f.set_server(ServerKeyState::Down);
    for key in ["tab", "escape", "a"] {
        let ks = keystroke(key, false);
        let _ = dispatch_key_down(&mut f.visual, f.window, ks.clone(), false);
        let _ = dispatch_key_up(&mut f.visual, f.window, ks);
    }
    draw_frames(&mut f.visual);
    assert!(f.queries().is_empty());
}

#[gpui::test]
fn x11_window_deactivation_clears_held_key_state(cx: &mut TestAppContext) {
    let mut f = open_x11_fixture(cx, "x11-deactivate", true, true);
    focus_sidebar_toggle(&mut f);
    f.set_server(ServerKeyState::Down);
    let _ = dispatch_key_down(&mut f.visual, f.window, keystroke("enter", false), false);
    f.visual.deactivate_window();
    draw_frames(&mut f.visual);
    support::activate(&mut f.visual);
    draw_frames(&mut f.visual);

    tab_until_id(&mut f.visual, APPROVE_ID);
    dispatch_short_press(&mut f, "enter");
    assert_eq!(f.answers.borrow().len(), 1);
    assert_eq!(
        f.answers.borrow()[0].input.decision,
        ApprovalDecision::Approve
    );
}
