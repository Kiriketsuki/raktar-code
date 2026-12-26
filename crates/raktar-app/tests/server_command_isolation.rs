//! Integration tests for keeping commands of one server away from another server.
//! Covers Cases 1, 2, 4 and Check 2 for issue 729.

#[allow(dead_code)]
#[path = "support/identity_relay.rs"]
mod identity_relay;
#[allow(dead_code)]
#[path = "support/iso_servers.rs"]
mod iso_servers;
mod support;
#[allow(dead_code)]
#[path = "support/ws_spy.rs"]
mod ws_spy;

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext, px, size};
use identity_relay::{
    PROJECT_ID, RealServer, SwitchRelay, THREAD_ID, WAIT_LIMIT, create_switch_launcher,
    distinct_port, free_port, lock_tests, make_draft, run_future, spawn_shell_from_launcher,
    start_raw_client, wait_client_identity,
};
use iso_servers::{
    DRAFT_TEXT_A, IsoServers, LEAK_MSG_TEXT, LEAK_TITLE, MSG_ID_A, ROW_TEXT_A, TITLE_A, WIN_H,
    WIN_W, assert_server_b_untouched, expect_mismatch, message_texts, open_live_window_on_a,
    open_thread_a_live, poll_until, read_server_state, seed_pair, send_all_five_for_identity,
    wait_shell_connected, wait_shell_event, wait_thread_phase, wait_window_until,
};
use raktar_app::{
    composer_host::CreateThreadCall,
    main_window::shell_live_connection,
    route_view::Route,
    send_machine::SendState,
    shell_connection::{LocalConnectionShell, StreamNotice},
    shell_runner::{ShellEvent, ShellHandle},
    storage::{FileStateStore, LocalStateStore},
    thread_rename_model::RenameTarget,
};
use raktar_client::{
    CatalogPhase, ClientError, ConnectionClient, ConnectionState, CreateThreadInput,
    CreateThreadMessage, CreateThreadReply, FailureReason, MessageDelivery, PermissionMode,
    SendMessageInput, ThreadPhase, WorkStyle,
};
use support::composer;
use ws_spy::WsSpy;

const SETTLE_AFTER_COMMANDS: Duration = Duration::from_millis(250);
const WAIT_HOLD_CHECK: Duration = Duration::from_millis(150);
const DRAFT_ID_A: &str = "draft-case-1";
const DUP_MSG_TEXT: &str = "Delivered once at new address";
const SAME_DRAFT_TEXT: &str = "Draft delivered once at new address";
const BATCH_RESUME_LIMIT: Duration = Duration::from_secs(10);
const BATCH_QUEUE_SETTLE: Duration = Duration::from_millis(50);

macro_rules! check_mismatch {
    ($events:expr, $var:ident, $id:expr) => {{
        let found = $events.iter().find_map(|e| match e {
            ShellEvent::$var { command_id, result } if command_id == $id => Some(result),
            _ => None,
        });
        expect_mismatch(found, $id);
    }};
}

#[test]
fn case2_shell_for_identity_rejects_all_five_commands_after_switch() {
    let _guard = lock_tests();
    let (mut servers, launcher) = IsoServers::start("iso-c2-shell");
    let shell = spawn_shell_from_launcher(launcher);
    servers.bind_relay();
    wait_shell_connected(&shell, &servers.env_a, "connected to A");
    servers.switch_to_b();
    wait_shell_connected(&shell, &servers.env_b, "connected to B");
    send_all_five_for_identity(&shell, &servers.env_a);
    let mut seen = 0usize;
    let events = wait_shell_event(&shell, "five mismatch errors", |e| {
        seen += usize::from(matches!(
            e,
            ShellEvent::SendMessage { .. }
                | ShellEvent::RenameThread { .. }
                | ShellEvent::DeleteThread { .. }
                | ShellEvent::StopThread { .. }
                | ShellEvent::ApprovalAnswer { .. }
        ));
        seen >= 5
    });
    check_mismatch!(events, SendMessage, "c-send");
    check_mismatch!(events, RenameThread, "c-rename");
    check_mismatch!(events, DeleteThread, "c-delete");
    check_mismatch!(events, StopThread, "c-stop");
    check_mismatch!(events, ApprovalAnswer, "c-answer");
    assert_server_b_untouched(&servers.server_b.base_url(), servers.secret.clone());
    shell.shutdown().expect("shutdown shell");
}

#[gpui::test]
fn case2_window_still_showing_a_cannot_mutate_server_b(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let app_dir = composer::TempDir::new("iso-c2-win-app");
    let (mut servers, launcher) = IsoServers::start("iso-c2-win");
    let (window, mut visual) = open_live_window_on_a(cx, &mut servers, app_dir.path(), launcher);
    open_thread_a_live(&mut visual, window, &servers.env_a);
    servers.switch_to_b();
    let env_b = servers.env_b.clone();
    poll_until("shell connected to B", || {
        let live = cx.update(|app| shell_live_connection(app));
        (live == Some((ConnectionState::Connected, Some(env_b.clone())))).then_some(())
    });

    composer::with_main_view(&mut visual, window, |v, _, cx| {
        v.replace_composer_text(LEAK_MSG_TEXT, cx)
    });
    support::press(&mut visual, "enter");
    composer::with_main_view(&mut visual, window, |v, win, cx| {
        v.set_confirm_before_delete(false);
        v.start_thread_rename(THREAD_ID, RenameTarget::TopBar, win, cx);
    });
    visual.simulate_input(LEAK_TITLE);
    support::press(&mut visual, "enter");
    composer::with_main_view(&mut visual, window, |v, win, cx| {
        v.request_thread_delete(THREAD_ID, win, cx);
        v.press_stop_current(cx);
    });
    thread::sleep(SETTLE_AFTER_COMMANDS);
    assert_server_b_untouched(&servers.server_b.base_url(), servers.secret.clone());
    cx.update(|app| app.shutdown());
}

type CreateResult = (String, Result<CreateThreadReply, ClientError>);

struct ClientCreateThreadCall {
    client: Arc<ConnectionClient>,
    expected_env: String,
    tx: Sender<CreateResult>,
}

impl CreateThreadCall for ClientCreateThreadCall {
    fn start_create_thread(&self, command_id: String, input: CreateThreadInput) {
        let (client, env, tx) = (
            Arc::clone(&self.client),
            self.expected_env.clone(),
            self.tx.clone(),
        );
        thread::spawn(move || {
            let res = run_future(
                client.for_identity(env).create_thread(&command_id, input),
                "create_thread",
            );
            let _ = tx.send((command_id, res));
        });
    }
}

fn open_case1_draft_window(
    cx: &mut TestAppContext,
    env_a: &str,
    call: ClientCreateThreadCall,
) -> (composer::TempDir, AnyWindowHandle, VisualTestContext) {
    let mut drafts = BTreeMap::new();
    drafts.insert(
        DRAFT_ID_A.into(),
        make_draft(DRAFT_ID_A, env_a, PROJECT_ID, DRAFT_TEXT_A),
    );
    let (app_dir, window, mut visual) = composer::open_window(cx, "iso-c1-app", |d| {
        FileStateStore::new(d.path())
            .save_drafts(&drafts)
            .expect("save draft");
    });
    cx.update(raktar_app::main_window::install_quit_observer);
    visual.simulate_resize(size(px(WIN_W as f32), px(WIN_H as f32)));
    let env = env_a.to_string();
    composer::with_main_view(&mut visual, window, |v, _, cx| {
        v.apply_shell_event(support::connected_snapshot(&env), Duration::ZERO, cx);
        v.apply_shell_event(
            ShellEvent::Catalog {
                environment_id: Some(env),
                data: composer::live_catalog(&[THREAD_ID]),
            },
            Duration::ZERO,
            cx,
        );
        v.set_create_thread_call(Arc::new(call));
    });
    support::agent::apply_environment(
        &mut visual,
        window,
        support::agent::agent_environment("ready", 2),
    );
    composer::with_main_view(&mut visual, window, |v, win, cx| {
        v.open_route(
            Route::Draft {
                draft_id: DRAFT_ID_A.into(),
            },
            win,
            cx,
        );
    });
    support::activate(&mut visual);
    support::draw(&mut visual);
    assert_eq!(
        composer::composer_text(&mut visual, window).as_deref(),
        Some(DRAFT_TEXT_A)
    );
    (app_dir, window, visual)
}

fn recv_create_result(rx: &Receiver<CreateResult>, label: &str) -> CreateResult {
    rx.recv_timeout(WAIT_LIMIT).expect(label)
}

fn wait_client_disconnected(updates: &Receiver<raktar_client::ConnectionUpdate>) {
    let deadline = std::time::Instant::now() + WAIT_LIMIT;
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        assert!(!left.is_zero(), "timed out waiting for disconnect");
        let update = updates.recv_timeout(left).expect("disconnect update");
        if update.state != ConnectionState::Connected {
            return;
        }
    }
}

#[gpui::test]
fn case1_draft_first_send_disconnect_then_switch_never_sends_to_b(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let (mut servers, _launcher) = IsoServers::start("iso-c1");
    let sa = servers.server_a.as_ref().expect("server a");
    let (client, updates) = start_raw_client(&sa.base_url(), servers.secret.clone());
    assert_eq!(wait_client_identity(&updates), servers.env_a);
    let (client, (tx, rx)) = (Arc::new(client), mpsc::channel());
    let call = ClientCreateThreadCall {
        client: Arc::clone(&client),
        expected_env: servers.env_a.clone(),
        tx,
    };
    let (app_dir, window, mut visual) = open_case1_draft_window(cx, &servers.env_a, call);
    servers.server_a = None;
    wait_client_disconnected(&updates);
    support::press(&mut visual, "enter");
    wait_window_until(&mut visual, window, "draft send started", |vis, win| {
        composer::with_main_view(vis, win, |v, _, _| {
            matches!(v.draft_send_state(DRAFT_ID_A), SendState::Sent(_))
        })
    });
    assert!(rx.recv_timeout(WAIT_HOLD_CHECK).is_err());
    client
        .set_server_ready_at(&servers.server_b.base_url())
        .expect("switch to B");
    assert_eq!(wait_client_identity(&updates), servers.env_b);
    let (cmd_id, res) = recv_create_result(&rx, "waiting create_thread mismatch");
    assert_eq!(
        res.as_ref().err().and_then(ClientError::reason),
        Some(FailureReason::EnvironmentMismatch)
    );
    composer::with_main_view(&mut visual, window, |v, _, cx| {
        v.apply_create_thread_result(&cmd_id, res, cx);
    });
    assert!(rx.recv_timeout(WAIT_HOLD_CHECK).is_err());
    assert_eq!(
        composer::composer_text(&mut visual, window).as_deref(),
        Some(DRAFT_TEXT_A)
    );
    assert_server_b_untouched(&servers.server_b.base_url(), servers.secret.clone());
    cx.update(|app| app.shutdown());
    let saved = FileStateStore::new(app_dir.path()).load_state().drafts;
    let draft = saved.get(DRAFT_ID_A).expect("draft kept");
    assert!(draft.promotion_target.is_none());
    assert!(!draft.promotion_started_this_run);
}

#[test]
fn case4_no_thread_subscription_during_disconnect_across_identity_switch() {
    let _guard = lock_tests();
    let (mut servers, launcher) = IsoServers::start("iso-c4");
    let spy = WsSpy::start(servers.server_b.port());
    let shell = spawn_shell_from_launcher(launcher);
    servers.bind_relay();
    wait_shell_connected(&shell, &servers.env_a, "connected A");
    shell
        .for_identity(Some(servers.env_a.clone()))
        .set_thread(Some(THREAD_ID.into()))
        .expect("open A");
    wait_thread_phase(&shell, &servers.env_a, ThreadPhase::Live, "thread A live");
    shell
        .for_identity(Some(servers.env_a.clone()))
        .set_thread(None)
        .expect("close A");
    let _ = wait_shell_event(&shell, "closed", |e| matches!(e, ShellEvent::Thread(None)));

    servers.server_a = None;
    let _ = wait_shell_event(
        &shell,
        "disconnected",
        |e| matches!(e, ShellEvent::Snapshot(s) if s.view.state != ConnectionState::Connected),
    );
    shell
        .for_identity(Some(servers.env_a.clone()))
        .set_thread(Some(THREAD_ID.into()))
        .expect("reopen");
    let env_a = servers.env_a.clone();
    let held_events = wait_shell_event(&shell, "held A cache", |e| {
        matches!(
            e,
            ShellEvent::Thread(Some(d))
                if d.environment_id.as_deref() == Some(env_a.as_str())
                    && d.phase == ThreadPhase::Held
        )
    });
    assert!(held_events.iter().all(|e| {
        !matches!(e, ShellEvent::Thread(Some(d)) if d.phase == ThreadPhase::Synchronizing)
    }));
    servers.switch_to_port(spy.port());
    let env_b = servers.env_b.clone();
    let events = wait_shell_event(&shell, "catalog live on B", |e| {
        matches!(
            e,
            ShellEvent::Catalog { environment_id, data }
                if environment_id.as_deref() == Some(env_b.as_str())
                    && data.phase == CatalogPhase::Live
        )
    });
    assert!(
        events
            .iter()
            .all(|e| !matches!(e, ShellEvent::Thread(Some(_))))
    );
    assert_eq!(spy.thread_subscribes(), 0);
    shell.shutdown().expect("shutdown shell");
}

fn same_draft_input() -> CreateThreadInput {
    CreateThreadInput {
        thread_id: Some("t-same-draft".into()),
        project_id: PROJECT_ID.into(),
        title: "Same Identity Draft".into(),
        provider_id: "local-acp".into(),
        model: "default".into(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::NormalWork,
        first_message: Some(CreateThreadMessage {
            message_id: Some("msg-same-draft".into()),
            text: SAME_DRAFT_TEXT.into(),
        }),
    }
}

fn send_pair_for_same_identity(shell: &ShellHandle, env_a: &str) {
    let t = shell.for_identity(Some(env_a.to_string()));
    t.start_send_message(
        "cmd-same-send".into(),
        SendMessageInput {
            thread_id: THREAD_ID.into(),
            message_id: "msg-dup-1".into(),
            text: DUP_MSG_TEXT.into(),
            delivery: MessageDelivery::Automatic,
        },
    )
    .expect("same send");
    t.start_create_thread("cmd-same-draft".into(), same_draft_input())
        .expect("same draft");
}

fn wait_same_pair_and_live_cache(shell: &ShellHandle) -> Vec<ShellEvent> {
    let (mut send_ok, mut draft_ok, mut live_again) = (false, false, false);
    wait_shell_event(shell, "both commands and live cache", |e| {
        send_ok |= matches!(e, ShellEvent::SendMessage { command_id, result } if command_id == "cmd-same-send" && result.is_ok());
        draft_ok |= matches!(e, ShellEvent::CreateThread { command_id, result } if command_id == "cmd-same-draft" && result.is_ok());
        live_again |= matches!(e, ShellEvent::Thread(Some(d)) if d.phase == ThreadPhase::Live);
        send_ok && draft_ok && live_again
    })
}

fn wait_repeated_pair(shell: &ShellHandle) {
    let (mut send_n, mut draft_n) = (0usize, 0usize);
    let _ = wait_shell_event(shell, "repeated commands ok", |e| {
        send_n += usize::from(
            matches!(e, ShellEvent::SendMessage { command_id, result } if command_id == "cmd-same-send" && result.is_ok()),
        );
        draft_n += usize::from(
            matches!(e, ShellEvent::CreateThread { command_id, result } if command_id == "cmd-same-draft" && result.is_ok()),
        );
        send_n >= 1 && draft_n >= 1
    });
}

fn assert_same_identity_server_state(
    base_url: &str,
    secret: raktar_app::startup_secret::StartupSecret,
) {
    let (ids, snap) = read_server_state(base_url, secret);
    assert_eq!(
        ids.iter()
            .filter(|id| id.as_str() == "t-same-draft")
            .count(),
        1
    );
    let texts = message_texts(&snap);
    assert!(texts.iter().any(|t| t.as_str() == ROW_TEXT_A));
    assert_eq!(
        texts.iter().filter(|t| t.as_str() == DUP_MSG_TEXT).count(),
        1
    );
}

#[test]
fn check2_same_identity_new_address_keeps_cache_and_delivers_send_once() {
    let _guard = lock_tests();
    let sh = composer::TempDir::new("iso-check2-sh");
    let (pa, launcher) = (free_port(), create_switch_launcher(sh.path()));
    let (pb, secret) = (distinct_port(pa), launcher.startup_secret());
    let (home, _ws, s1, env_a) = seed_pair(
        "iso-check2",
        "1",
        pa,
        &secret,
        TITLE_A,
        (MSG_ID_A, ROW_TEXT_A),
    );
    let shell = spawn_shell_from_launcher(launcher);
    let mut relay = SwitchRelay::bind_first(sh.path(), pa);
    wait_shell_connected(&shell, &env_a, "connected port A");
    shell
        .for_identity(Some(env_a.clone()))
        .set_thread(Some(THREAD_ID.into()))
        .expect("set thread");
    wait_thread_phase(&shell, &env_a, ThreadPhase::Live, "thread live port A");
    drop(s1);
    let _ = wait_shell_event(
        &shell,
        "disconnected",
        |e| matches!(e, ShellEvent::Snapshot(s) if s.view.state != ConnectionState::Connected),
    );
    send_pair_for_same_identity(&shell, &env_a);
    let s2 = RealServer::start(home.path(), pb, &secret);
    relay.switch_to(pb);
    let events = wait_same_pair_and_live_cache(&shell);
    assert!(
        events
            .iter()
            .all(|e| !matches!(e, ShellEvent::Thread(None)))
    );
    send_pair_for_same_identity(&shell, &env_a);
    wait_repeated_pair(&shell);
    assert_same_identity_server_state(&s2.base_url(), secret);
    shell.shutdown().expect("shutdown shell");
}

fn step_direct_until(
    shell: &mut LocalConnectionShell,
    origin: Instant,
    limit: Duration,
    label: &str,
    mut hit: impl FnMut(&LocalConnectionShell, &StreamNotice) -> bool,
) -> Vec<StreamNotice> {
    let deadline = Instant::now() + limit;
    let mut all = Vec::new();
    loop {
        shell.step(origin.elapsed()).expect("step direct shell");
        let batch = shell.take_stream_notices();
        let found = batch.iter().any(|notice| hit(shell, notice));
        all.extend(batch);
        if found {
            return all;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn wait_direct_address_change(
    shell: &mut LocalConnectionShell,
    origin: Instant,
    old_addr: Option<&str>,
) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        shell.step(origin.elapsed()).expect("step switch");
        let addr = shell.launcher().local_address();
        if addr.is_some() && addr != old_addr && shell.launcher().readiness_report().is_some() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out for new address");
        thread::sleep(Duration::from_millis(10));
    }
}

fn setup_direct_shell(
    sh: &std::path::Path,
    pa: u16,
    env_a: &str,
    launcher: raktar_app::launcher::LocalServerLauncher,
) -> (LocalConnectionShell, SwitchRelay, Instant) {
    let origin = Instant::now();
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start direct shell");
    let relay = SwitchRelay::bind_first(sh, pa);
    let deadline = Instant::now() + WAIT_LIMIT;
    while shell.view().state != ConnectionState::Connected
        || shell.view().identity.as_deref() != Some(env_a)
    {
        shell.step(origin.elapsed()).expect("step connect");
        assert!(Instant::now() < deadline, "timed out connecting A");
        thread::sleep(Duration::from_millis(10));
    }
    shell.set_thread(Some(THREAD_ID.into()));
    step_direct_until(
        &mut shell,
        origin,
        WAIT_LIMIT,
        "live A",
        |_, n| matches!(n, StreamNotice::Thread(Some(d)) if d.phase == ThreadPhase::Live),
    );
    shell.set_thread(None);
    step_direct_until(&mut shell, origin, WAIT_LIMIT, "closed A", |_, n| {
        matches!(n, StreamNotice::Thread(None))
    });
    (shell, relay, origin)
}

#[test]
fn same_identity_set_thread_during_unconfirmed_address_resumes_from_batched_updates() {
    let _guard = lock_tests();
    let sh = composer::TempDir::new("iso-batch-sh");
    let (pa, launcher) = (free_port(), create_switch_launcher(sh.path()));
    let (pb, secret) = (distinct_port(pa), launcher.startup_secret());
    let (home, _ws, s1, env_a) = seed_pair(
        "iso-batch",
        "1",
        pa,
        &secret,
        TITLE_A,
        (MSG_ID_A, ROW_TEXT_A),
    );
    let (mut shell, mut relay, origin) = setup_direct_shell(sh.path(), pa, &env_a, launcher);
    let old_addr = shell.launcher().local_address().map(str::to_string);
    drop(s1);
    let _s2 = RealServer::start(home.path(), pb, &secret);
    let spy = WsSpy::start(pb);
    let spy_port = spy.port();
    thread::scope(|scope| {
        let sw = scope.spawn(|| relay.switch_to(spy_port));
        wait_direct_address_change(&mut shell, origin, old_addr.as_deref());
        sw.join().expect("switch relay");
    });
    let _ = shell.take_stream_notices();
    shell.set_thread(Some(THREAD_ID.into()));
    let notices = shell.take_stream_notices();
    assert_eq!(spy.thread_subscribes(), 0);
    assert!(notices.iter().all(|n| {
        !matches!(n, StreamNotice::Thread(Some(d)) if d.phase == ThreadPhase::Synchronizing)
    }));
    poll_until("env unsubscribe on spy", || {
        (spy.env_unsubscribes() >= 1).then_some(())
    });
    thread::sleep(BATCH_QUEUE_SETTLE);
    step_direct_until(
        &mut shell,
        origin,
        BATCH_RESUME_LIMIT,
        "live B",
        |_, n| matches!(n, StreamNotice::Thread(Some(d)) if d.phase == ThreadPhase::Live),
    );
    assert_eq!(spy.thread_subscribes(), 1);
    shell.quit(origin.elapsed()).expect("quit direct shell");
}
