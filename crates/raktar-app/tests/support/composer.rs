#![allow(dead_code)]
//! Shared helpers for composer tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, AppContext, Context, TestAppContext, VisualTestContext, Window};
use raktar_app::composer_host::SendMessageCall;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::{ShellEvent, ShellSnapshot};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::window_placement::{PlacementTracker, default_placement};
use raktar_client::{
    CatalogPhase, ClientError, ConnectionState, ConnectionUpdate, FailureReason, SendMessageInput,
    ThreadPhase,
};
use serde_json::{Value, json};

pub static NEXT_ID: AtomicU64 = AtomicU64::new(0);
pub const ENVIRONMENT_ID: &str = "env-1";
pub const PROJECT_ID: &str = "p1";
pub const THREAD_ID: &str = "t1";
pub const OTHER_THREAD_ID: &str = "t2";
pub const WAIT_LIMIT: Duration = Duration::from_secs(5);
pub const WAIT_STEP: Duration = Duration::from_millis(10);
pub const BIG_CHARS: usize = 120_001;

pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-composer-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub struct RecordingSendCall {
    root: PathBuf,
    requests: Mutex<Vec<(String, SendMessageInput)>>,
    saved_before: Mutex<Vec<bool>>,
}

impl RecordingSendCall {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            requests: Mutex::new(Vec::new()),
            saved_before: Mutex::new(Vec::new()),
        }
    }

    pub fn requests(&self) -> Vec<(String, SendMessageInput)> {
        let guard = self.requests.lock().expect("requests lock");
        guard.clone()
    }

    pub fn saved_before(&self) -> Vec<bool> {
        let guard = self.saved_before.lock().expect("saved lock");
        guard.clone()
    }
}

impl SendMessageCall for RecordingSendCall {
    fn start_send_message(&self, command_id: String, input: SendMessageInput) {
        let saved = FileStateStore::new(&self.root)
            .load_state()
            .thread_texts
            .environments
            .values()
            .flat_map(|threads| threads.values())
            .flat_map(|entries| entries.iter())
            .any(|entry| {
                entry.message_id.as_deref() == Some(input.message_id.as_str())
                    && entry.text == input.text
            });
        self.saved_before.lock().expect("saved lock").push(saved);
        self.requests
            .lock()
            .expect("requests lock")
            .push((command_id, input));
    }
}

pub fn install_runtime(cx: &mut TestAppContext, store: FileStateStore) {
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<raktar_app::shell_runner::ShellHandle>,
            PlacementTracker::new(default_placement(None)),
            Some(store),
            Instant::now(),
        ));
    });
}

pub fn open_window(
    cx: &mut TestAppContext,
    name: &str,
    prepare: impl FnOnce(&TempDir),
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    prepare(&dir);
    install_runtime(cx, FileStateStore::new(dir.path()));
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    super::draw(&mut visual);
    (dir, window, visual)
}

pub fn with_main_view<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>) -> R,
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

pub fn connected_snapshot() -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Connected,
        failure: None,
        retry_delay: None,
        identity: Some(ENVIRONMENT_ID.to_string()),
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    })
}

pub fn reconnecting_snapshot() -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Reconnecting,
        failure: Some(ClientError::transport(
            FailureReason::ConnectionBreak,
            "connection break",
        )),
        retry_delay: None,
        identity: Some(ENVIRONMENT_ID.to_string()),
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    })
}

pub fn live_catalog(threads: &[&str]) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor Notes".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: threads
            .iter()
            .map(|thread_id| ThreadRow {
                thread_id: (*thread_id).to_string(),
                project_id: PROJECT_ID.to_string(),
                title: "Release plan".to_string(),
                retired: false,
                created_at: None,
                last_person_message_at: None,
                provider: String::new(),
                presented_run: None,
            })
            .collect::<Vec<_>>()
            .into(),
    }
}

pub fn thread_route(thread_id: &str) -> Route {
    Route::Thread {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: thread_id.to_string(),
    }
}

pub fn thread_data(thread_id: &str, projection: Value) -> ThreadData {
    ThreadData {
        thread_id: thread_id.to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Release plan".to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

pub fn setup_thread(visual: &mut VisualTestContext, window: AnyWindowHandle, projection: Value) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    super::draw(visual);
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(live_catalog(&[THREAD_ID, OTHER_THREAD_ID]), cx);
    });
    super::draw(visual);
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(thread_route(THREAD_ID), window, cx);
    });
    super::draw(visual);
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(thread_data(THREAD_ID, projection)), cx);
    });
    super::draw(visual);
    super::draw(visual);
    super::activate(visual);
    super::draw(visual);
}

pub fn composer_text(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Option<String> {
    with_main_view(visual, window, |view, _window, cx| {
        view.composer_view()
            .map(|composer| composer.read_with(cx, |composer, cx| composer.text(cx)))
    })
}

pub fn composer_focused(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main_view(visual, window, |view, window, cx| {
        view.composer_view().is_some_and(|composer| {
            composer
                .read_with(cx, |composer, cx| composer.focus_handle(cx))
                .is_focused(window)
        })
    })
}

pub fn set_composer_text(visual: &mut VisualTestContext, window: AnyWindowHandle, text: &str) {
    with_main_view(visual, window, |view, _window, cx| {
        view.replace_composer_text(text, cx);
    });
    super::draw(visual);
}

pub fn composer_undo_depth(visual: &mut VisualTestContext, window: AnyWindowHandle) -> usize {
    with_main_view(visual, window, |view, _window, cx| {
        view.composer_view()
            .map(|composer| composer.read_with(cx, |composer, cx| composer.undo_depth(cx)))
            .unwrap_or(0)
    })
}

pub fn open_thread(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    thread_id: &str,
    projection: Value,
) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(thread_route(thread_id), window, cx);
    });
    super::draw(visual);
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(thread_data(thread_id, projection)), cx);
    });
    super::draw(visual);
    super::draw(visual);
}

pub fn user_item(message_id: &str, text: &str) -> Value {
    json!({
        "item_id": message_id,
        "thread_id": THREAD_ID,
        "run_id": "r1",
        "ordinal": 1,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "user",
            "maker": "user",
            "text": text,
            "created_at": "2026-12-23T18:00:00Z"
        },
        "updated_at": "2026-12-23T18:00:00Z"
    })
}

pub fn wait_machines_done(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let ready = wait_for(|| {
        with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(Duration::from_secs(1), cx);
        });
        with_main_view(visual, window, |view, _window, _cx| {
            view.composer_machine_count() == 0
        })
    });
    assert!(ready, "machines end");
    super::draw(visual);
    super::draw(visual);
}

pub fn focus_root(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        let root = view.root_focus().clone();
        window.focus(&root, cx);
    });
    super::draw(visual);
}

pub fn wait_for(mut condition: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < WAIT_LIMIT {
        if condition() {
            return true;
        }
        std::thread::sleep(WAIT_STEP);
    }
    condition()
}

pub fn wait_send_calls(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingSendCall>,
    count: usize,
) -> Vec<(String, SendMessageInput)> {
    let call_for_wait = Arc::clone(call);
    let ready = wait_for(|| {
        with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(Duration::from_secs(1), cx);
        });
        call_for_wait.requests().len() >= count
    });
    assert!(ready, "send call arrives");
    call.requests()
}

pub fn settle_poll(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, _window, cx| {
        view.poll_at(Duration::from_secs(1), cx);
    });
    super::draw(visual);
}
