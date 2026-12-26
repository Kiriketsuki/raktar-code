//! Integration tests for dropping old thread data on server identity change.
//! Spec 14 B118, B125, B154 to B161 and acceptance checks A48 to A50.
//! Cases (a) through (d) drive the real `LocalConnectionShell` through a local TCP relay.
//! Case (e) drives `StreamController` across a real address change with the same identity.

#[path = "support/identity_bridge.rs"]
mod identity_bridge;
#[path = "support/identity_relay.rs"]
mod identity_relay;
mod support;

use std::collections::BTreeMap;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use identity_bridge::StreamBridge;
use identity_relay::{
    POLL_STEP, PROJECT_ID, RealServer, SwitchRelay, THREAD_ID, WAIT_LIMIT, create_switch_launcher,
    distinct_port, free_port, insert_unsent, lock_tests, make_draft, seed_server_thread,
    spawn_shell_from_launcher,
};
use raktar_app::local_state::{SavedThreadTexts, ThreadTextKey};
use raktar_app::main_window::reopen_main_window;
use raktar_app::route_view::{Route, ThreadData};
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::startup_secret::StartupSecret;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_client::{CatalogPhase, ConnectionState, DeleteThreadInput, ThreadPhase};
use support::composer;

const TITLE_A: &str = "Server A Thread";
const TITLE_B: &str = "Server B Thread";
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

struct RelaySetup {
    // Stop shell, relay, and real servers before TempDir fields drop and remove their folders.
    shell: Option<ShellHandle>,
    relay: SwitchRelay,
    _server_a: RealServer,
    server_b: RealServer,
    _home_a: composer::TempDir,
    _home_b: composer::TempDir,
    _ws_a: composer::TempDir,
    _ws_b: composer::TempDir,
    _shell_home: composer::TempDir,
    env_a: String,
    env_b: String,
}

impl RelaySetup {
    fn start(prefix: &str, msg_a: Option<(&str, &str)>, msg_b: Option<(&str, &str)>) -> Self {
        let home_a = composer::TempDir::new(&format!("{prefix}-home-a"));
        let home_b = composer::TempDir::new(&format!("{prefix}-home-b"));
        let ws_a = composer::TempDir::new(&format!("{prefix}-ws-a"));
        let ws_b = composer::TempDir::new(&format!("{prefix}-ws-b"));
        let shell_home = composer::TempDir::new(&format!("{prefix}-shell"));
        let port_a = free_port();
        let port_b = distinct_port(port_a);
        let launcher = create_switch_launcher(shell_home.path());
        let secret = launcher.startup_secret();
        let server_a = RealServer::start(home_a.path(), port_a, &secret);
        let server_b = RealServer::start(home_b.path(), port_b, &secret);
        let env_a = seed_server_thread(
            &server_a.base_url(),
            secret.clone(),
            ws_a.path(),
            CMD_PROJECT_A,
            CMD_THREAD_A,
            TITLE_A,
            msg_a,
        );
        let env_b = seed_server_thread(
            &server_b.base_url(),
            secret,
            ws_b.path(),
            CMD_PROJECT_B,
            CMD_THREAD_B,
            TITLE_B,
            msg_b,
        );
        assert_ne!(env_a, env_b, "two homes must produce distinct identities");
        let shell = spawn_shell_from_launcher(launcher);
        let relay = SwitchRelay::bind_first(shell_home.path(), port_a);
        Self {
            _home_a: home_a,
            _home_b: home_b,
            _ws_a: ws_a,
            _ws_b: ws_b,
            _shell_home: shell_home,
            _server_a: server_a,
            server_b,
            relay,
            shell: Some(shell),
            env_a,
            env_b,
        }
    }

    fn shell(&self) -> &ShellHandle {
        self.shell.as_ref().expect("shell running")
    }

    fn shutdown(&mut self) {
        if let Some(handle) = self.shell.take() {
            handle.shutdown().expect("shutdown shell");
        }
    }
}

impl Drop for RelaySetup {
    fn drop(&mut self) {
        if let Some(handle) = self.shell.take() {
            let _ = handle.shutdown();
        }
    }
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
        make_draft(DRAFT_ID_A, env_a, PROJECT_ID, DRAFT_TEXT_A),
    );
    drafts.insert(
        DRAFT_ID_B.to_string(),
        make_draft(DRAFT_ID_B, env_b, PROJECT_ID, DRAFT_TEXT_B),
    );
    store.save_drafts(&drafts).expect("save drafts");
}

fn apply_events(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
    events: Vec<ShellEvent>,
) {
    if events.is_empty() {
        return;
    }
    let now = started.elapsed();
    composer::with_main_view(visual, window, |view, _, cx| {
        for event in events {
            view.apply_shell_event(event, now, cx);
        }
        view.poll_at(now, cx);
    });
    support::draw(visual);
}

fn wait_shell_on_window(
    shell: &ShellHandle,
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
    label: &str,
    mut done: impl FnMut(&mut VisualTestContext, AnyWindowHandle) -> bool,
) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        let events = shell.drain_events();
        apply_events(visual, window, started, events);
        if done(visual, window) {
            return;
        }
        if Instant::now() >= deadline {
            let status = composer::with_main_view(visual, window, |view, _, _| {
                let conn = view.connection_view();
                format!(
                    "state={:?} reason={:?} id={:?} env={:?} cat={:?}",
                    conn.state,
                    conn.reason,
                    conn.identity,
                    view.environment_identity(),
                    view.route_view().catalog().phase
                )
            });
            panic!("timed out waiting for {label} ({status})");
        }
        thread::sleep(POLL_STEP);
    }
}

fn wait_shell_event(
    shell: &ShellHandle,
    label: &str,
    mut check: impl FnMut(&ShellEvent) -> bool,
) -> Vec<ShellEvent> {
    let deadline = Instant::now() + WAIT_LIMIT;
    let mut collected = Vec::new();
    let mut last_snapshot = None;
    loop {
        let batch = shell.drain_events();
        for event in &batch {
            if let ShellEvent::Snapshot(snap) = event {
                last_snapshot = Some((
                    snap.view.state,
                    snap.view.reason,
                    snap.view.identity.clone(),
                ));
            }
        }
        let hit = batch.iter().any(&mut check);
        collected.extend(batch);
        if hit {
            return collected;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {label} (last_snapshot={last_snapshot:?}, events={})",
            collected.len()
        );
        thread::sleep(POLL_STEP);
    }
}

fn open_thread_and_wait_live(
    shell: &ShellHandle,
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
    shell
        .for_identity(shell.live_connection().1)
        .set_thread(Some(THREAD_ID.to_string()))
        .expect("set shell thread");
    wait_shell_on_window(shell, visual, window, started, "thread live", |vis, win| {
        composer::with_main_view(vis, win, |view, _, _| {
            view.route_view().thread().is_some_and(|data| {
                data.thread_id == THREAD_ID
                    && data.phase == ThreadPhase::Live
                    && data.environment_id.as_deref() == Some(env_id)
            })
        })
    });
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
    setup: &RelaySetup,
) -> (
    composer::TempDir,
    AnyWindowHandle,
    VisualTestContext,
    Instant,
) {
    let started = Instant::now();
    let env_a = setup.env_a.clone();
    let env_b = setup.env_b.clone();
    let (app_dir, window, mut visual) = composer::open_window(cx, prefix, move |dir| {
        seed_disk_state(dir.path(), &env_a, &env_b);
    });
    let expected_a = setup.env_a.clone();
    wait_shell_on_window(
        setup.shell(),
        &mut visual,
        window,
        started,
        "connected catalog live on A",
        |vis, win| {
            composer::with_main_view(vis, win, |view, _, _| {
                view.connection_identity() == Some(expected_a.as_str())
                    && view.route_view().catalog().phase == CatalogPhase::Live
            })
        },
    );
    open_thread_and_wait_live(setup.shell(), &mut visual, window, started, &setup.env_a);
    (app_dir, window, visual, started)
}

fn delete_thread_on_shell_and_capture(shell: &ShellHandle) -> ThreadData {
    shell
        .for_identity(shell.live_connection().1)
        .start_delete_thread(
            CMD_DELETE_A.to_string(),
            DeleteThreadInput {
                thread_id: THREAD_ID.to_string(),
            },
        )
        .expect("start delete thread");
    let events = wait_shell_event(
        shell,
        "stream deleted",
        |event| matches!(event, ShellEvent::Thread(Some(data)) if data.phase == ThreadPhase::Deleted),
    );
    events
        .into_iter()
        .find_map(|event| match event {
            ShellEvent::Thread(Some(data)) if data.phase == ThreadPhase::Deleted => Some(data),
            _ => None,
        })
        .expect("deleted thread data")
}

fn switch_relay_and_wait_b_on_window(
    setup: &mut RelaySetup,
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
) {
    setup.relay.switch_to(setup.server_b.port());
    let env_b = setup.env_b.clone();
    wait_shell_on_window(
        setup.shell(),
        visual,
        window,
        started,
        "connected catalog live on B",
        |vis, win| {
            composer::with_main_view(vis, win, |view, _, _| {
                view.connection_identity() == Some(env_b.as_str())
                    && view.route_view().catalog().phase == CatalogPhase::Live
                    && view.route_view().catalog().thread(THREAD_ID).is_some()
            })
        },
    );
    composer::with_main_view(visual, window, |view, _, cx| {
        view.welcome_start_without_agent(cx);
    });
    support::draw(visual);
}

fn switch_relay_while_closed(setup: &mut RelaySetup) {
    setup.relay.switch_to(setup.server_b.port());
    let env_b = setup.env_b.clone();
    let mut seen_snap = false;
    let mut seen_cat = false;
    let events = wait_shell_event(setup.shell(), "shell switched to B", |event| {
        if let ShellEvent::Snapshot(snap) = event
            && snap.view.state == ConnectionState::Connected
            && snap.view.identity.as_deref() == Some(env_b.as_str())
        {
            seen_snap = true;
        }
        if let ShellEvent::Catalog {
            environment_id,
            data,
        } = event
            && environment_id.as_deref() == Some(env_b.as_str())
            && data.phase == CatalogPhase::Live
            && data.thread(THREAD_ID).is_some()
        {
            seen_cat = true;
        }
        seen_snap && seen_cat
    });
    let switch_at = events
        .iter()
        .position(|event| {
            matches!(
                event,
                ShellEvent::Snapshot(snap)
                    if snap.view.state == ConnectionState::Connected
                        && snap.view.identity.as_deref() == Some(env_b.as_str())
            )
        })
        .expect("connected snapshot for B");
    assert!(
        events[switch_at..].iter().all(|event| !matches!(
            event,
            ShellEvent::Thread(Some(data)) if data.environment_id.as_deref() == Some(setup.env_a.as_str())
        )),
        "shell must emit no old thread data after identity switch"
    );
}

fn reopen_and_sync_window(
    cx: &mut TestAppContext,
    shell: &ShellHandle,
    env_b: &str,
    started: Instant,
) -> (AnyWindowHandle, VisualTestContext) {
    cx.update(reopen_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    shell.request_snapshot().expect("request sync snapshot");
    let expected = env_b.to_string();
    wait_shell_on_window(
        shell,
        &mut visual,
        window,
        started,
        "reopened on B",
        |vis, win| {
            composer::with_main_view(vis, win, |view, _, _| {
                view.connection_identity() == Some(expected.as_str())
                    && view.route_view().catalog().phase == CatalogPhase::Live
                    && view.route_view().thread().is_none()
            })
        },
    );
    composer::with_main_view(&mut visual, window, |view, _, cx| {
        view.welcome_start_without_agent(cx);
    });
    support::draw(&mut visual);
    (window, visual)
}

/// Case (a): old data says deleted on server A, unsent text on server B stays.
/// Red before repair at stream_controller.rs::set_identity and main_route.rs::apply_thread_data.
#[gpui::test]
fn a50_b161_deleted_thread_on_old_identity_keeps_unsent_text_on_new_identity(
    cx: &mut TestAppContext,
) {
    let _guard = lock_tests();
    let mut setup = RelaySetup::start("case-a", None, Some((MSG_ID_B, ROW_TEXT_B)));
    let (app_dir, window, mut visual, started) = connect_window_on_a(cx, "case-a-app", &setup);
    let _deleted = delete_thread_on_shell_and_capture(setup.shell());

    switch_relay_and_wait_b_on_window(&mut setup, &mut visual, window, started);
    open_thread_and_wait_live(setup.shell(), &mut visual, window, started, &setup.env_b);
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
    setup.shutdown();
}

/// Case (b): old data is live on server A, no row of server A shows on server B.
/// Red before repair at stream_controller.rs::set_identity and main_window_events.rs.
#[gpui::test]
fn a50_b161_live_thread_on_old_identity_shows_no_old_row_on_new_identity(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let mut setup = RelaySetup::start(
        "case-b",
        Some((MSG_ID_A, ROW_TEXT_A)),
        Some((MSG_ID_B, ROW_TEXT_B)),
    );
    let (_app_dir, window, mut visual, started) = connect_window_on_a(cx, "case-b-app", &setup);
    assert!(support::a11y_tree(&mut visual).contains(ROW_TEXT_A));

    switch_relay_and_wait_b_on_window(&mut setup, &mut visual, window, started);
    assert!(
        !support::a11y_tree(&mut visual).contains(ROW_TEXT_A),
        "old server row must not remain after identity change"
    );
    open_thread_and_wait_live(setup.shell(), &mut visual, window, started, &setup.env_b);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(ROW_TEXT_B));
    assert!(!tree.contains(ROW_TEXT_A));
    setup.shutdown();
}

/// Case (c) deleted: main window closes before the change and a new window opens after it.
/// Red before repair at stream_controller.rs::set_identity and shell_connection.rs.
#[gpui::test]
fn a50_b161_closed_window_reopened_after_identity_change_with_deleted_thread(
    cx: &mut TestAppContext,
) {
    let _guard = lock_tests();
    let mut setup = RelaySetup::start("case-c-del", None, Some((MSG_ID_B, ROW_TEXT_B)));
    let (app_dir, _window, mut visual, started) = connect_window_on_a(cx, "case-c-del-app", &setup);
    let _deleted = delete_thread_on_shell_and_capture(setup.shell());

    visual.update(|win, _| win.remove_window());
    drop(visual);
    cx.run_until_parked();
    assert!(cx.windows().is_empty());

    switch_relay_while_closed(&mut setup);
    let (next_window, mut next_visual) =
        reopen_and_sync_window(cx, setup.shell(), &setup.env_b, started);
    open_thread_and_wait_live(
        setup.shell(),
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
    assert!(!saved.drafts.contains_key(DRAFT_ID_A));
    assert_eq!(
        saved.drafts.get(DRAFT_ID_B).map(|d| d.text.as_str()),
        Some(DRAFT_TEXT_B)
    );
    assert!(support::a11y_tree(&mut next_visual).contains(ROW_TEXT_B));
    setup.shutdown();
}

/// Case (c) live: main window closes with a live thread before the change and reopens after it.
/// Red before repair at stream_controller.rs::set_identity and shell_connection.rs.
#[gpui::test]
fn a50_b161_closed_window_reopened_after_identity_change_with_live_thread(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let mut setup = RelaySetup::start(
        "case-c-live",
        Some((MSG_ID_A, ROW_TEXT_A)),
        Some((MSG_ID_B, ROW_TEXT_B)),
    );
    let (_app_dir, _window, mut visual, started) =
        connect_window_on_a(cx, "case-c-live-app", &setup);
    assert!(support::a11y_tree(&mut visual).contains(ROW_TEXT_A));

    visual.update(|win, _| win.remove_window());
    drop(visual);
    cx.run_until_parked();
    assert!(cx.windows().is_empty());

    switch_relay_while_closed(&mut setup);
    let (next_window, mut next_visual) =
        reopen_and_sync_window(cx, setup.shell(), &setup.env_b, started);
    open_thread_and_wait_live(
        setup.shell(),
        &mut next_visual,
        next_window,
        started,
        &setup.env_b,
    );
    let tree = support::a11y_tree(&mut next_visual);
    assert!(tree.contains(ROW_TEXT_B));
    assert!(!tree.contains(ROW_TEXT_A));
    setup.shutdown();
}

/// Case (d): stale events of the old server arrive after the identity change and are ignored.
/// Red before repair at main_route.rs::apply_thread_data and thread_data.rs::ThreadData.
#[gpui::test]
fn a50_b125_b161_old_server_event_after_identity_change_is_ignored(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let mut setup = RelaySetup::start(
        "case-d",
        Some((MSG_ID_A, ROW_TEXT_A)),
        Some((MSG_ID_B, ROW_TEXT_B)),
    );
    let (app_dir, window, mut visual, started) = connect_window_on_a(cx, "case-d-app", &setup);
    let stale_live = composer::with_main_view(&mut visual, window, |view, _, _| {
        view.route_view().thread().cloned().expect("live thread A")
    });
    let stale_deleted = delete_thread_on_shell_and_capture(setup.shell());

    switch_relay_and_wait_b_on_window(&mut setup, &mut visual, window, started);
    open_thread_and_wait_live(setup.shell(), &mut visual, window, started, &setup.env_b);
    assert!(support::a11y_tree(&mut visual).contains(ROW_TEXT_B));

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
    setup.shutdown();
}

/// Case (e): same identity at a new address keeps cached views and drafts with no new window.
/// Red if stream_controller.rs::set_identity or main_window_events.rs resets on equal identity.
#[gpui::test]
fn a50_b160_b161_same_identity_at_new_address_keeps_views_and_drafts(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let home_a = composer::TempDir::new("case-e-home-a");
    let ws_a = composer::TempDir::new("case-e-ws-a");
    let (port_a, secret) = (free_port(), StartupSecret::generate().expect("secret"));
    let port_b = distinct_port(port_a);
    let server_1 = RealServer::start(home_a.path(), port_a, &secret);
    let env_a = seed_server_thread(
        &server_1.base_url(),
        secret.clone(),
        ws_a.path(),
        CMD_PROJECT_A,
        CMD_THREAD_A,
        TITLE_A,
        Some((MSG_ID_A, ROW_TEXT_A)),
    );
    let (mut bridge, started) = (
        StreamBridge::start(&server_1.base_url(), secret.clone()),
        Instant::now(),
    );
    bridge.wait_connected_live(&env_a);
    let env_seed = env_a.clone();
    let (app_dir, window, mut visual) = composer::open_window(cx, "case-e-app", move |dir| {
        seed_same_identity_state(dir.path(), &env_seed);
    });
    apply_events(&mut visual, window, started, bridge.resync_events());
    open_bridge_thread_live(&mut bridge, &mut visual, window, started, &env_a);
    assert!(support::a11y_tree(&mut visual).contains(ROW_TEXT_A));

    drop(server_1);
    let server_2 = RealServer::start(home_a.path(), port_b, &secret);
    let switch_events = bridge.switch_to(&server_2.base_url(), &env_a);
    apply_events(&mut visual, window, started, switch_events);
    flush_disk(&mut visual, window);
    assert_same_identity_kept(&bridge, &mut visual, window, app_dir.path(), &env_a);
    bridge.shutdown();
    drop(server_2);
}

fn assert_same_identity_kept(
    bridge: &StreamBridge,
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    app_dir: &Path,
    env_a: &str,
) {
    assert!(bridge.streams.thread_data().is_some());
    assert!(support::a11y_tree(visual).contains(ROW_TEXT_A));
    assert_eq!(
        composer::composer_text(visual, window).as_deref(),
        Some(UNSENT_TEXT_A)
    );
    let saved = FileStateStore::new(app_dir).load_state();
    assert_eq!(
        saved.drafts.get(DRAFT_ID_A).map(|d| d.text.as_str()),
        Some(DRAFT_TEXT_A)
    );
    assert_eq!(
        saved
            .thread_texts
            .unsent_text(&ThreadTextKey::new(env_a, THREAD_ID)),
        Some(UNSENT_TEXT_A)
    );
}

fn seed_same_identity_state(dir: &Path, env_a: &str) {
    let store = FileStateStore::new(dir);
    let mut texts = SavedThreadTexts::default();
    insert_unsent(&mut texts, env_a, UNSENT_TEXT_A);
    store.save_thread_texts(&texts).expect("save text");
    let mut drafts = BTreeMap::new();
    drafts.insert(
        DRAFT_ID_A.to_string(),
        make_draft(DRAFT_ID_A, env_a, PROJECT_ID, DRAFT_TEXT_A),
    );
    store.save_drafts(&drafts).expect("save draft");
}

fn open_bridge_thread_live(
    bridge: &mut StreamBridge,
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
    env_a: &str,
) {
    let route = Route::Thread {
        environment_id: env_a.to_string(),
        thread_id: THREAD_ID.to_string(),
    };
    composer::with_main_view(visual, window, |view, win, cx| {
        view.open_route(route, win, cx);
    });
    support::activate(visual);
    apply_events(
        visual,
        window,
        started,
        bridge.open_stream_thread(THREAD_ID),
    );
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        let events = bridge.poll(Instant::now());
        apply_events(visual, window, started, events);
        let ready = composer::with_main_view(visual, window, |view, _, _| {
            view.route_view()
                .thread()
                .is_some_and(|d| d.thread_id == THREAD_ID && d.phase == ThreadPhase::Live)
        });
        if ready {
            return;
        }
        assert!(Instant::now() < deadline, "bridge thread did not load");
        thread::sleep(Duration::from_millis(25));
    }
}
