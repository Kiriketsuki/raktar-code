//! Proof test for cancelling an unseen second approval request on steer restart.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use raktar_app::approval_decline_texts;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_client::{MessageDelivery, PermissionMode, SendMessageInput};
use serde_json::Value;
use support::composer;
use support::real_server::{
    POLL_STEP, SharedShell, ShellGuard, TempHome, ThreadSpec, WAIT_LIMIT, approval_item_status,
    configure_fake_agent, create_project_and_thread, has_pending_request, open_fresh_window,
    pending_count, projection_has_user_text, record_thread_projection, request_id_for_detail,
    spawn_connected_shell,
};

const AGENT_LOG_FILE: &str = "agent.log";
const SECOND_GATE_FILE: &str = "second-request.go";
const PROJECT_ID: &str = "project-proof-a17";
const THREAD_ID: &str = "thread-proof-a17";
const FIRST_MESSAGE_ID: &str = "message-start";
const FIRST_MESSAGE_TEXT: &str = "start";
const STEER_TEXT: &str = "Take a new direction";
const FIRST_REQUEST_JSON_ID: &str = "1001";
const SECOND_REQUEST_JSON_ID: &str = "1002";
const FIRST_DETAIL: &str = "echo first";
const SECOND_DETAIL: &str = "echo second";
const CARD_TITLE: &str = "Command approval request";
const ALLOW_ONCE_MARKER: &str = "allow-once";
const STATUS_CANCELLED: &str = "cancelled";
const STATUS_COMPLETED: &str = "completed";

struct Harness {
    _guard: ShellGuard,
    _home: TempHome,
    shell: SharedShell,
    log_path: PathBuf,
    gate_path: PathBuf,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    started: Instant,
    environment_id: String,
    latest_projection: Option<Value>,
    held_events: Vec<ShellEvent>,
}

fn two_approvals_args(log_path: &Path, gate_path: &Path) -> Vec<String> {
    vec![
        "--turn-script".to_string(),
        "two-approvals".to_string(),
        "--request-log".to_string(),
        log_path.to_string_lossy().into_owned(),
        "--second-wait-for".to_string(),
        gate_path.to_string_lossy().into_owned(),
    ]
}

fn start_harness(cx: &mut TestAppContext, name: &str) -> (Harness, String) {
    let home = TempHome::new(name);
    let log_path = home.path().join(AGENT_LOG_FILE);
    let gate_path = home.path().join(SECOND_GATE_FILE);
    let (shell, guard, mut events, environment_id) = spawn_connected_shell(home.path());
    let agent_args = two_approvals_args(&log_path, &gate_path);
    let model = configure_fake_agent(&shell, &mut events, "Two approval agent", agent_args);
    let spec = ThreadSpec {
        project_id: PROJECT_ID,
        thread_id: THREAD_ID,
        title: "Approval thread",
        permission_mode: PermissionMode::AskFirst,
    };
    create_project_and_thread(
        &shell,
        &mut events,
        &home.path().join("workspace"),
        model,
        &spec,
    );
    let (window, visual) = open_fresh_window(cx, home.path());
    let mut harness = Harness {
        _guard: guard,
        _home: home,
        shell,
        log_path,
        gate_path,
        window,
        visual,
        started: Instant::now(),
        environment_id,
        latest_projection: None,
        held_events: Vec::new(),
    };
    harness.install_ports_and_open_thread(events);
    let first_id = harness.send_start_and_wait_first_card();
    (harness, first_id)
}

impl Harness {
    fn install_ports_and_open_thread(&mut self, initial_events: Vec<ShellEvent>) {
        let port = Box::new(self.shell.clone());
        let send_call = Arc::new(self.shell.clone());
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
            view.set_timeline_answer_port(port, cx);
            view.set_send_call(send_call);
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
        self.apply_events(events);
    }

    fn pump_withholding_request(&mut self, withheld_id: &str) {
        self.shell
            .with(|handle| self.held_events.extend(handle.drain_events()));
        let queued = std::mem::take(&mut self.held_events);
        let (withheld, deliver): (Vec<_>, Vec<_>) = queued
            .into_iter()
            .partition(|event| event_has_pending_request(event, withheld_id));
        self.held_events = withheld;
        self.apply_events(deliver);
    }

    fn apply_events(&mut self, events: Vec<ShellEvent>) {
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
            assert!(Instant::now() < deadline, "{}", self.timeout_message(label));
            thread::sleep(POLL_STEP);
        }
    }

    fn wait_pumped_withholding(
        &mut self,
        withheld_id: &str,
        label: &str,
        mut done: impl FnMut(&mut Self) -> bool,
    ) {
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            self.pump_withholding_request(withheld_id);
            if done(self) {
                return;
            }
            assert!(Instant::now() < deadline, "{}", self.timeout_message(label));
            thread::sleep(POLL_STEP);
        }
    }

    fn timeout_message(&self, label: &str) -> String {
        let lines = self.log_lines();
        format!("timed out waiting for {label}, agent log: {lines:?}")
    }

    fn send_start_and_wait_first_card(&mut self) -> String {
        self.shell.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .start_send_message(
                    "cmd-start".to_string(),
                    SendMessageInput {
                        thread_id: THREAD_ID.to_string(),
                        message_id: FIRST_MESSAGE_ID.to_string(),
                        text: FIRST_MESSAGE_TEXT.to_string(),
                        delivery: MessageDelivery::Automatic,
                    },
                )
                .expect("send start message");
        });
        let mut first_id = None;
        self.wait_pumped("single visible approval card and note", |harness| {
            let Some(id) = harness
                .latest_projection
                .as_ref()
                .and_then(only_first_pending_id)
            else {
                return false;
            };
            let has_note = harness
                .visual
                .debug_bounds(approval_decline_texts::COMPOSER_APPROVAL_NOTE_ID)
                .is_some();
            if !has_note {
                return false;
            }
            let tree = support::a11y_tree(&mut harness.visual);
            if tree.matches(CARD_TITLE).count() != 1
                || !tree.contains(approval_decline_texts::COMPOSER_APPROVAL_NOTE_ONE)
            {
                return false;
            }
            first_id = Some(id);
            true
        });
        first_id.expect("first pending request id")
    }

    fn release_second_request_and_wait_buffered(&mut self, first_id: &str) -> String {
        fs::write(&self.gate_path, b"go").expect("release second request gate");
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            self.shell
                .with(|handle| self.held_events.extend(handle.drain_events()));
            if let Some((seen_first, second)) = buffered_two_pending_ids(&self.held_events) {
                assert_eq!(seen_first, first_id);
                return second;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for server to emit both pending requests"
            );
            thread::sleep(POLL_STEP);
        }
    }

    fn focus_composer(&mut self) {
        composer::with_main_view(&mut self.visual, self.window, |view, window, cx| {
            if let Some(composer_view) = view.composer_view() {
                let focus = composer_view.read_with(cx, |composer, cx| composer.focus_handle(cx));
                window.focus(&focus, cx);
            }
        });
        support::draw(&mut self.visual);
    }

    fn type_and_send(&mut self, text: &str) {
        self.focus_composer();
        self.visual.simulate_input(text);
        support::draw(&mut self.visual);
        support::press(&mut self.visual, "enter");
        support::draw(&mut self.visual);
    }

    fn log_lines(&self) -> Vec<String> {
        fs::read_to_string(&self.log_path)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn shutdown(self) {
        self.shell.shutdown();
    }
}

fn event_has_pending_request(event: &ShellEvent, request_id: &str) -> bool {
    let ShellEvent::Thread(Some(data)) = event else {
        return false;
    };
    if data.thread_id != THREAD_ID {
        return false;
    }
    data.content()
        .is_some_and(|content| has_pending_request(content, request_id))
}

fn buffered_two_pending_ids(events: &[ShellEvent]) -> Option<(String, String)> {
    events.iter().find_map(|event| {
        let ShellEvent::Thread(Some(data)) = event else {
            return None;
        };
        if data.thread_id != THREAD_ID {
            return None;
        }
        data.content().and_then(two_pending_ids)
    })
}

fn only_first_pending_id(projection: &Value) -> Option<String> {
    if pending_count(projection) != 1 || request_id_for_detail(projection, SECOND_DETAIL).is_some()
    {
        return None;
    }
    let first = request_id_for_detail(projection, FIRST_DETAIL)?;
    has_pending_request(projection, &first).then_some(first)
}

fn two_pending_ids(projection: &Value) -> Option<(String, String)> {
    if pending_count(projection) != 2 {
        return None;
    }
    let first = request_id_for_detail(projection, FIRST_DETAIL)?;
    let second = request_id_for_detail(projection, SECOND_DETAIL)?;
    (has_pending_request(projection, &first) && has_pending_request(projection, &second))
        .then_some((first, second))
}

fn first_run_completed(projection: &Value) -> bool {
    projection
        .get("runs")
        .and_then(Value::as_array)
        .is_some_and(|runs| {
            runs.iter()
                .any(|run| run.get("status").and_then(Value::as_str) == Some(STATUS_COMPLETED))
        })
}

fn line_index(lines: &[String], expected: &str) -> usize {
    lines
        .iter()
        .position(|line| line == expected)
        .unwrap_or_else(|| panic!("missing log line {expected} in {lines:?}"))
}

fn assert_a17_log(lines: &[String], expected_prompt: &str) {
    assert!(
        !lines.iter().any(|line| line.contains(ALLOW_ONCE_MARKER)),
        "neither request may be allowed: {lines:?}"
    );
    let start_idx = line_index(lines, &format!("prompt:{FIRST_MESSAGE_TEXT}"));
    let first_answer_idx = line_index(
        lines,
        &format!("answer:{FIRST_REQUEST_JSON_ID}:reject-once"),
    );
    let second_answer_idx =
        line_index(lines, &format!("answer:{SECOND_REQUEST_JSON_ID}:cancelled"));
    let steer_prompt_idx = line_index(lines, expected_prompt);
    assert!(start_idx < first_answer_idx);
    assert!(first_answer_idx < steer_prompt_idx);
    assert!(second_answer_idx < steer_prompt_idx);
}

fn assert_one_card_visible(harness: &mut Harness) {
    let projection = harness
        .latest_projection
        .as_ref()
        .expect("app projection before steer");
    assert_eq!(pending_count(projection), 1);
    assert_eq!(
        support::a11y_tree(&mut harness.visual)
            .matches(CARD_TITLE)
            .count(),
        1
    );
}

#[gpui::test]
fn spec12_a17_02_unseen_second_request_cancelled_on_steer_restart(cx: &mut TestAppContext) {
    let (mut harness, first_id) = start_harness(cx, "a17-02");
    let second_id = harness.release_second_request_and_wait_buffered(&first_id);
    assert_one_card_visible(&mut harness);
    harness.type_and_send(STEER_TEXT);
    let expected_prompt = format!("prompt:{STEER_TEXT}");
    let expected_cancel = format!("answer:{SECOND_REQUEST_JSON_ID}:cancelled");
    harness.wait_pumped_withholding(&second_id, "decline, cancel, and steer turn", |harness| {
        let Some(projection) = harness.latest_projection.as_ref() else {
            return false;
        };
        let lines = harness.log_lines();
        let cleared =
            composer::composer_text(&mut harness.visual, harness.window).as_deref() == Some("");
        pending_count(projection) == 0
            && projection_has_user_text(projection, STEER_TEXT)
            && first_run_completed(projection)
            && lines.iter().any(|line| line == &expected_prompt)
            && lines.iter().any(|line| line == &expected_cancel)
            && cleared
    });
    assert_a17_log(&harness.log_lines(), &expected_prompt);
    let projection = harness
        .latest_projection
        .as_ref()
        .expect("latest projection");
    assert_eq!(
        approval_item_status(projection, &first_id).as_deref(),
        Some(STATUS_CANCELLED)
    );
    assert_eq!(
        approval_item_status(projection, &second_id).as_deref(),
        Some(STATUS_CANCELLED)
    );
    harness.shutdown();
}
