//! Window tests for clearing the open thread composer when environment identity changes.
//! Spec 14 B161 and B166.

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AnyWindowHandle, EntityInputHandler, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::chooser_texts;
use raktar_app::composer_texts;
use raktar_app::control_look::install_focus_origin;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::permission_mode_view::SetPermissionModeCall;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::{ShellEvent, ShellSnapshot};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::theme::Theme;
use raktar_client::{
    AnswerApprovalRequestReply, ClientError, ConnectionState, ConnectionUpdate,
    SetThreadPermissionModeInput, SetThreadPermissionModeReply,
};
use serde_json::{Value, json};
use support::agent::{agent_environment, apply_environment};
use support::composer::*;

const SECOND_ENV_ID: &str = "env-2";
const SETTLE_DRAWS: usize = 3;
const FLUSH_STEP: Duration = Duration::from_secs(2);
const REQUEST_ID: &str = "req-1";

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..SETTLE_DRAWS {
        support::draw(visual);
    }
}

fn snapshot_event(state: ConnectionState, identity: Option<&str>) -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state,
        failure: None,
        retry_delay: None,
        identity: identity.map(str::to_string),
        address_generation: 0,
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: state == ConnectionState::Connected,
        readiness_seen: true,
    })
}

fn send_snapshot(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    state: ConnectionState,
    identity: Option<&str>,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(snapshot_event(state, identity), Duration::ZERO, cx);
        cx.notify();
    });
    draw_settled(visual);
}

fn wait_no_saved_thread_texts(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    dir: &TempDir,
    context: &str,
) {
    let cleared = wait_for(|| {
        settle_poll(visual, window);
        with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(FLUSH_STEP, cx);
        });
        FileStateStore::new(dir.path())
            .load_state()
            .thread_texts
            .environments
            .is_empty()
    });
    let state = FileStateStore::new(dir.path()).load_state();
    assert!(
        cleared,
        "{context}: expected empty thread_texts, got {:?}",
        state.thread_texts
    );
}

fn wait_saved_thread_text_present(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    dir: &TempDir,
) {
    let saved = wait_for(|| {
        settle_poll(visual, window);
        !FileStateStore::new(dir.path())
            .load_state()
            .thread_texts
            .environments
            .is_empty()
    });
    assert!(saved, "expected saved thread text before identity change");
}

fn thread_projection_with_mode(mode: &str) -> Value {
    json!({
        "thread": {
            "thread_id": THREAD_ID,
            "provider": "local",
            "model": "m0",
            "permission_mode": mode
        },
        "runs": [],
        "items": [],
        "position": 1
    })
}

fn approval_projection() -> Value {
    json!({
        "thread": {
            "thread_id": THREAD_ID,
            "provider": "local",
            "model": "m0",
            "permission_mode": "ask_first"
        },
        "runs": [{"run_id": "r1", "ordinal": 1, "status": "running"}],
        "items": [{
            "item_id": format!("request:{REQUEST_ID}"),
            "thread_id": THREAD_ID,
            "run_id": "r1",
            "ordinal": 1,
            "type": "approval_request",
            "status": "waiting",
            "body": {
                "request_id": REQUEST_ID,
                "kind": "command",
                "detail": "echo hi",
                "reason": "Need permission to run this command.",
                "paths_unknown": false,
                "started_at": "2026-12-23T18:00:00Z"
            },
            "updated_at": "2026-12-23T18:00:00Z"
        }],
        "pending_requests": [{
            "request_id": REQUEST_ID,
            "kind": "command",
            "state": "pending",
            "answer_state": "live",
            "created_at": "2026-12-23T18:00:00Z"
        }],
        "position": 1
    })
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect(selector);
    visual.simulate_click(bounds.center(), Modifiers::none());
    draw_settled(visual);
}

#[derive(Default)]
struct RecordingModeCall {
    calls: Mutex<Vec<(String, SetThreadPermissionModeInput)>>,
}

impl RecordingModeCall {
    fn calls(&self) -> Vec<(String, SetThreadPermissionModeInput)> {
        self.calls.lock().expect("mode calls").clone()
    }
}

impl SetPermissionModeCall for RecordingModeCall {
    fn start_set_permission_mode(&self, command_id: String, input: SetThreadPermissionModeInput) {
        self.calls
            .lock()
            .expect("mode calls")
            .push((command_id, input));
    }
}

struct RecordingAnswerPort {
    calls: Arc<Mutex<Vec<ApprovalAnswerCall>>>,
}

impl ApprovalAnswerPort for RecordingAnswerPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.calls.lock().expect("answer calls").push(call);
        Ok(())
    }
}

fn composer_undo_and_ime(visual: &mut VisualTestContext, window: AnyWindowHandle) -> (usize, bool) {
    with_main_view(visual, window, |view, _window, cx| {
        let composer = view.composer_view().expect("composer");
        composer.read_with(cx, |composer, cx| {
            (composer.undo_depth(cx), composer.is_composing(cx))
        })
    })
}

fn start_ime_composition(visual: &mut VisualTestContext, window: AnyWindowHandle, text: &str) {
    let text = text.to_string();
    with_main_view(visual, window, |view, window, cx| {
        let composer = view.composer_view().expect("composer");
        let field = composer.read_with(cx, |composer, _| composer.field().clone());
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, &text, None, window, cx);
        });
    });
    draw_settled(visual);
}

fn undo_shortcut() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    }
}

#[gpui::test]
fn b161_b166_identity_change_clears_composer_undo_ime_and_saves_nothing(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
    let (dir, window, mut visual) = open_window(cx, "id-clear-composer", |_| {});
    setup_thread(
        &mut visual,
        window,
        thread_projection_with_mode("ask_first"),
    );
    apply_environment(&mut visual, window, agent_environment("ready", 2));

    visual.simulate_input("old secret");
    draw_settled(&mut visual);
    start_ime_composition(&mut visual, window, "あ");
    wait_saved_thread_text_present(&mut visual, window, &dir);

    let (undo_before, composing_before) = composer_undo_and_ime(&mut visual, window);
    assert!(
        undo_before > 0,
        "expected undo history before identity change"
    );
    assert!(
        composing_before,
        "expected open IME composition before identity change"
    );

    send_snapshot(
        &mut visual,
        window,
        ConnectionState::Connected,
        Some(SECOND_ENV_ID),
    );
    wait_no_saved_thread_texts(&mut visual, window, &dir, "after identity change");

    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
    let (undo_after, composing_after) = composer_undo_and_ime(&mut visual, window);
    assert_eq!(undo_after, 0, "undo history must be empty");
    assert!(!composing_after, "IME composition must be cleared");

    support::press(&mut visual, undo_shortcut());
    draw_settled(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));

    // Tab must not be trapped by a stale global IME composition flag.
    support::press(&mut visual, "tab");
    draw_settled(&mut visual);
    assert!(
        !composer_focused(&mut visual, window),
        "Tab must leave composer once IME composition is cleared"
    );

    // Open a thread on the new environment and verify fresh typing and undo work cleanly.
    with_main_view(&mut visual, window, |view, window, cx| {
        view.welcome_start_without_agent(cx);
        view.apply_catalog_data(live_catalog(&[THREAD_ID]), cx);
        view.open_route(
            Route::Thread {
                environment_id: SECOND_ENV_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        let mut data = thread_data(THREAD_ID, thread_projection_with_mode("ask_first"));
        data.environment_id = Some(SECOND_ENV_ID.to_string());
        view.apply_thread_data(Some(data), cx);
    });
    apply_environment(&mut visual, window, agent_environment("ready", 2));
    click(&mut visual, "text-field");
    visual.simulate_input("x");
    draw_settled(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("x"));
    support::press(&mut visual, undo_shortcut());
    draw_settled(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
}

#[gpui::test]
fn b161_identity_change_clears_over_limit_text_check_and_notice(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "id-clear-limit", |_| {});
    setup_thread(
        &mut visual,
        window,
        thread_projection_with_mode("unrestricted"),
    );
    apply_environment(&mut visual, window, agent_environment("ready", 2));

    let oversized = "a".repeat(BIG_CHARS);
    set_composer_text(&mut visual, window, &oversized);
    assert!(
        visual
            .debug_bounds(composer_texts::COMPOSER_LIMIT_NOTICE_ID)
            .is_some(),
        "over-limit notice must show before identity change"
    );

    send_snapshot(
        &mut visual,
        window,
        ConnectionState::Connected,
        Some(SECOND_ENV_ID),
    );
    wait_no_saved_thread_texts(&mut visual, window, &dir, "after clearing oversized text");

    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
    assert!(
        visual
            .debug_bounds(composer_texts::COMPOSER_LIMIT_NOTICE_ID)
            .is_none(),
        "over-limit notice must clear when text check resets"
    );
}

#[gpui::test]
fn b161_first_connection_and_same_identity_reconnect_keep_text(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "id-keep-same", |_| {});
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_shell_event(
            snapshot_event(ConnectionState::Connecting, None),
            Duration::ZERO,
            cx,
        );
        view.apply_catalog_data(live_catalog(&[THREAD_ID]), cx);
        view.open_route(
            Route::Thread {
                environment_id: ENVIRONMENT_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(
            Some(thread_data(
                THREAD_ID,
                thread_projection_with_mode("ask_first"),
            )),
            cx,
        );
    });
    support::activate(&mut visual);
    draw_settled(&mut visual);

    visual.simulate_input("keep across first connect");
    draw_settled(&mut visual);

    // First connection (None -> env-1) keeps composer text.
    send_snapshot(
        &mut visual,
        window,
        ConnectionState::Connected,
        Some(ENVIRONMENT_ID),
    );
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("keep across first connect")
    );

    // Drop and reconnect with the same identity keeps composer text and undo.
    send_snapshot(&mut visual, window, ConnectionState::Reconnecting, None);
    send_snapshot(
        &mut visual,
        window,
        ConnectionState::Connected,
        Some(ENVIRONMENT_ID),
    );
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("keep across first connect")
    );
    let (undo_depth, _) = composer_undo_and_ime(&mut visual, window);
    assert!(undo_depth > 0, "same identity reconnect keeps undo history");

    // A later identity change after a None snapshot still clears the old identity.
    send_snapshot(&mut visual, window, ConnectionState::Reconnecting, None);
    send_snapshot(
        &mut visual,
        window,
        ConnectionState::Connected,
        Some(SECOND_ENV_ID),
    );
    wait_no_saved_thread_texts(&mut visual, window, &dir, "after drop then new identity");
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
}

#[gpui::test]
fn b161_in_flight_send_and_pending_save_save_no_old_text_after_identity_change(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual) = open_window(cx, "id-clear-send", |_| {});
    setup_thread(
        &mut visual,
        window,
        thread_projection_with_mode("unrestricted"),
    );
    apply_environment(&mut visual, window, agent_environment("ready", 2));
    let send_call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(send_call.clone());
    });

    visual.simulate_input("old sent text");
    draw_settled(&mut visual);
    support::press(&mut visual, "enter");
    draw_settled(&mut visual);
    let calls = wait_send_calls(&mut visual, window, &send_call, 1);
    let command_id = calls[0].0.clone();

    send_snapshot(
        &mut visual,
        window,
        ConnectionState::Connected,
        Some(SECOND_ENV_ID),
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_send_result(
            &command_id,
            Err(ClientError::runtime("connection lost")),
            cx,
        );
    });
    wait_no_saved_thread_texts(&mut visual, window, &dir, "after late send failure");

    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
    let early = with_main_view(&mut visual, window, |view, _window, cx| {
        view.timeline_early_message_id(cx)
    });
    assert!(early.is_none(), "early row of old identity must clear");

    // Also test a send still in Saving state before poll delivers its save outcome.
    let (dir2, window2, mut visual2) = open_window(cx, "id-clear-saving", |_| {});
    setup_thread(
        &mut visual2,
        window2,
        thread_projection_with_mode("unrestricted"),
    );
    apply_environment(&mut visual2, window2, agent_environment("ready", 2));
    let send_call2 = Arc::new(RecordingSendCall::new(dir2.path()));
    with_main_view(&mut visual2, window2, |view, _window, _cx| {
        view.set_send_call(send_call2.clone());
    });
    visual2.simulate_input("old saving text");
    draw_settled(&mut visual2);
    support::press(&mut visual2, "enter");
    draw_settled(&mut visual2);
    send_snapshot(
        &mut visual2,
        window2,
        ConnectionState::Connected,
        Some(SECOND_ENV_ID),
    );
    wait_no_saved_thread_texts(
        &mut visual2,
        window2,
        &dir2,
        "after cancelled save-before-send",
    );
    assert!(
        send_call2.requests().is_empty(),
        "stale save-before-send must not launch send after identity change"
    );
    assert_eq!(composer_text(&mut visual2, window2).as_deref(), Some(""));
}

#[gpui::test]
fn b161_in_flight_decline_saves_no_old_text_after_identity_change(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "id-clear-decline", |_| {});
    setup_thread(&mut visual, window, approval_projection());
    apply_environment(&mut visual, window, agent_environment("ready", 2));
    let answer_calls = Arc::new(Mutex::new(Vec::new()));
    let send_call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.set_timeline_answer_port(
            Box::new(RecordingAnswerPort {
                calls: Arc::clone(&answer_calls),
            }),
            cx,
        );
        view.set_send_call(send_call.clone());
    });
    draw_settled(&mut visual);

    visual.simulate_input("old decline text");
    draw_settled(&mut visual);
    support::press(&mut visual, "enter");
    draw_settled(&mut visual);
    let decline_id = answer_calls
        .lock()
        .expect("answer calls")
        .first()
        .expect("decline command started")
        .command_id
        .clone();

    send_snapshot(
        &mut visual,
        window,
        ConnectionState::Connected,
        Some(SECOND_ENV_ID),
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::ApprovalAnswer {
                command_id: decline_id,
                result: Ok(AnswerApprovalRequestReply { cursor: 2 }),
            },
            Duration::ZERO,
            cx,
        );
    });
    wait_no_saved_thread_texts(&mut visual, window, &dir, "after late decline reply");

    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
    assert!(
        send_call.requests().is_empty(),
        "late decline reply must not send old text"
    );
}

#[gpui::test]
fn b161_in_flight_mode_change_saves_no_old_text_after_identity_change(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "id-clear-mode", |_| {});
    setup_thread(
        &mut visual,
        window,
        thread_projection_with_mode("unrestricted"),
    );
    apply_environment(&mut visual, window, agent_environment("ready", 2));
    let mode_call = Arc::new(RecordingModeCall::default());
    let send_call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_set_permission_mode_call(mode_call.clone());
        view.set_send_call(send_call.clone());
    });

    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    click(&mut visual, chooser_texts::CHOOSER_MODE_CONTROL_ID);
    click(&mut visual, "permission-mode-row-0");
    visual.simulate_input("old mode text");
    draw_settled(&mut visual);
    support::press(&mut visual, "enter");
    draw_settled(&mut visual);
    let mode_id = mode_call
        .calls()
        .first()
        .expect("mode command started")
        .0
        .clone();

    send_snapshot(
        &mut visual,
        window,
        ConnectionState::Connected,
        Some(SECOND_ENV_ID),
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::SetThreadPermissionMode {
                command_id: mode_id,
                result: Ok(SetThreadPermissionModeReply { cursor: 2 }),
            },
            Duration::ZERO,
            cx,
        );
    });
    wait_no_saved_thread_texts(&mut visual, window, &dir, "after late mode reply");

    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
    assert!(
        send_call.requests().is_empty(),
        "late mode reply must not send old text"
    );
    assert_eq!(
        mode_call.calls().len(),
        1,
        "late mode reply must not start a follow-up mode command"
    );
}
