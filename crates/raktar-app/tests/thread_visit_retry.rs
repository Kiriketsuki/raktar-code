mod support;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, AppContext, TestAppContext, VisualTestContext, Window};
use jiff::Timestamp;
use raktar_app::catalog_data::{
    CatalogData, PresentedRunRow, ProjectRow, ServerVisitTime, ThreadRow,
};
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::route_view::Route;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::storage::FileStateStore;
use raktar_app::thread_visit_host::VisitCall;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{
    CatalogPhase, ClientError, ConnectionState, FailureReason, VisitThreadInput, VisitThreadReply,
};
use raktar_wire::{ErrorPayload, ErrorTag};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const BASE_EPOCH_SECONDS: i64 = 1_800_000_000;
const LONG_LIST_COUNT: usize = 80;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-visit-retry-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Default)]
struct RecordingVisitCall {
    calls: Mutex<Vec<(String, VisitThreadInput)>>,
}

impl RecordingVisitCall {
    fn calls(&self) -> Vec<(String, VisitThreadInput)> {
        self.calls.lock().expect("visit calls lock").clone()
    }

    fn count(&self) -> usize {
        self.calls.lock().expect("visit calls lock").len()
    }

    fn last_id(&self) -> String {
        self.calls
            .lock()
            .expect("visit calls lock")
            .last()
            .expect("at least one visit call")
            .0
            .clone()
    }
}

impl VisitCall for RecordingVisitCall {
    fn start_visit(&self, command_id: String, input: VisitThreadInput) {
        self.calls
            .lock()
            .expect("visit calls lock")
            .push((command_id, input));
    }
}

fn with_main_view<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut gpui::Context<MainWindow>) -> R,
) -> R {
    visual
        .update_window(window, |root, window, cx| {
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main view");
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn open_window(
    cx: &mut TestAppContext,
    name: &str,
) -> (
    TempDir,
    AnyWindowHandle,
    VisualTestContext,
    Arc<RecordingVisitCall>,
) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path.clone());
    let placement = Placement {
        x: 0,
        y: 0,
        width: 1100,
        height: 700,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        install_quit_observer(app);
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    let calls = Arc::new(RecordingVisitCall::default());
    set_connection(&mut visual, window, ConnectionState::Connected);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.set_visit_call(calls.clone());
        view.apply_catalog_data(CatalogData::default(), cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::activate(&mut visual);
    support::draw(&mut visual);
    (dir, window, visual, calls)
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(BASE_EPOCH_SECONDS + seconds).expect("timestamp")
}

fn thread_row(id: &str, updated_s: i64, server_visit: ServerVisitTime) -> ThreadRow {
    ThreadRow {
        thread_id: id.to_string(),
        project_id: "p1".to_string(),
        title: format!("Thread {id}"),
        created_at: Some(at(1)),
        updated_at: Some(at(updated_s)),
        last_visited_at: server_visit,
        ..Default::default()
    }
}

fn catalog(threads: Vec<ThreadRow>) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Harbor Notes".to_string(),
            workspace_root: String::new(),
            updated_at: Some(at(1)),
        }]
        .into(),
        threads: threads.into(),
    }
}

fn set_connection(visual: &mut VisualTestContext, window: AnyWindowHandle, state: ConnectionState) {
    with_main_view(visual, window, |view, _window, cx| {
        let snapshot = ShellSnapshot {
            view: LocalConnectionView {
                state,
                identity: Some("env-1".to_string()),
                ..LocalConnectionView::initial()
            },
            server_ready: true,
            readiness_seen: true,
        };
        view.apply_shell_event(ShellEvent::Snapshot(snapshot), Duration::ZERO, cx);
    });
}

fn apply_catalog(visual: &mut VisualTestContext, window: AnyWindowHandle, data: CatalogData) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(data, cx);
    });
}

fn open_thread(visual: &mut VisualTestContext, window: AnyWindowHandle, thread_id: &str) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: thread_id.to_string(),
            },
            window,
            cx,
        );
    });
}

fn send_visit_reply(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    command_id: String,
    result: Result<VisitThreadReply, ClientError>,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::VisitThread { command_id, result },
            Duration::ZERO,
            cx,
        );
    });
}

fn refused_error() -> ClientError {
    ClientError::server(ErrorPayload::new(ErrorTag::ScopeDenied, "refused"))
}

fn lost_error() -> ClientError {
    ClientError::transport(FailureReason::ConnectionBreak, "connection break")
}

fn advance(visual: &mut VisualTestContext, seconds: u64) {
    visual
        .executor()
        .advance_clock(Duration::from_secs(seconds));
    visual.run_until_parked();
}

fn reconnect(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    set_connection(visual, window, ConnectionState::Reconnecting);
    set_connection(visual, window, ConnectionState::Connected);
}

#[gpui::test]
fn b53_same_connection_does_not_retry_after_refusal_or_ten_seconds(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_window(cx, "same-conn");
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![thread_row("t1", 10, ServerVisitTime::Value(None))]),
    );
    open_thread(&mut visual, window, "t1");
    assert_eq!(calls.count(), 1);
    send_visit_reply(&mut visual, window, calls.last_id(), Err(refused_error()));
    advance(&mut visual, 15);
    assert_eq!(calls.count(), 1);
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![thread_row("t1", 20, ServerVisitTime::Value(None))]),
    );
    advance(&mut visual, 70);
    assert_eq!(calls.count(), 1);
}

#[gpui::test]
fn b53_new_connection_sends_when_ten_seconds_end_with_no_other_event(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_window(cx, "timer-retry");
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![thread_row("t1", 10, ServerVisitTime::Value(None))]),
    );
    open_thread(&mut visual, window, "t1");
    assert_eq!(calls.count(), 1);
    send_visit_reply(&mut visual, window, calls.last_id(), Err(refused_error()));
    advance(&mut visual, 3);
    reconnect(&mut visual, window);
    assert_eq!(calls.count(), 1);
    advance(&mut visual, 6);
    assert_eq!(calls.count(), 1);
    advance(&mut visual, 1);
    let recorded = calls.calls();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[1].1.thread_id, "t1");
    assert_eq!(recorded[1].1.visit_time, at(10).to_string());
}

#[gpui::test]
fn b53_broken_reconnect_before_ten_seconds_keeps_the_wait(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_window(cx, "broken-reconnect");
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![thread_row("t1", 10, ServerVisitTime::Value(None))]),
    );
    open_thread(&mut visual, window, "t1");
    send_visit_reply(&mut visual, window, calls.last_id(), Err(refused_error()));
    advance(&mut visual, 3);
    reconnect(&mut visual, window);
    assert_eq!(calls.count(), 1);
    advance(&mut visual, 2);
    set_connection(&mut visual, window, ConnectionState::Reconnecting);
    advance(&mut visual, 2);
    set_connection(&mut visual, window, ConnectionState::Connected);
    assert_eq!(calls.count(), 1);
    advance(&mut visual, 2);
    assert_eq!(calls.count(), 1);
    advance(&mut visual, 1);
    assert_eq!(calls.count(), 2);
    // A second refusal and disconnect past ten seconds sends at once on reconnect.
    send_visit_reply(&mut visual, window, calls.last_id(), Err(refused_error()));
    set_connection(&mut visual, window, ConnectionState::Reconnecting);
    advance(&mut visual, 11);
    assert_eq!(calls.count(), 2);
    set_connection(&mut visual, window, ConnectionState::Connected);
    assert_eq!(calls.count(), 3);
}

#[gpui::test]
fn b53_reopening_thread_sends_at_once_inside_ten_seconds(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_window(cx, "reopen-at-once");
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![
            thread_row("t1", 10, ServerVisitTime::Value(None)),
            thread_row("t2", 10, ServerVisitTime::Value(Some(at(10)))),
        ]),
    );
    open_thread(&mut visual, window, "t1");
    assert_eq!(calls.count(), 1);
    send_visit_reply(&mut visual, window, calls.last_id(), Err(refused_error()));
    advance(&mut visual, 3);
    open_thread(&mut visual, window, "t2");
    assert_eq!(calls.count(), 1);
    open_thread(&mut visual, window, "t1");
    assert_eq!(calls.count(), 2);
}

#[gpui::test]
fn b53_ten_seconds_starts_at_send_time_and_reopen_is_new_last_try(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_window(cx, "send-time");
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![
            thread_row("t1", 10, ServerVisitTime::Value(None)),
            thread_row("t2", 10, ServerVisitTime::Value(Some(at(10)))),
        ]),
    );
    open_thread(&mut visual, window, "t1");
    let first_id = calls.last_id();
    advance(&mut visual, 4);
    send_visit_reply(&mut visual, window, first_id, Err(refused_error()));
    advance(&mut visual, 1);
    reconnect(&mut visual, window);
    advance(&mut visual, 4);
    assert_eq!(calls.count(), 1);
    advance(&mut visual, 1);
    assert_eq!(calls.count(), 2);
    // Refusal at t = 11s, then reopen at t = 14s starts a new ten-second wait.
    advance(&mut visual, 1);
    send_visit_reply(&mut visual, window, calls.last_id(), Err(refused_error()));
    advance(&mut visual, 3);
    open_thread(&mut visual, window, "t2");
    open_thread(&mut visual, window, "t1");
    assert_eq!(calls.count(), 3);
    advance(&mut visual, 1);
    send_visit_reply(&mut visual, window, calls.last_id(), Err(refused_error()));
    advance(&mut visual, 1);
    reconnect(&mut visual, window);
    advance(&mut visual, 7);
    assert_eq!(calls.count(), 3);
    advance(&mut visual, 1);
    assert_eq!(calls.count(), 4);
}

#[gpui::test]
fn b53_lost_call_waits_ten_seconds_after_send_on_new_connection(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_window(cx, "lost-call");
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![thread_row("t1", 10, ServerVisitTime::Value(None))]),
    );
    open_thread(&mut visual, window, "t1");
    let first_id = calls.last_id();
    assert_eq!(calls.count(), 1);
    // Reconnect happens while the first call is still in flight.
    advance(&mut visual, 2);
    reconnect(&mut visual, window);
    assert_eq!(calls.count(), 1);
    advance(&mut visual, 1);
    send_visit_reply(&mut visual, window, first_id, Err(lost_error()));
    advance(&mut visual, 6);
    assert_eq!(calls.count(), 1);
    advance(&mut visual, 1);
    assert_eq!(calls.count(), 2);
}

#[gpui::test]
fn b53_server_last_visit_at_or_after_refused_ends_block_while_older_does_not(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual, calls) = open_window(cx, "server-unblock");
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![thread_row("t1", 10, ServerVisitTime::Value(None))]),
    );
    open_thread(&mut visual, window, "t1");
    send_visit_reply(&mut visual, window, calls.last_id(), Err(refused_error()));
    let mut older = thread_row("t1", 20, ServerVisitTime::Value(Some(at(9))));
    older.presented_run = Some(PresentedRunRow {
        run_id: "r1".to_string(),
        status: "completed".to_string(),
        completed_at: Some(at(20)),
        ..Default::default()
    });
    apply_catalog(&mut visual, window, catalog(vec![older]));
    assert_eq!(calls.count(), 1);
    let mut confirmed = thread_row("t1", 25, ServerVisitTime::Value(Some(at(10))));
    confirmed.presented_run = Some(PresentedRunRow {
        run_id: "r2".to_string(),
        status: "completed".to_string(),
        completed_at: Some(at(25)),
        ..Default::default()
    });
    apply_catalog(&mut visual, window, catalog(vec![confirmed]));
    let recorded = calls.calls();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[1].1.visit_time, at(25).to_string());
}

#[gpui::test]
fn b53_retry_skips_when_unfocused_and_sends_when_focus_returns(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_window(cx, "focus-wait");
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![thread_row("t1", 10, ServerVisitTime::Value(None))]),
    );
    open_thread(&mut visual, window, "t1");
    send_visit_reply(&mut visual, window, calls.last_id(), Err(refused_error()));
    advance(&mut visual, 3);
    reconnect(&mut visual, window);
    visual.deactivate_window();
    visual.run_until_parked();
    advance(&mut visual, 8);
    assert_eq!(calls.count(), 1);
    support::activate(&mut visual);
    assert_eq!(calls.count(), 2);
}

#[gpui::test]
fn b53_retry_skips_when_server_last_visit_already_covers_change(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_window(cx, "focus-covered");
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![thread_row("t1", 10, ServerVisitTime::Value(None))]),
    );
    open_thread(&mut visual, window, "t1");
    send_visit_reply(&mut visual, window, calls.last_id(), Err(refused_error()));
    advance(&mut visual, 3);
    reconnect(&mut visual, window);
    visual.deactivate_window();
    visual.run_until_parked();
    advance(&mut visual, 8);
    assert_eq!(calls.count(), 1);
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![thread_row(
            "t1",
            10,
            ServerVisitTime::Value(Some(at(10))),
        )]),
    );
    support::activate(&mut visual);
    assert_eq!(calls.count(), 1);
}

#[gpui::test]
fn b53_block_of_one_thread_does_not_hold_another_thread_in_long_list(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_window(cx, "isolation");
    let mut threads: Vec<ThreadRow> = (0..LONG_LIST_COUNT)
        .map(|index| {
            thread_row(
                &format!("t{index:03}"),
                10 + index as i64,
                ServerVisitTime::Value(None),
            )
        })
        .collect();
    apply_catalog(&mut visual, window, catalog(threads.clone()));
    support::draw(&mut visual);
    open_thread(&mut visual, window, "t000");
    assert_eq!(calls.count(), 1);
    send_visit_reply(&mut visual, window, calls.last_id(), Err(refused_error()));
    advance(&mut visual, 2);
    open_thread(&mut visual, window, "t079");
    let recorded = calls.calls();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[1].1.thread_id, "t079");
    // Leaving t000 closed means a reconnect and ten seconds do not send for t000.
    send_visit_reply(
        &mut visual,
        window,
        calls.last_id(),
        Ok(VisitThreadReply { cursor: 1 }),
    );
    threads[LONG_LIST_COUNT - 1].last_visited_at =
        ServerVisitTime::Value(Some(at(10 + (LONG_LIST_COUNT - 1) as i64)));
    apply_catalog(&mut visual, window, catalog(threads));
    reconnect(&mut visual, window);
    advance(&mut visual, 10);
    assert_eq!(calls.count(), 2);
}
