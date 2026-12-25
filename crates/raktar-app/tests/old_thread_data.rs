//! Integration tests for dropping old thread data on server identity change.
//! Spec 14 B118, B125, B154 to B161 and acceptance checks A48 to A50.

mod support;

use std::collections::BTreeMap;
use std::path::Path;
use std::thread;
use std::time::Instant;

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use raktar_app::local_state::{SavedThreadTexts, ThreadTextEntry, ThreadTextKey};
use raktar_app::main_window::reopen_main_window;
use raktar_app::route_view::{Route, ThreadData};
use raktar_app::shell_runner::ShellEvent;
use raktar_app::startup_secret::StartupSecret;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_client::ThreadPhase;
use support::composer;
use support::identity_switch::{
    POLL_STEP, RealServer, StreamBridge, THREAD_ID, WAIT_LIMIT, delete_thread_on_server,
    distinct_port, free_port, lock_tests, make_draft, seed_server_thread,
};

const TITLE_SERVER_A: &str = "Server A Thread";
const TITLE_SERVER_B: &str = "Server B Thread";
const MSG_ID_A: &str = "msg-server-a";
const MSG_ID_B: &str = "msg-server-b";
const ROW_TEXT_A: &str = "Unique row from server A";
const ROW_TEXT_B: &str = "Unique row from server B";
const DRAFT_ID_A: &str = "draft-server-a";
const DRAFT_ID_B: &str = "draft-server-b";
const DRAFT_TEXT_A: &str = "Old draft for server A";
const DRAFT_TEXT_B: &str = "Keep draft for server B";
const UNSENT_TEXT_A: &str = "Old unsent text on server A";
const UNSENT_TEXT_B: &str = "Keep unsent text on server B";
const CMD_PROJECT_A: &str = "cmd-project-a";
const CMD_THREAD_A: &str = "cmd-thread-a";
const CMD_DELETE_A: &str = "cmd-delete-a";
const CMD_PROJECT_B: &str = "cmd-project-b";
const CMD_THREAD_B: &str = "cmd-thread-b";

struct TwoServerSetup {
    _home_a: composer::TempDir,
    _home_b: composer::TempDir,
    _ws_a: composer::TempDir,
    _ws_b: composer::TempDir,
    secret: StartupSecret,
    server_a: RealServer,
    server_b: RealServer,
    env_a: String,
    env_b: String,
}

fn start_two_servers(
    prefix: &str,
    msg_a: Option<(&str, &str)>,
    msg_b: Option<(&str, &str)>,
) -> TwoServerSetup {
    let home_a = composer::TempDir::new(&format!("{prefix}-home-a"));
    let home_b = composer::TempDir::new(&format!("{prefix}-home-b"));
    let ws_a = composer::TempDir::new(&format!("{prefix}-ws-a"));
    let ws_b = composer::TempDir::new(&format!("{prefix}-ws-b"));
    let port_a = free_port();
    let port_b = distinct_port(port_a);
    let secret = StartupSecret::generate().expect("startup secret");
    let server_a = RealServer::start(home_a.path(), port_a, &secret);
    let server_b = RealServer::start(home_b.path(), port_b, &secret);
    let env_a = seed_server_thread(
        &server_a.base_url(),
        secret.clone(),
        ws_a.path(),
        CMD_PROJECT_A,
        CMD_THREAD_A,
        TITLE_SERVER_A,
        msg_a,
    );
    let env_b = seed_server_thread(
        &server_b.base_url(),
        secret.clone(),
        ws_b.path(),
        CMD_PROJECT_B,
        CMD_THREAD_B,
        TITLE_SERVER_B,
        msg_b,
    );
    assert_ne!(env_a, env_b, "two homes must produce distinct identities");
    TwoServerSetup {
        _home_a: home_a,
        _home_b: home_b,
        _ws_a: ws_a,
        _ws_b: ws_b,
        secret,
        server_a,
        server_b,
        env_a,
        env_b,
    }
}

fn insert_unsent(texts: &mut SavedThreadTexts, env_id: &str, text: &str) {
    texts
        .environments
        .entry(env_id.to_string())
        .or_default()
        .insert(
            THREAD_ID.to_string(),
            vec![ThreadTextEntry {
                text: text.to_string(),
                message_id: None,
                notice_offered: false,
                sent_this_run: false,
            }],
        );
}

fn seed_disk_state(dir: &Path, env_a: &str, env_b: &str) {
    let store = FileStateStore::new(dir);
    let mut texts = SavedThreadTexts::default();
    insert_unsent(&mut texts, env_a, UNSENT_TEXT_A);
    insert_unsent(&mut texts, env_b, UNSENT_TEXT_B);
    store.save_thread_texts(&texts).expect("save thread texts");
    let mut drafts = BTreeMap::new();
    drafts.insert(
        DRAFT_ID_A.to_string(),
        make_draft(DRAFT_ID_A, env_a, DRAFT_TEXT_A),
    );
    drafts.insert(
        DRAFT_ID_B.to_string(),
        make_draft(DRAFT_ID_B, env_b, DRAFT_TEXT_B),
    );
    store.save_drafts(&drafts).expect("save drafts");
}

fn apply_events(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
    events: Vec<ShellEvent>,
) {
    let now = started.elapsed();
    composer::with_main_view(visual, window, |view, _, cx| {
        for event in events {
            view.apply_shell_event(event, now, cx);
        }
        view.poll_at(now, cx);
    });
    support::draw(visual);
}

fn wait_window(
    bridge: &mut StreamBridge,
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
    label: &str,
    mut done: impl FnMut(&mut StreamBridge, &mut VisualTestContext, AnyWindowHandle) -> bool,
) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        let events = bridge.poll(Instant::now());
        apply_events(visual, window, started, events);
        if done(bridge, visual, window) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        thread::sleep(POLL_STEP);
    }
}

fn open_thread_and_wait_live(
    bridge: &mut StreamBridge,
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
    env_id: &str,
) {
    let route = Route::Thread {
        environment_id: env_id.to_string(),
        thread_id: THREAD_ID.to_string(),
    };
    composer::with_main_view(visual, window, |view, win, cx| {
        view.open_route(route, win, cx);
    });
    support::activate(visual);
    let events = bridge.open_stream_thread(THREAD_ID);
    apply_events(visual, window, started, events);
    wait_window(
        bridge,
        visual,
        window,
        started,
        "thread live",
        |_, vis, win| {
            composer::with_main_view(vis, win, |view, _, _| {
                view.route_view().thread().is_some_and(|data| {
                    data.thread_id == THREAD_ID && data.phase == ThreadPhase::Live
                })
            })
        },
    );
}

fn flush_disk(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let settled = composer::wait_for(|| {
        let pending = composer::with_main_view(visual, window, |view, _, cx| {
            view.poll_state_writes_due(cx);
            view.state_writes_pending(cx)
        });
        visual.run_until_parked();
        !pending
    });
    assert!(settled, "state writes did not settle");
}

fn connect_window_on_a(
    cx: &mut TestAppContext,
    prefix: &str,
    setup: &TwoServerSetup,
) -> (
    composer::TempDir,
    AnyWindowHandle,
    VisualTestContext,
    StreamBridge,
    Instant,
) {
    let mut bridge = StreamBridge::start(&setup.server_a.base_url(), setup.secret.clone());
    let started = Instant::now();
    bridge.wait_connected_live(&setup.env_a);
    let env_a = setup.env_a.clone();
    let env_b = setup.env_b.clone();
    let (app_dir, window, mut visual) = composer::open_window(cx, prefix, move |dir| {
        seed_disk_state(dir.path(), &env_a, &env_b);
    });
    let initial = bridge.resync_events();
    apply_events(&mut visual, window, started, initial);
    open_thread_and_wait_live(&mut bridge, &mut visual, window, started, &setup.env_a);
    (app_dir, window, visual, bridge, started)
}

fn wait_stream_deleted(
    bridge: &mut StreamBridge,
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
) -> ThreadData {
    wait_window(
        bridge,
        visual,
        window,
        started,
        "stream deleted",
        |br, _, _| {
            br.streams
                .thread_data()
                .is_some_and(|data| data.phase == ThreadPhase::Deleted)
        },
    );
    bridge.streams.thread_data().expect("deleted thread data")
}

fn reopen_window_with_resync(
    cx: &mut TestAppContext,
    bridge: &StreamBridge,
    started: Instant,
) -> (AnyWindowHandle, VisualTestContext) {
    cx.update(reopen_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    composer::with_main_view(&mut visual, window, |view, _, cx| {
        view.welcome_start_without_agent(cx);
    });
    apply_events(&mut visual, window, started, bridge.resync_events());
    (window, visual)
}

/// Case (a): old data says deleted on server A, unsent text on server B stays.
/// Red before repair at stream_controller.rs::set_identity and main_route.rs::apply_thread_data.
#[gpui::test]
fn a50_b161_deleted_thread_on_old_identity_keeps_unsent_text_on_new_identity(
    cx: &mut TestAppContext,
) {
    let _guard = lock_tests();
    let setup = start_two_servers("case-a", None, Some((MSG_ID_B, ROW_TEXT_B)));
    let (app_dir, window, mut visual, mut bridge, started) =
        connect_window_on_a(cx, "case-a-app", &setup);
    delete_thread_on_server(
        &setup.server_a.base_url(),
        setup.secret.clone(),
        CMD_DELETE_A,
    );
    let _ = wait_stream_deleted(&mut bridge, &mut visual, window, started);

    let switch_events = bridge.switch_to(&setup.server_b.base_url(), &setup.env_b);
    assert!(
        bridge.streams.thread_data().is_none(),
        "new identity must drop old deleted thread data"
    );
    apply_events(&mut visual, window, started, switch_events);
    open_thread_and_wait_live(&mut bridge, &mut visual, window, started, &setup.env_b);
    flush_disk(&mut visual, window);

    assert_eq!(
        composer::composer_text(&mut visual, window).as_deref(),
        Some(UNSENT_TEXT_B)
    );
    let saved = FileStateStore::new(app_dir.path()).load_state();
    assert_eq!(
        saved
            .thread_texts
            .unsent_text(&ThreadTextKey::new(&setup.env_b, THREAD_ID)),
        Some(UNSENT_TEXT_B)
    );
    assert_eq!(
        saved
            .thread_texts
            .unsent_text(&ThreadTextKey::new(&setup.env_a, THREAD_ID)),
        None
    );
    bridge.shutdown();
}

/// Case (b): old data is live on server A, no row of server A shows on server B.
/// Red before repair at stream_controller.rs::set_identity and draft_host.rs::on_environment_identity_changed.
#[gpui::test]
fn a50_b161_live_thread_on_old_identity_shows_no_old_row_on_new_identity(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let setup = start_two_servers(
        "case-b",
        Some((MSG_ID_A, ROW_TEXT_A)),
        Some((MSG_ID_B, ROW_TEXT_B)),
    );
    let (_app_dir, window, mut visual, mut bridge, started) =
        connect_window_on_a(cx, "case-b-app", &setup);
    assert!(support::a11y_tree(&mut visual).contains(ROW_TEXT_A));

    let switch_events = bridge.switch_to(&setup.server_b.base_url(), &setup.env_b);
    assert!(
        bridge.streams.thread_data().is_none(),
        "new identity must drop old live thread data"
    );
    apply_events(&mut visual, window, started, switch_events);
    assert!(
        !support::a11y_tree(&mut visual).contains(ROW_TEXT_A),
        "old server row must not remain after identity change"
    );
    open_thread_and_wait_live(&mut bridge, &mut visual, window, started, &setup.env_b);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(ROW_TEXT_B));
    assert!(!tree.contains(ROW_TEXT_A));
    bridge.shutdown();
}

/// Case (c) deleted: main window closes before the change and a new window opens after it.
/// Red before repair at stream_controller.rs::set_identity, shell_connection.rs and draft_host.rs.
#[gpui::test]
fn a50_b161_closed_window_reopened_after_identity_change_with_deleted_thread(
    cx: &mut TestAppContext,
) {
    let _guard = lock_tests();
    let setup = start_two_servers("case-c-del", None, Some((MSG_ID_B, ROW_TEXT_B)));
    let (app_dir, window, mut visual, mut bridge, started) =
        connect_window_on_a(cx, "case-c-del-app", &setup);
    delete_thread_on_server(
        &setup.server_a.base_url(),
        setup.secret.clone(),
        CMD_DELETE_A,
    );
    let _ = wait_stream_deleted(&mut bridge, &mut visual, window, started);

    visual.update(|win, _| win.remove_window());
    drop(visual);
    cx.run_until_parked();
    assert!(cx.windows().is_empty());

    let _ = bridge.switch_to(&setup.server_b.base_url(), &setup.env_b);
    assert!(
        bridge.streams.thread_data().is_none(),
        "stream controller must not keep deleted thread data for a new window"
    );

    let (next_window, mut next_visual) = reopen_window_with_resync(cx, &bridge, started);
    open_thread_and_wait_live(
        &mut bridge,
        &mut next_visual,
        next_window,
        started,
        &setup.env_b,
    );
    flush_disk(&mut next_visual, next_window);

    assert_eq!(
        composer::composer_text(&mut next_visual, next_window).as_deref(),
        Some(UNSENT_TEXT_B)
    );
    let saved = FileStateStore::new(app_dir.path()).load_state();
    assert_eq!(
        saved
            .thread_texts
            .unsent_text(&ThreadTextKey::new(&setup.env_b, THREAD_ID)),
        Some(UNSENT_TEXT_B)
    );
    assert!(saved.drafts.get(DRAFT_ID_A).is_none());
    assert_eq!(
        saved
            .drafts
            .get(DRAFT_ID_B)
            .map(|draft| draft.text.as_str()),
        Some(DRAFT_TEXT_B)
    );
    assert!(support::a11y_tree(&mut next_visual).contains(ROW_TEXT_B));
    bridge.shutdown();
}

/// Case (c) live: main window closes with a live thread before the change and reopens after it.
/// Red before repair at stream_controller.rs::set_identity.
#[gpui::test]
fn a50_b161_closed_window_reopened_after_identity_change_with_live_thread(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let setup = start_two_servers(
        "case-c-live",
        Some((MSG_ID_A, ROW_TEXT_A)),
        Some((MSG_ID_B, ROW_TEXT_B)),
    );
    let (_app_dir, _window, mut visual, mut bridge, started) =
        connect_window_on_a(cx, "case-c-live-app", &setup);
    assert!(support::a11y_tree(&mut visual).contains(ROW_TEXT_A));

    visual.update(|win, _| win.remove_window());
    drop(visual);
    cx.run_until_parked();
    assert!(cx.windows().is_empty());

    let _ = bridge.switch_to(&setup.server_b.base_url(), &setup.env_b);
    assert!(
        bridge.streams.thread_data().is_none(),
        "stream controller must drop live thread data before new window opens"
    );

    let (next_window, mut next_visual) = reopen_window_with_resync(cx, &bridge, started);
    open_thread_and_wait_live(
        &mut bridge,
        &mut next_visual,
        next_window,
        started,
        &setup.env_b,
    );

    let tree = support::a11y_tree(&mut next_visual);
    assert!(tree.contains(ROW_TEXT_B));
    assert!(!tree.contains(ROW_TEXT_A));
    bridge.shutdown();
}

/// Case (d): stale events of the old server arrive after the identity change and are ignored.
/// Red before repair at main_route.rs::apply_thread_data and thread_data.rs::ThreadData.
#[gpui::test]
fn a50_b125_b161_old_server_event_after_identity_change_is_ignored(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let setup = start_two_servers(
        "case-d",
        Some((MSG_ID_A, ROW_TEXT_A)),
        Some((MSG_ID_B, ROW_TEXT_B)),
    );
    let (app_dir, window, mut visual, mut bridge, started) =
        connect_window_on_a(cx, "case-d-app", &setup);
    let stale_live = bridge
        .streams
        .thread_data()
        .expect("live thread from server A");
    delete_thread_on_server(
        &setup.server_a.base_url(),
        setup.secret.clone(),
        CMD_DELETE_A,
    );
    let stale_deleted = wait_stream_deleted(&mut bridge, &mut visual, window, started);

    let switch_events = bridge.switch_to(&setup.server_b.base_url(), &setup.env_b);
    apply_events(&mut visual, window, started, switch_events);
    open_thread_and_wait_live(&mut bridge, &mut visual, window, started, &setup.env_b);
    assert!(support::a11y_tree(&mut visual).contains(ROW_TEXT_B));
    assert_eq!(
        composer::composer_text(&mut visual, window).as_deref(),
        Some(UNSENT_TEXT_B)
    );

    apply_events(
        &mut visual,
        window,
        started,
        vec![
            ShellEvent::Thread(Some(stale_live)),
            ShellEvent::Thread(Some(stale_deleted)),
            ShellEvent::ThreadsDeleted {
                environment_id: Some(setup.env_a.clone()),
                thread_ids: vec![THREAD_ID.to_string()],
            },
        ],
    );
    flush_disk(&mut visual, window);

    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(ROW_TEXT_B));
    assert!(!tree.contains(ROW_TEXT_A));
    assert_eq!(
        composer::composer_text(&mut visual, window).as_deref(),
        Some(UNSENT_TEXT_B)
    );
    let saved = FileStateStore::new(app_dir.path()).load_state();
    assert_eq!(
        saved
            .thread_texts
            .unsent_text(&ThreadTextKey::new(&setup.env_b, THREAD_ID)),
        Some(UNSENT_TEXT_B)
    );
    bridge.shutdown();
}

/// Case (e): same identity at a new address keeps cached views and drafts.
/// Red if stream_controller.rs::set_identity or draft_host.rs clears state on equal identity.
#[gpui::test]
fn a50_b160_b161_same_identity_at_new_address_keeps_views_and_drafts(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let home_a = composer::TempDir::new("case-e-home-a");
    let ws_a = composer::TempDir::new("case-e-ws-a");
    let port_a = free_port();
    let port_b = distinct_port(port_a);
    let secret = StartupSecret::generate().expect("startup secret");
    let server_1 = RealServer::start(home_a.path(), port_a, &secret);
    let env_a = seed_server_thread(
        &server_1.base_url(),
        secret.clone(),
        ws_a.path(),
        CMD_PROJECT_A,
        CMD_THREAD_A,
        TITLE_SERVER_A,
        Some((MSG_ID_A, ROW_TEXT_A)),
    );
    let mut bridge = StreamBridge::start(&server_1.base_url(), secret.clone());
    let started = Instant::now();
    bridge.wait_connected_live(&env_a);
    let env_seed = env_a.clone();
    let (app_dir, window, mut visual) = composer::open_window(cx, "case-e-app", move |dir| {
        let store = FileStateStore::new(dir.path());
        let mut texts = SavedThreadTexts::default();
        insert_unsent(&mut texts, &env_seed, UNSENT_TEXT_A);
        store.save_thread_texts(&texts).expect("save text");
        let mut drafts = BTreeMap::new();
        drafts.insert(
            DRAFT_ID_A.to_string(),
            make_draft(DRAFT_ID_A, &env_seed, DRAFT_TEXT_A),
        );
        store.save_drafts(&drafts).expect("save draft");
    });
    apply_events(&mut visual, window, started, bridge.resync_events());
    open_thread_and_wait_live(&mut bridge, &mut visual, window, started, &env_a);
    assert!(support::a11y_tree(&mut visual).contains(ROW_TEXT_A));

    drop(server_1);
    let server_2 = RealServer::start(home_a.path(), port_b, &secret);
    let switch_events = bridge.switch_to(&server_2.base_url(), &env_a);
    apply_events(&mut visual, window, started, switch_events);
    flush_disk(&mut visual, window);

    assert!(bridge.streams.thread_data().is_some());
    assert!(support::a11y_tree(&mut visual).contains(ROW_TEXT_A));
    assert_eq!(
        composer::composer_text(&mut visual, window).as_deref(),
        Some(UNSENT_TEXT_A)
    );
    let saved = FileStateStore::new(app_dir.path()).load_state();
    assert_eq!(
        saved
            .drafts
            .get(DRAFT_ID_A)
            .map(|draft| draft.text.as_str()),
        Some(DRAFT_TEXT_A)
    );
    assert_eq!(
        saved
            .thread_texts
            .unsent_text(&ThreadTextKey::new(&env_a, THREAD_ID)),
        Some(UNSENT_TEXT_A)
    );
    bridge.shutdown();
    drop(server_2);
}
