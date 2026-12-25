//! Integration tests for keeping commands of one server away from another server.
//! Covers Cases 1, 2, 4 and Check 2 for issue 729.

#[allow(dead_code)]
#[path = "support/identity_relay.rs"]
mod identity_relay;
mod support;

use std::{
    collections::BTreeMap,
    path::Path,
    pin::pin,
    task::{Context, Poll, Waker},
    thread,
    time::{Duration, Instant},
};

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext, px, size};
use identity_relay::{
    POLL_STEP, PROJECT_ID, RealServer, SwitchRelay, THREAD_ID, WAIT_LIMIT, create_switch_launcher,
    distinct_port, free_port, lock_tests, make_draft, seed_server_thread,
    spawn_shell_from_launcher, start_raw_client, wait_client_identity,
};
use raktar_app::{
    launcher::LocalServerLauncher,
    main_window::{AppRuntime, install_quit_observer, open_main_window},
    route_view::Route,
    send_machine::SendState,
    shell_connection::{LocalConnectionShell, StreamNotice},
    shell_runner::{ShellEvent, ShellHandle},
    startup_secret::StartupSecret,
    storage::{FileStateStore, LocalStateStore},
    thread_rename_model::RenameTarget,
    window_placement::{Placement, PlacementTracker},
};
use raktar_client::{
    AnswerApprovalRequestInput, ApprovalDecision, CatalogPhase, CatalogStreamEvent, ClientError,
    ConnectionState, DeleteThreadInput, FailureReason, MessageDelivery, RenameThreadInput,
    SendMessageInput, StopThreadInput, Subscription, ThreadPhase, ThreadStreamEvent,
};
use serde_json::Value;
use support::composer;

const WIN_W: i32 = 1_100;
const WIN_H: i32 = 720;
const TITLE_A: &str = "Server A Thread";
const TITLE_B: &str = "Server B Thread";
const MSG_ID_A: &str = "msg-iso-a";
const MSG_ID_B: &str = "msg-iso-b";
const ROW_TEXT_A: &str = "Original row on server A";
const ROW_TEXT_B: &str = "Original row on server B";
const DRAFT_ID_A: &str = "draft-case-1";
const DRAFT_TEXT_A: &str = "Draft secret only for server A";
const LEAK_MSG_TEXT: &str = "Leaked message from server A";
const LEAK_TITLE: &str = "Leaked Title From A";
const DUP_MSG_TEXT: &str = "Delivered once at new address";

macro_rules! check_mismatch {
    ($events:expr, $var:ident, $id:expr) => {{
        let found = $events.iter().find_map(|e| match e {
            ShellEvent::$var { command_id, result } if command_id == $id => Some(result),
            _ => None,
        });
        expect_mismatch(found, $id);
    }};
}

struct IsoServers {
    relay: SwitchRelay,
    server_a: Option<RealServer>,
    server_b: RealServer,
    _dirs: [composer::TempDir; 5],
    secret: StartupSecret,
    env_a: String,
    env_b: String,
}

fn seed_pair(
    prefix: &str,
    suffix: &str,
    port: u16,
    secret: &StartupSecret,
    title: &str,
    msg: (&str, &str),
) -> (composer::TempDir, composer::TempDir, RealServer, String) {
    let home = composer::TempDir::new(&format!("{prefix}-h{suffix}"));
    let ws = composer::TempDir::new(&format!("{prefix}-w{suffix}"));
    let server = RealServer::start(home.path(), port, secret);
    let env = seed_server_thread(
        &server.base_url(),
        secret.clone(),
        ws.path(),
        &format!("p{suffix}"),
        &format!("t{suffix}"),
        title,
        Some(msg),
    );
    (home, ws, server, env)
}

impl IsoServers {
    fn start(prefix: &str) -> (Self, LocalServerLauncher) {
        let sh = composer::TempDir::new(&format!("{prefix}-sh"));
        let (pa, launcher) = (free_port(), create_switch_launcher(sh.path()));
        let (pb, secret) = (distinct_port(pa), launcher.startup_secret());
        let (ha, wa, sa, env_a) =
            seed_pair(prefix, "a", pa, &secret, TITLE_A, (MSG_ID_A, ROW_TEXT_A));
        let (hb, wb, sb, env_b) =
            seed_pair(prefix, "b", pb, &secret, TITLE_B, (MSG_ID_B, ROW_TEXT_B));
        assert_ne!(env_a, env_b);
        let relay = SwitchRelay::bind_first(sh.path(), pa);
        let servers = Self {
            _dirs: [ha, hb, wa, wb, sh],
            server_a: Some(sa),
            server_b: sb,
            relay,
            secret,
            env_a,
            env_b,
        };
        (servers, launcher)
    }
}

fn poll_until<R>(label: &str, mut step: impl FnMut() -> Option<R>) -> R {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        if let Some(value) = step() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        thread::sleep(POLL_STEP);
    }
}

fn wait_window_until(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    label: &str,
    mut done: impl FnMut(&mut VisualTestContext, AnyWindowHandle) -> bool,
) {
    let started = Instant::now();
    poll_until(label, || {
        composer::with_main_view(visual, window, |v, _, cx| v.poll_at(started.elapsed(), cx));
        support::draw(visual);
        done(visual, window).then_some(())
    });
}

fn wait_shell_event(
    shell: &ShellHandle,
    label: &str,
    mut hit: impl FnMut(&ShellEvent) -> bool,
) -> Vec<ShellEvent> {
    let mut all = Vec::new();
    poll_until(label, || {
        let batch = shell.drain_events();
        let found = batch.iter().any(&mut hit);
        all.extend(batch);
        found.then(|| std::mem::take(&mut all))
    })
}

fn read_first_event<E, R>(
    mut sub: Subscription<E>,
    pick: impl Fn(E) -> Option<R>,
    label: &str,
) -> R {
    let mut cx = Context::from_waker(Waker::noop());
    let value = poll_until(label, || match pin!(sub.next()).as_mut().poll(&mut cx) {
        Poll::Ready(Some(event)) => pick(event),
        Poll::Ready(None) => panic!("{label} stream closed"),
        Poll::Pending => None,
    });
    let _ = sub.unsubscribe();
    value
}

fn read_server_state(base_url: &str, secret: StartupSecret) -> (Vec<String>, Value) {
    let (client, updates) = start_raw_client(base_url, secret);
    let _ = wait_client_identity(&updates);
    let cat = client.subscribe_catalog(None).expect("catalog");
    let rows = read_first_event(
        cat,
        |e| match e {
            CatalogStreamEvent::Snapshot(s) => Some(s.threads),
            _ => None,
        },
        "cat",
    );
    let sub = client
        .subscribe_thread(THREAD_ID, None, false)
        .expect("thr");
    let snap = read_first_event(
        sub,
        |e| match e {
            ThreadStreamEvent::Snapshot(s) => Some(s.projection),
            _ => None,
        },
        "thr",
    );
    client.shutdown().expect("shutdown inspect client");
    let ids = rows
        .iter()
        .filter_map(|r| r.get("id")?.as_str().map(str::to_string))
        .collect();
    (ids, snap)
}

fn open_live_window_on_a(
    cx: &mut TestAppContext,
    servers: &IsoServers,
    app_dir: &Path,
    launcher: LocalServerLauncher,
) -> (AnyWindowHandle, VisualTestContext) {
    let placement = Placement {
        x: 0,
        y: 0,
        width: WIN_W,
        height: WIN_H,
        maximized: false,
    };
    let shell = spawn_shell_from_launcher(launcher);
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            Some(shell),
            PlacementTracker::new(placement),
            Some(FileStateStore::new(app_dir)),
            Instant::now(),
        ));
        install_quit_observer(app);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    visual.simulate_resize(size(px(WIN_W as f32), px(WIN_H as f32)));
    support::activate(&mut visual);
    let env_a = servers.env_a.clone();
    wait_window_until(&mut visual, window, "catalog live on A", |vis, win| {
        composer::with_main_view(vis, win, |v, _, _| {
            v.connection_identity() == Some(env_a.as_str())
                && v.environment_identity() == Some(env_a.as_str())
                && v.route_view().catalog().phase == CatalogPhase::Live
        })
    });
    composer::with_main_view(&mut visual, window, |v, _, cx| {
        v.welcome_start_without_agent(cx)
    });
    support::draw(&mut visual);
    (window, visual)
}

fn message_texts(projection: &Value) -> Vec<String> {
    projection
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|i| i.get("body")?.get("text")?.as_str().map(str::to_string))
        .collect()
}

fn assert_server_b_untouched(base_url: &str, secret: StartupSecret) {
    let (ids, snap) = read_server_state(base_url, secret);
    assert_eq!(ids, vec![THREAD_ID.to_string()]);
    assert_eq!(snap["thread"]["title"].as_str(), Some(TITLE_B));
    let texts = message_texts(&snap);
    assert!(texts.iter().any(|t| t.contains(ROW_TEXT_B)));
    assert!(
        texts
            .iter()
            .all(|t| !t.contains(LEAK_MSG_TEXT) && !t.contains(DRAFT_TEXT_A))
    );
}

fn wait_shell_connected(shell: &ShellHandle, expected_env: &str, label: &str) {
    let target = expected_env.to_string();
    let _ = wait_shell_event(
        shell,
        label,
        |e| matches!(e, ShellEvent::Snapshot(s) if s.view.state == ConnectionState::Connected && s.view.identity.as_deref() == Some(target.as_str())),
    );
}

fn expect_mismatch<T>(result: Option<&Result<T, ClientError>>, label: &str) {
    let err = result.expect(label).as_ref().err().expect(label);
    assert_eq!(
        err.reason(),
        Some(FailureReason::EnvironmentMismatch),
        "{label}"
    );
}

fn send_all_five_for_identity(shell: &ShellHandle, env_a: &str) {
    let (t, id) = (shell.for_identity(Some(env_a.to_string())), THREAD_ID);
    let send = SendMessageInput {
        thread_id: id.into(),
        message_id: "m-leak".into(),
        text: LEAK_MSG_TEXT.into(),
        delivery: MessageDelivery::Automatic,
    };
    let ren = RenameThreadInput {
        thread_id: id.into(),
        title: LEAK_TITLE.into(),
    };
    let del = DeleteThreadInput {
        thread_id: id.into(),
    };
    let stop = StopThreadInput {
        thread_id: id.into(),
    };
    let ans = AnswerApprovalRequestInput {
        thread_id: id.into(),
        request_id: "req-1".into(),
        decision: ApprovalDecision::Approve,
    };
    t.start_send_message("c-send".into(), send).expect("send");
    t.start_rename_thread("c-rename".into(), ren)
        .expect("rename");
    t.start_delete_thread("c-delete".into(), del)
        .expect("delete");
    t.start_stop_thread("c-stop".into(), stop).expect("stop");
    t.start_approval_answer("c-answer".into(), ans)
        .expect("answer");
}

/// Case 2 (shell handle): all five targeted commands for env A fail after switching to B.
#[test]
fn case2_shell_for_identity_rejects_all_five_commands_after_switch() {
    let _guard = lock_tests();
    let (mut servers, launcher) = IsoServers::start("iso-c2-shell");
    let shell = spawn_shell_from_launcher(launcher);
    wait_shell_connected(&shell, &servers.env_a, "connected to A");
    servers.relay.switch_to(servers.server_b.port());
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

fn open_route_with_ready_agent(vis: &mut VisualTestContext, win: AnyWindowHandle, route: Route) {
    composer::with_main_view(vis, win, |v, w, cx| v.open_route(route, w, cx));
    support::agent::apply_environment_now(vis, win, support::agent::agent_environment("ready", 2));
    support::draw(vis);
}

fn open_thread_a_live(vis: &mut VisualTestContext, win: AnyWindowHandle, env_a: &str) {
    open_route_with_ready_agent(
        vis,
        win,
        Route::Thread {
            environment_id: env_a.into(),
            thread_id: THREAD_ID.into(),
        },
    );
    wait_window_until(vis, win, "thread A live", |vs, wn| {
        composer::with_main_view(vs, wn, |v, _, _| {
            v.route_view().thread().is_some_and(|d| {
                d.thread_id == THREAD_ID
                    && d.phase == ThreadPhase::Live
                    && d.environment_id.as_deref() == Some(env_a)
            })
        })
    });
}

/// Case 2 (live window): window still showing env A cannot mutate thread t1 on server B.
/// Approval answer uses the same app_lifecycle::with_shell path and is covered above.
#[gpui::test]
fn case2_window_still_showing_a_cannot_mutate_server_b(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let app_dir = composer::TempDir::new("iso-c2-win-app");
    let (mut servers, launcher) = IsoServers::start("iso-c2-win");
    let (window, mut visual) = open_live_window_on_a(cx, &servers, app_dir.path(), launcher);
    open_thread_a_live(&mut visual, window, &servers.env_a);
    servers.relay.switch_to(servers.server_b.port());
    thread::sleep(Duration::from_millis(200));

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
    thread::sleep(Duration::from_millis(250));
    assert_server_b_untouched(&servers.server_b.base_url(), servers.secret.clone());
    cx.update(|app| app.shutdown());
}

/// Case 1: draft first send after A disconnects and switches to B never reaches B.
#[gpui::test]
fn case1_draft_first_send_disconnect_then_switch_never_sends_to_b(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let app_dir = composer::TempDir::new("iso-c1-app");
    let (mut servers, launcher) = IsoServers::start("iso-c1");
    let mut drafts = BTreeMap::new();
    drafts.insert(
        DRAFT_ID_A.into(),
        make_draft(DRAFT_ID_A, &servers.env_a, PROJECT_ID, DRAFT_TEXT_A),
    );
    FileStateStore::new(app_dir.path())
        .save_drafts(&drafts)
        .expect("save draft");
    let (window, mut visual) = open_live_window_on_a(cx, &servers, app_dir.path(), launcher);
    open_route_with_ready_agent(
        &mut visual,
        window,
        Route::Draft {
            draft_id: DRAFT_ID_A.into(),
        },
    );
    assert_eq!(
        composer::composer_text(&mut visual, window).as_deref(),
        Some(DRAFT_TEXT_A)
    );

    servers.server_a = None;
    support::press(&mut visual, "enter");
    wait_window_until(&mut visual, window, "draft send started", |vis, win| {
        composer::with_main_view(vis, win, |v, _, _| {
            !matches!(v.draft_send_state(DRAFT_ID_A), SendState::Idle)
        })
    });
    servers.relay.switch_to(servers.server_b.port());
    let env_b = servers.env_b.clone();
    wait_window_until(&mut visual, window, "switched to B", |vis, win| {
        composer::with_main_view(vis, win, |v, _, _| {
            v.connection_identity() == Some(env_b.as_str())
                && v.route_view().catalog().phase == CatalogPhase::Live
        })
    });
    assert_server_b_untouched(&servers.server_b.base_url(), servers.secret.clone());
    cx.update(|app| app.shutdown());
}

fn step_until_shell(
    shell: &mut LocalConnectionShell,
    started: Instant,
    label: &str,
    mut done: impl FnMut(&LocalConnectionShell, &[StreamNotice]) -> bool,
) -> Vec<StreamNotice> {
    let mut all = Vec::new();
    poll_until(label, || {
        shell.step(started.elapsed()).expect("shell step");
        let batch = shell.take_stream_notices();
        let hit = done(shell, &batch);
        all.extend(batch);
        hit.then(|| std::mem::take(&mut all))
    })
}

/// Case 4: opening a cached thread while disconnected does not subscribe on server B.
#[test]
fn case4_no_thread_subscription_during_disconnect_across_identity_switch() {
    let _guard = lock_tests();
    let (mut servers, launcher) = IsoServers::start("iso-c4");
    let (started, mut shell) = (Instant::now(), LocalConnectionShell::new(launcher));
    shell.start(Duration::ZERO).expect("start shell");
    let env_a = servers.env_a.clone();
    let _ = step_until_shell(&mut shell, started, "connected A", |s, _| {
        s.view().state == ConnectionState::Connected && s.view().identity.as_deref() == Some(&env_a)
    });
    shell.set_thread(Some(THREAD_ID.into()));
    let _ = step_until_shell(&mut shell, started, "thread A live", |_, n| {
        n.iter()
            .any(|x| matches!(x, StreamNotice::Thread(Some(d)) if d.phase == ThreadPhase::Live))
    });
    shell.set_thread(None);
    let _ = step_until_shell(&mut shell, started, "thread closed", |_, n| {
        n.iter().any(|x| matches!(x, StreamNotice::Thread(None)))
    });

    servers.server_a = None;
    let _ = step_until_shell(&mut shell, started, "disconnected", |s, _| {
        s.view().state != ConnectionState::Connected
    });
    shell.set_thread(Some(THREAD_ID.into()));
    servers.relay.switch_to(servers.server_b.port());
    let env_b = servers.env_b.clone();
    let notices = step_until_shell(&mut shell, started, "catalog live on B", |s, batch| {
        s.view().state == ConnectionState::Connected
            && s.view().identity.as_deref() == Some(&env_b)
            && batch.iter().any(|n| {
                matches!(n, StreamNotice::Catalog { environment_id, data }
                    if environment_id.as_deref() == Some(env_b.as_str())
                        && data.phase == CatalogPhase::Live)
            })
    });
    assert!(
        notices
            .iter()
            .all(|n| !matches!(n, StreamNotice::Thread(Some(_))))
    );
    shell.quit(started.elapsed()).expect("quit shell");
}

fn send_repeated_and_count(
    shell: &ShellHandle,
    env_a: &str,
    url: &str,
    secret: StartupSecret,
) -> usize {
    let input = SendMessageInput {
        thread_id: THREAD_ID.into(),
        message_id: "msg-dup-1".into(),
        text: DUP_MSG_TEXT.into(),
        delivery: MessageDelivery::Automatic,
    };
    let t = shell.for_identity(Some(env_a.to_string()));
    t.start_send_message("cmd-dup-1".into(), input.clone())
        .expect("first send");
    t.start_send_message("cmd-dup-1".into(), input)
        .expect("repeat send");
    let mut ok = 0usize;
    let _ = wait_shell_event(shell, "two send replies", |e| {
        ok += usize::from(
            matches!(e, ShellEvent::SendMessage { command_id, result } if command_id == "cmd-dup-1" && result.is_ok()),
        );
        ok >= 2
    });
    let (_, snap) = read_server_state(url, secret);
    message_texts(&snap)
        .iter()
        .filter(|s| s.as_str() == DUP_MSG_TEXT)
        .count()
}

/// Check 2: same identity at a new address keeps cache and delivers a repeated send once.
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
        .set_thread(Some(THREAD_ID.into()))
        .expect("set thread");
    let _ = wait_shell_event(
        &shell,
        "thread live port A",
        |e| matches!(e, ShellEvent::Thread(Some(d)) if d.phase == ThreadPhase::Live),
    );
    drop(s1);
    let s2 = RealServer::start(home.path(), pb, &secret);
    relay.switch_to(pb);
    let _ = wait_shell_event(&shell, "process ended on switch", |e| {
        matches!(e, ShellEvent::ProcessEnded)
    });
    wait_shell_connected(&shell, &env_a, "connected port B");
    assert_eq!(
        send_repeated_and_count(&shell, &env_a, &s2.base_url(), secret),
        1
    );
    shell.shutdown().expect("shutdown shell");
}
