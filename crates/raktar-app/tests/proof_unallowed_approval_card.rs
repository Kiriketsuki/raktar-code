//! Proof test for approval card rendering when a sibling diff lacks a path.

mod support;

use std::fs;
use std::thread;
use std::time::Instant;

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use raktar_app::approval_texts::{APPROVAL_PATHS_UNKNOWN_NOTE, card_label};
use raktar_app::route_view::Route;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_client::{
    AnswerApprovalRequestInput, ApprovalDecision, MessageDelivery, PermissionMode, SendMessageInput,
};
use serde_json::{Value, json};
use support::composer;
use support::real_server::{
    POLL_STEP, SharedShell, ShellGuard, TempHome, ThreadSpec, WAIT_LIMIT, configure_fake_agent,
    create_project_and_thread, element_aria_label, first_pending_request_id, first_run_status,
    open_fresh_window, record_thread_projection, spawn_connected_shell,
};

const PROJECT_ID: &str = "project-proof-a1-13";
const THREAD_ID: &str = "thread-proof-a1-13";
const WORKSPACE_DIR: &str = "workspace";
const INSIDE_FILE: &str = "inside.txt";
const SAMPLE_TEXT: &str = "text";
const SCRIPTED_TOOL: &str = "scripted-tool";
const EDIT_TITLE: &str = "Edit";
const KIND_EDIT: &str = "edit";
const STATUS_PENDING: &str = "pending";
const GOOD_DIFF_TEXT: &str = "good";
const MISSING_PATH_TEXT: &str = "missing path";
const START_MESSAGE_ID: &str = "message-start";
const START_MESSAGE_TEXT: &str = "Start edit turn";
const CMD_SEND: &str = "cmd-send";
const CMD_DECLINE: &str = "cmd-decline";
const STATUS_COMPLETED: &str = "completed";
const FILE_CHANGE_WORD: &str = "File change";
const CARD_ID_PREFIX: &str = "timeline-approval-card-";
const TEXT_ID_PREFIX: &str = "timeline-approval-text-";
const PATHS_NOTE_ID_PREFIX: &str = "timeline-approval-paths-note-";

struct Session {
    _guard: ShellGuard,
    shell: SharedShell,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    started: Instant,
    environment_id: String,
    latest_projection: Option<Value>,
}

impl Session {
    fn open_thread_with_events(&mut self, initial_events: Vec<ShellEvent>) {
        let route = Route::Thread {
            environment_id: self.environment_id.clone(),
            thread_id: THREAD_ID.to_string(),
        };
        let now = self.started.elapsed();
        let (thread_events, other_events): (Vec<_>, Vec<_>) = initial_events
            .into_iter()
            .partition(|event| matches!(event, ShellEvent::Thread(_)));
        for event in &thread_events {
            record_thread_projection(&mut self.latest_projection, THREAD_ID, event);
        }
        composer::with_main_view(&mut self.visual, self.window, |view, window, cx| {
            for event in other_events {
                view.apply_shell_event(event, now, cx);
            }
            view.open_route(route, window, cx);
            for event in thread_events {
                view.apply_shell_event(event, now, cx);
            }
            view.poll_at(now, cx);
        });
        support::draw(&mut self.visual);
        support::activate(&mut self.visual);
        support::draw(&mut self.visual);
    }

    fn pump_once(&mut self) {
        let events = self.shell.with(ShellHandle::drain_events);
        let now = self.started.elapsed();
        for event in &events {
            record_thread_projection(&mut self.latest_projection, THREAD_ID, event);
        }
        composer::with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            for event in events {
                view.apply_shell_event(event, now, cx);
            }
            view.poll_at(now, cx);
        });
        support::draw(&mut self.visual);
    }

    fn wait_pumped(&mut self, label: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            self.pump_once();
            if done(self) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {label}");
            thread::sleep(POLL_STEP);
        }
    }

    fn send_start_message(&self) {
        let input = SendMessageInput {
            thread_id: THREAD_ID.to_string(),
            message_id: START_MESSAGE_ID.to_string(),
            text: START_MESSAGE_TEXT.to_string(),
            delivery: MessageDelivery::Automatic,
        };
        self.shell.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .start_send_message(CMD_SEND.to_string(), input)
                .expect("send start message");
        });
    }

    fn decline_request(&self, request_id: String) {
        let input = AnswerApprovalRequestInput {
            thread_id: THREAD_ID.to_string(),
            request_id,
            decision: ApprovalDecision::Decline,
        };
        self.shell.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .start_approval_answer(CMD_DECLINE.to_string(), input)
                .expect("decline request");
        });
    }

    fn wait_pending_card(&mut self) -> (String, String) {
        let mut found = None;
        self.wait_pumped("pending file change approval card", |session| {
            let Some(projection) = session.latest_projection.as_ref() else {
                return false;
            };
            let Some(request_id) = first_pending_request_id(projection) else {
                return false;
            };
            let tree = support::a11y_tree(&mut session.visual);
            if element_aria_label(&tree, &format!("{CARD_ID_PREFIX}{request_id}")).is_none() {
                return false;
            }
            found = Some((request_id, tree));
            true
        });
        found.expect("pending approval card")
    }

    fn wait_run_status(&mut self, expected: &str) {
        self.wait_pumped(&format!("run status {expected}"), |session| {
            session
                .latest_projection
                .as_ref()
                .and_then(first_run_status)
                == Some(expected)
        });
    }

    fn shutdown(self) {
        self.shell.shutdown();
    }
}

fn request_paths_unknown(projection: &Value, request_id: &str) -> Option<bool> {
    projection
        .get("items")?
        .as_array()?
        .iter()
        .find(|item| {
            item.get("type").and_then(Value::as_str) == Some("approval_request")
                && item
                    .get("body")
                    .and_then(|body| body.get("request_id"))
                    .and_then(Value::as_str)
                    == Some(request_id)
        })
        .and_then(|item| item.get("body"))
        .and_then(|body| body.get("paths_unknown"))
        .and_then(Value::as_bool)
}

fn sibling_diff_agent_args(inside: &str) -> Vec<String> {
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": EDIT_TITLE,
        "kind": KIND_EDIT,
        "status": STATUS_PENDING,
        "content": [
            {"type": "diff", "path": inside, "newText": GOOD_DIFF_TEXT},
            {"type": "diff", "newText": MISSING_PATH_TEXT},
        ],
    });
    vec![
        "--turn-script".to_string(),
        "full".to_string(),
        "--raw-permission-tool-call".to_string(),
        tool_call.to_string(),
    ]
}

fn assert_unknown_path_card(projection: &Value, request_id: &str, tree: &str, inside: &str) {
    assert_eq!(request_paths_unknown(projection, request_id), Some(true));
    assert_eq!(
        element_aria_label(tree, &format!("{CARD_ID_PREFIX}{request_id}")).as_deref(),
        Some(card_label(FILE_CHANGE_WORD).as_str())
    );
    let detail = element_aria_label(tree, &format!("{TEXT_ID_PREFIX}{request_id}"))
        .expect("approval detail box label");
    assert!(
        detail.contains(inside),
        "expected good path {inside:?} in detail {detail:?}"
    );
    assert_eq!(
        element_aria_label(tree, &format!("{PATHS_NOTE_ID_PREFIX}{request_id}")).as_deref(),
        Some(APPROVAL_PATHS_UNKNOWN_NOTE)
    );
}

#[gpui::test]
// Spec 12 A1 and B3. Show the good path and warning note on the card.
fn spec12_a1_13_card_shows_good_path_and_paths_unknown_note(cx: &mut TestAppContext) {
    let home = TempHome::new("a1-13");
    let workspace = home.path().join(WORKSPACE_DIR);
    let inside = workspace.join(INSIDE_FILE).to_string_lossy().into_owned();
    let (shell, guard, mut events, environment_id) = spawn_connected_shell(home.path());
    let model = configure_fake_agent(
        &shell,
        &mut events,
        "Proof test agent",
        sibling_diff_agent_args(&inside),
    );
    let spec = ThreadSpec {
        project_id: PROJECT_ID,
        thread_id: THREAD_ID,
        title: "Approval card proof",
        permission_mode: PermissionMode::AcceptEdits,
    };
    create_project_and_thread(&shell, &mut events, &workspace, model, &spec);
    fs::write(workspace.join(INSIDE_FILE), SAMPLE_TEXT).expect("write inside file");
    let (window, visual) = open_fresh_window(cx, home.path());
    let mut session = Session {
        _guard: guard,
        shell,
        window,
        visual,
        started: Instant::now(),
        environment_id,
        latest_projection: None,
    };
    session.open_thread_with_events(events);
    session.send_start_message();
    let (request_id, tree) = session.wait_pending_card();
    let projection = session.latest_projection.as_ref().expect("projection");
    assert_unknown_path_card(projection, &request_id, &tree, &inside);
    session.decline_request(request_id);
    session.wait_run_status(STATUS_COMPLETED);
    session.shutdown();
}
