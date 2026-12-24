mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, AppContext, Context, TestAppContext, VisualTestContext, Window};
use raktar_app::composer_host::SendMessageCall;
use raktar_app::composer_texts;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::local_state::{SavedThreadTexts, ThreadTextEntry};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::send_machine::{SendEnd, SendState};
use raktar_app::shell_runner::{ShellEvent, ShellSnapshot};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::window_placement::{PlacementTracker, default_placement};
use raktar_client::{
    CatalogPhase, ClientError, ConnectionState, ConnectionUpdate, FailureReason, MessageDelivery,
    SendMessageInput, SendMessageReply, ThreadPhase,
};
use serde_json::{Value, json};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const ENVIRONMENT_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const THREAD_ID: &str = "t1";
const OTHER_THREAD_ID: &str = "t2";
const WAIT_LIMIT: Duration = Duration::from_secs(5);
const WAIT_STEP: Duration = Duration::from_millis(10);
const BIG_CHARS: usize = 120_001;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-composer-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct RecordingSendCall {
    root: PathBuf,
    requests: Mutex<Vec<(String, SendMessageInput)>>,
    saved_before: Mutex<Vec<bool>>,
}

impl RecordingSendCall {
    fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            requests: Mutex::new(Vec::new()),
            saved_before: Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<(String, SendMessageInput)> {
        let guard = self.requests.lock().expect("requests lock");
        guard.clone()
    }

    fn saved_before(&self) -> Vec<bool> {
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

fn install_runtime(cx: &mut TestAppContext, store: FileStateStore) {
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<raktar_app::shell_runner::ShellHandle>,
            PlacementTracker::new(default_placement(None)),
            Some(store),
            Instant::now(),
        ));
    });
}

fn open_window(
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
    support::draw(&mut visual);
    (dir, window, visual)
}

fn with_main_view<R>(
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

fn connected_snapshot() -> ShellEvent {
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

fn reconnecting_snapshot() -> ShellEvent {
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

fn live_catalog(threads: &[&str]) -> CatalogData {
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
            })
            .collect::<Vec<_>>()
            .into(),
    }
}

fn thread_route(thread_id: &str) -> Route {
    Route::Thread {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: thread_id.to_string(),
    }
}

fn thread_data(thread_id: &str, projection: Value) -> ThreadData {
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

fn setup_thread(visual: &mut VisualTestContext, window: AnyWindowHandle, projection: Value) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(live_catalog(&[THREAD_ID, OTHER_THREAD_ID]), cx);
    });
    support::draw(visual);
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(thread_route(THREAD_ID), window, cx);
    });
    support::draw(visual);
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(thread_data(THREAD_ID, projection)), cx);
    });
    support::draw(visual);
    support::draw(visual);
    support::activate(visual);
    support::draw(visual);
}

fn composer_text(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Option<String> {
    with_main_view(visual, window, |view, _window, cx| {
        view.composer_view()
            .map(|composer| composer.read_with(cx, |composer, cx| composer.text(cx)))
    })
}

fn composer_focused(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main_view(visual, window, |view, window, cx| {
        view.composer_view().is_some_and(|composer| {
            composer
                .read_with(cx, |composer, cx| composer.focus_handle(cx))
                .is_focused(window)
        })
    })
}

fn set_composer_text(visual: &mut VisualTestContext, window: AnyWindowHandle, text: &str) {
    with_main_view(visual, window, |view, _window, cx| {
        if let Some(composer) = view.composer_view() {
            composer.update(cx, |composer, cx| composer.set_text(text, cx));
        }
    });
    support::draw(visual);
}

fn focus_root(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        let root = view.root_focus().clone();
        window.focus(&root, cx);
    });
    support::draw(visual);
}

fn wait_for(mut condition: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < WAIT_LIMIT {
        if condition() {
            return true;
        }
        std::thread::sleep(WAIT_STEP);
    }
    condition()
}

fn wait_send_calls(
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

fn settle_poll(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, _window, cx| {
        view.poll_at(Duration::from_secs(1), cx);
    });
    support::draw(visual);
}

#[gpui::test]
fn b19_b22_b167_a6_send_saves_first_sends_and_steers(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "send-main", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    visual.simulate_input("hello");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    assert_eq!(requests[0].1.text, "hello");
    assert_eq!(requests[0].1.delivery, MessageDelivery::Automatic);
    assert!(call.saved_before()[0], "the send copy is on disk first");
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
    let message_id = requests[0].1.message_id.clone();
    with_main_view(&mut visual, window, |view, _window, _cx| {
        assert!(matches!(view.composer_send_state(), SendState::Sent(_)));
    });
    let command_id = requests[0].0.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_send_result(&command_id, Ok(SendMessageReply { cursor: 1 }), cx);
        assert!(matches!(
            view.composer_send_state(),
            SendState::Ended {
                end: SendEnd::Accepted,
                ..
            }
        ));
    });
    let cleared = wait_for(|| {
        settle_poll(&mut visual, window);
        !FileStateStore::new(dir.path())
            .load_state()
            .thread_texts
            .environments
            .values()
            .flat_map(|threads| threads.values())
            .flat_map(|entries| entries.iter())
            .any(|entry| entry.message_id.as_deref() == Some(message_id.as_str()))
    });
    assert!(cleared, "accepted send clears the saved copy");
}

#[gpui::test]
fn b22_a6_send_while_run_is_active_uses_steer(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "send-steer", |_| {});
    setup_thread(
        &mut visual,
        window,
        json!({"runs": [{"run_id": "r1", "status": "running"}], "items": []}),
    );
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    visual.simulate_input("steer");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    assert_eq!(requests[0].1.text, "steer");
    assert_eq!(requests[0].1.delivery, MessageDelivery::Steer);
}

#[gpui::test]
fn b25_e8_refused_send_restores_text_or_offers_copy(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "send-fail", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let temp_root = std::env::temp_dir();
    let call = Arc::new(RecordingSendCall::new(&temp_root));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    visual.simulate_input("first");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_send_result(&requests[0].0, Err(ClientError::runtime("refused")), cx);
    });
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("first"));
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("The message was not sent"));
    set_composer_text(&mut visual, window, "");
    visual.simulate_input("second");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 2);
    assert_ne!(requests[1].1.message_id, requests[0].1.message_id);
    support::draw(&mut visual);
    visual.simulate_input("new");
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_send_result(&requests[1].0, Err(ClientError::runtime("refused")), cx);
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("new"));
    assert!(visual.debug_bounds("notice-copy-0").is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Copy message"));
    let copy = visual.debug_bounds("notice-copy-0").expect("copy control");
    visual.simulate_click(copy.center(), gpui::Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        visual.read_from_clipboard().and_then(|item| item.text()),
        Some("second".to_string())
    );
}

#[gpui::test]
fn b168_a53_saved_text_restores_and_over_limit_composer_shows_notice(cx: &mut TestAppContext) {
    let big = "a".repeat(BIG_CHARS);
    let entries = SavedThreadTexts {
        environments: BTreeMap::from([(
            ENVIRONMENT_ID.to_string(),
            BTreeMap::from([(
                THREAD_ID.to_string(),
                vec![ThreadTextEntry {
                    text: big.clone(),
                    message_id: None,
                    notice_offered: false,
                    sent_this_run: false,
                }],
            )]),
        )]),
    };
    let (_dir, window, mut visual) = open_window(cx, "saved-thread-text", move |dir| {
        FileStateStore::new(dir.path())
            .save_thread_texts(&entries)
            .expect("save thread texts");
    });
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some(big.as_str())
    );
    assert!(
        visual
            .debug_bounds(composer_texts::COMPOSER_LIMIT_NOTICE_ID)
            .is_some()
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("character over"));
    let send = visual.debug_bounds("composer-send").expect("send control");
    visual.simulate_click(send.center(), gpui::Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some(big.as_str())
    );
}

#[gpui::test]
fn b168_start_rule_puts_missing_copy_back_into_composer(cx: &mut TestAppContext) {
    let entries = SavedThreadTexts {
        environments: BTreeMap::from([(
            ENVIRONMENT_ID.to_string(),
            BTreeMap::from([(
                THREAD_ID.to_string(),
                vec![ThreadTextEntry {
                    text: "lost message".to_string(),
                    message_id: Some("message-lost".to_string()),
                    notice_offered: false,
                    sent_this_run: false,
                }],
            )]),
        )]),
    };
    let (_dir, window, mut visual) = open_window(cx, "start-copy", move |dir| {
        FileStateStore::new(dir.path())
            .save_thread_texts(&entries)
            .expect("save copy");
    });
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("lost message")
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(!tree.contains("Copy message"));
}

#[gpui::test]
fn b75_b77_a19_banner_sits_above_thread_composer(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "thread-banner", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(reconnecting_snapshot(), Duration::from_secs(1), cx);
        view.poll_at(Duration::from_secs(1), cx);
        view.poll_at(Duration::from_secs(2), cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds("standing-notice").is_none());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.poll_at(Duration::from_secs(3), cx);
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    let banner = visual.debug_bounds("standing-notice").expect("banner");
    let composer = visual.debug_bounds("composer-send").expect("composer row");
    assert!(banner.origin.y.as_f32() < composer.origin.y.as_f32());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Reconnecting"));
}

#[gpui::test]
fn b89_b90_unfocused_word_paste_button_and_activation_focus(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "focus-rules", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    assert!(composer_focused(&mut visual, window));
    focus_root(&mut visual, window);
    visual.simulate_input("word");
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("word"));
    assert!(composer_focused(&mut visual, window));
    focus_root(&mut visual, window);
    visual.update(|_, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(" pasted".to_string()));
    });
    let paste = if cfg!(target_os = "macos") {
        "cmd-v"
    } else {
        "ctrl-v"
    };
    visual.simulate_keystrokes(paste);
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("word pasted")
    );
    with_main_view(&mut visual, window, |view, window, cx| {
        let button = view.sidebar_toggle_focus().clone();
        window.focus(&button, cx);
    });
    visual.simulate_input("z");
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("word pasted")
    );
    focus_root(&mut visual, window);
    visual.deactivate_window();
    visual.update(|window, _| window.activate_window());
    support::draw(&mut visual);
    assert!(composer_focused(&mut visual, window));
}
