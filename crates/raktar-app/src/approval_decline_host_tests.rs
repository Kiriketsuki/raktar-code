use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{AppContext, TestAppContext, VisualTestContext};
use raktar_client::{
    CatalogPhase, ConnectionState, ConnectionUpdate, PermissionMode, SendMessageInput,
    SetThreadPermissionModeInput, SetThreadPermissionModeReply, StopThreadInput, ThreadPhase,
};
use serde_json::{Value, json};

use crate::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use crate::approval_decline_texts;
use crate::catalog_data::PresentedRunRow;
use crate::composer_host::SendMessageCall;
use crate::local_connection::LocalConnectionView;
use crate::main_window::{AppRuntime, MainWindow, open_main_window};
use crate::permission_mode_view::SetPermissionModeCall;
use crate::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use crate::shell_runner::{ShellEvent, ShellSnapshot};
use crate::stop_host::StopCall;
use crate::window_placement::{PlacementTracker, initial_placement};

const ENV_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const THREAD_ID: &str = "t1";

type AnswerCalls = Rc<RefCell<Vec<ApprovalAnswerCall>>>;

struct RecordingAnswerPort {
    calls: AnswerCalls,
}

impl RecordingAnswerPort {
    fn new() -> (Self, AnswerCalls) {
        let calls = Rc::new(RefCell::new(Vec::new()));
        (
            Self {
                calls: Rc::clone(&calls),
            },
            calls,
        )
    }
}

impl ApprovalAnswerPort for RecordingAnswerPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.calls.borrow_mut().push(call);
        Ok(())
    }
}

#[derive(Default)]
struct RecordingSend {
    requests: Mutex<Vec<(String, SendMessageInput)>>,
}

impl RecordingSend {
    fn requests(&self) -> Vec<(String, SendMessageInput)> {
        self.requests.lock().expect("requests").clone()
    }
}

impl SendMessageCall for RecordingSend {
    fn start_send_message(&self, command_id: String, input: SendMessageInput) {
        self.requests
            .lock()
            .expect("requests")
            .push((command_id, input));
    }
}

fn draw(visual: &mut VisualTestContext) {
    for _ in 0..3 {
        visual.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        visual.run_until_parked();
    }
}

fn one_card_projection() -> Value {
    json!({
        "thread": {
            "thread_id": THREAD_ID,
            "provider": "local",
            "model": "m1",
            "permission_mode": "unrestricted"
        },
        "runs": [{"run_id": "r1", "ordinal": 1, "status": "running"}],
        "pending_requests": [{
            "request_id": "req-1",
            "kind": "command",
            "state": "pending",
            "answer_state": "live",
            "created_at": "2026-12-24T12:00:00Z"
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
                "detail": "echo one",
                "reason": "Need permission.",
                "paths_unknown": false,
                "started_at": "2026-12-24T12:00:00Z"
            },
            "updated_at": "2026-12-24T12:00:00Z"
        }],
        "position": 1
    })
}

fn open_thread_window(cx: &mut TestAppContext) -> (gpui::AnyWindowHandle, VisualTestContext) {
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None,
            PlacementTracker::new(initial_placement(None, None, None, &[])),
            None,
            Instant::now(),
        ));
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    let connection = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Connected,
        failure: None,
        retry_delay: None,
        identity: Some(ENV_ID.to_string()),
        address_generation: 0,
    });
    let catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Project".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow::plain(THREAD_ID, PROJECT_ID, "Thread")].into(),
    };
    let data = ThreadData {
        environment_id: Some(ENV_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Thread".to_string()),
        note: None,
        projection: Some(Arc::new(one_card_projection())),
        item_overrides: None,
    };
    visual
        .update_window(window, |root, window, cx| {
            let main = root.downcast::<MainWindow>().map_err(|_| ()).expect("main");
            main.update(cx, |view, cx| {
                view.welcome_start_without_agent(cx);
                view.apply_shell_event(
                    ShellEvent::Snapshot(ShellSnapshot {
                        view: connection,
                        server_ready: true,
                        readiness_seen: true,
                    }),
                    Duration::ZERO,
                    cx,
                );
                view.apply_catalog_data(catalog, cx);
                view.open_route(
                    Route::Thread {
                        environment_id: ENV_ID.to_string(),
                        thread_id: THREAD_ID.to_string(),
                    },
                    window,
                    cx,
                );
                view.apply_thread_data(Some(data), cx);
            });
        })
        .expect("setup");
    draw(&mut visual);
    (window, visual)
}

#[gpui::test]
fn s2_second_guard_blocks_message_when_mode_change_waits_during_declines(cx: &mut TestAppContext) {
    let (window, mut visual) = open_thread_window(cx);
    let (port, answers) = RecordingAnswerPort::new();
    let send_call = Arc::new(RecordingSend::default());
    visual
        .update_window(window, |root, _window, cx| {
            let main = root.downcast::<MainWindow>().map_err(|_| ()).expect("main");
            main.update(cx, |view, cx| {
                view.set_timeline_answer_port(Box::new(port), cx);
                view.set_send_call(send_call.clone());
                view.replace_composer_text("Hold this send", cx);
                view.on_composer_send(cx);
            });
        })
        .expect("send");
    draw(&mut visual);
    assert_eq!(answers.borrow().len(), 1);
    let cmd = answers.borrow()[0].command_id.clone();

    visual
        .update_window(window, |root, _window, cx| {
            let main = root.downcast::<MainWindow>().map_err(|_| ()).expect("main");
            main.update(cx, |view, cx| {
                view.composer
                    .mode_states
                    .get_mut(THREAD_ID)
                    .expect("mode state")
                    .choose_mode(PermissionMode::AskFirst);
                view.finish_timeline_answer(&cmd, Ok(()), cx);
            });
        })
        .expect("finish");
    draw(&mut visual);

    assert!(send_call.requests().is_empty());
    let (text, notices) = visual
        .update_window(window, |root, _window, cx| {
            let main = root.downcast::<MainWindow>().map_err(|_| ()).expect("main");
            main.read_with(cx, |view, cx| {
                let text = view
                    .composer_view()
                    .map(|composer| composer.read_with(cx, |c, cx| c.text(cx)))
                    .unwrap_or_default();
                (text, view.notice_texts(cx))
            })
        })
        .expect("read");
    assert_eq!(text, "Hold this send");
    assert!(notices.contains(&approval_decline_texts::DECLINE_MODE_CHANGED_TEXT.to_string()));
}

#[gpui::test]
fn s10_hold_timer_waking_early_schedules_again_until_delay_passes(cx: &mut TestAppContext) {
    let (window, mut visual) = open_thread_window(cx);
    visual
        .update_window(window, |root, window, cx| {
            window.activate_window();
            let main = root.downcast::<MainWindow>().map_err(|_| ()).expect("main");
            main.update(cx, |view, cx| {
                view.sync_composer_focus_for_approvals(window, cx);
                let now = view.approval_hold_now(cx);
                view.composer
                    .approval_decline
                    .hold
                    .on_composer_focus_changed(true, now);
                view.composer.approval_decline.hold.on_text_changed(now);
                view.composer
                    .approval_decline
                    .hold
                    .observe_pending(&["req-1".to_string(), "req-early".to_string()], now);
                view.schedule_approval_hold_timer(cx);
                let current_gen = view.composer.approval_decline.hold_timer_gen;
                // Simulate an early wake before the 1.5 s deadline.
                view.on_approval_hold_timer_fired(current_gen, cx);
                assert!(view.composer.approval_decline.hold.is_held("req-early"));
                assert!(view.composer.approval_decline.hold_timer_gen > current_gen);
            });
        })
        .expect("early wake");
    visual
        .executor()
        .advance_clock(Duration::from_millis(1_500));
    visual.run_until_parked();
    let still_held = visual
        .update_window(window, |root, _window, cx| {
            let main = root.downcast::<MainWindow>().map_err(|_| ()).expect("main");
            main.read_with(cx, |view, _| {
                view.composer.approval_decline.hold.is_held("req-early")
            })
        })
        .expect("check");
    assert!(!still_held);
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

#[derive(Default)]
struct RecordingStopCall {
    stops: Mutex<Vec<(String, StopThreadInput)>>,
}

impl StopCall for RecordingStopCall {
    fn start_stop(&self, command_id: String, input: StopThreadInput) {
        self.stops.lock().expect("stops").push((command_id, input));
    }

    fn start_emergency_stop(&self, _command_id: String, _input: raktar_client::EmergencyStopInput) {
    }
}

fn empty_thread_data(revision: u64) -> ThreadData {
    ThreadData {
        environment_id: Some(ENV_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision,
        phase: ThreadPhase::Synchronizing,
        has_projection: false,
        failure: None,
        absent: false,
        title: Some("Thread".to_string()),
        note: None,
        projection: None,
        item_overrides: None,
    }
}

#[gpui::test]
fn v1_thread_data_without_content_during_mode_command_still_declines_visible_card(
    cx: &mut TestAppContext,
) {
    let (window, mut visual) = open_thread_window(cx);
    let (port, answers) = RecordingAnswerPort::new();
    let mode_call = Arc::new(RecordingModeCall::default());
    let send_call = Arc::new(RecordingSend::default());
    visual
        .update_window(window, |root, _window, cx| {
            let main = root.downcast::<MainWindow>().map_err(|_| ()).expect("main");
            main.update(cx, |view, cx| {
                view.set_timeline_answer_port(Box::new(port), cx);
                view.set_set_permission_mode_call(mode_call.clone());
                view.set_send_call(send_call.clone());
                view.composer
                    .mode_states
                    .get_mut(THREAD_ID)
                    .expect("mode state")
                    .choose_mode(PermissionMode::AskFirst);
                view.replace_composer_text("Must decline req-1", cx);
                view.on_composer_send(cx);
            });
        })
        .expect("send");
    draw(&mut visual);
    let mode_cmd = mode_call.calls()[0].0.clone();

    visual
        .update_window(window, |root, _window, cx| {
            let main = root.downcast::<MainWindow>().map_err(|_| ()).expect("main");
            main.update(cx, |view, cx| {
                view.apply_thread_data(Some(empty_thread_data(2)), cx);
                view.apply_shell_event(
                    ShellEvent::SetThreadPermissionMode {
                        command_id: mode_cmd,
                        result: Ok(SetThreadPermissionModeReply { cursor: 2 }),
                    },
                    Duration::ZERO,
                    cx,
                );
            });
        })
        .expect("mode reply");
    draw(&mut visual);

    assert_eq!(answers.borrow().len(), 1);
    assert_eq!(answers.borrow()[0].input.request_id, "req-1");
    assert!(send_call.requests().is_empty());
}

#[gpui::test]
fn v3_choose_send_stop_reply_other_client_narrows_then_send_sends_no_mode_command(
    cx: &mut TestAppContext,
) {
    let (window, mut visual) = open_thread_window(cx);
    let mode_call = Arc::new(RecordingModeCall::default());
    let send_call = Arc::new(RecordingSend::default());
    let stop_call = Arc::new(RecordingStopCall::default());
    let mut row = ThreadRow::plain(THREAD_ID, PROJECT_ID, "Thread");
    row.presented_run = Some(PresentedRunRow {
        run_id: "r1".to_string(),
        status: "running".to_string(),
        ..PresentedRunRow::default()
    });
    let catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Project".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![row].into(),
    };
    let initial_ask = json!({
        "thread": {
            "thread_id": THREAD_ID,
            "provider": "local",
            "model": "m1",
            "permission_mode": "ask_first"
        },
        "runs": [{"run_id": "r1", "ordinal": 1, "status": "running"}],
        "pending_requests": [],
        "items": [],
        "position": 2
    });
    visual
        .update_window(window, |root, _window, cx| {
            let main = root.downcast::<MainWindow>().map_err(|_| ()).expect("main");
            main.update(cx, |view, cx| {
                view.set_set_permission_mode_call(mode_call.clone());
                view.set_send_call(send_call.clone());
                view.set_stop_call(stop_call.clone());
                view.apply_catalog_data(catalog, cx);
                view.apply_thread_data(
                    Some(ThreadData {
                        environment_id: Some(ENV_ID.to_string()),
                        thread_id: THREAD_ID.to_string(),
                        revision: 2,
                        phase: ThreadPhase::Live,
                        has_projection: true,
                        failure: None,
                        absent: false,
                        title: Some("Thread".to_string()),
                        note: None,
                        projection: Some(Arc::new(initial_ask)),
                        item_overrides: None,
                    }),
                    cx,
                );
                view.composer
                    .mode_states
                    .get_mut(THREAD_ID)
                    .expect("mode state")
                    .choose_mode(PermissionMode::Unrestricted);
                view.replace_composer_text("Stopped mode send", cx);
                view.on_composer_send(cx);
                view.press_stop_current(cx);
            });
        })
        .expect("send and stop");
    draw(&mut visual);
    assert_eq!(mode_call.calls().len(), 1);
    let mode_cmd = mode_call.calls()[0].0.clone();

    let narrowed = json!({
        "thread": {
            "thread_id": THREAD_ID,
            "provider": "local",
            "model": "m1",
            "permission_mode": "ask_first"
        },
        "runs": [],
        "pending_requests": [],
        "items": [],
        "position": 5
    });
    visual
        .update_window(window, |root, _window, cx| {
            let main = root.downcast::<MainWindow>().map_err(|_| ()).expect("main");
            main.update(cx, |view, cx| {
                view.apply_shell_event(
                    ShellEvent::SetThreadPermissionMode {
                        command_id: mode_cmd,
                        result: Ok(SetThreadPermissionModeReply { cursor: 3 }),
                    },
                    Duration::ZERO,
                    cx,
                );
                view.apply_thread_data(
                    Some(ThreadData {
                        environment_id: Some(ENV_ID.to_string()),
                        thread_id: THREAD_ID.to_string(),
                        revision: 3,
                        phase: ThreadPhase::Live,
                        has_projection: true,
                        failure: None,
                        absent: false,
                        title: Some("Thread".to_string()),
                        note: None,
                        projection: Some(Arc::new(narrowed)),
                        item_overrides: None,
                    }),
                    cx,
                );
                view.on_composer_send(cx);
            });
        })
        .expect("reply narrow and send");
    draw(&mut visual);

    assert_eq!(mode_call.calls().len(), 1);
}

#[gpui::test]
fn v7_second_guard_blocks_message_even_when_thread_has_no_content(cx: &mut TestAppContext) {
    let (window, mut visual) = open_thread_window(cx);
    let (port, answers) = RecordingAnswerPort::new();
    let send_call = Arc::new(RecordingSend::default());
    visual
        .update_window(window, |root, _window, cx| {
            let main = root.downcast::<MainWindow>().map_err(|_| ()).expect("main");
            main.update(cx, |view, cx| {
                view.set_timeline_answer_port(Box::new(port), cx);
                view.set_send_call(send_call.clone());
                view.replace_composer_text("Guard with no content", cx);
                view.on_composer_send(cx);
            });
        })
        .expect("send");
    draw(&mut visual);
    let cmd = answers.borrow()[0].command_id.clone();

    visual
        .update_window(window, |root, _window, cx| {
            let main = root.downcast::<MainWindow>().map_err(|_| ()).expect("main");
            main.update(cx, |view, cx| {
                view.apply_thread_data(Some(empty_thread_data(2)), cx);
                view.composer
                    .mode_states
                    .get_mut(THREAD_ID)
                    .expect("mode state")
                    .choose_mode(PermissionMode::AskFirst);
                view.finish_timeline_answer(&cmd, Ok(()), cx);
            });
        })
        .expect("finish");
    draw(&mut visual);

    assert!(send_call.requests().is_empty());
    let notices = visual
        .update_window(window, |root, _window, cx| {
            let main = root.downcast::<MainWindow>().map_err(|_| ()).expect("main");
            main.read_with(cx, |view, cx| view.notice_texts(cx))
        })
        .expect("read");
    assert!(notices.contains(&approval_decline_texts::DECLINE_MODE_CHANGED_TEXT.to_string()));
}
