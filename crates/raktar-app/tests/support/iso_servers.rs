//! Real-server isolation harness shared by the server command isolation tests.

use std::{
    path::Path,
    pin::pin,
    task::{Context, Poll, Waker},
    thread,
    time::Instant,
};

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext, px, size};
use raktar_app::{
    launcher::LocalServerLauncher,
    main_window::{AppRuntime, install_quit_observer, open_main_window},
    route_view::Route,
    shell_runner::{ShellEvent, ShellHandle},
    startup_secret::StartupSecret,
    storage::FileStateStore,
    window_placement::{Placement, PlacementTracker},
};
use raktar_client::{
    AnswerApprovalRequestInput, ApprovalDecision, CatalogPhase, CatalogStreamEvent, ClientError,
    ConnectionState, DeleteThreadInput, FailureReason, MessageDelivery, RenameThreadInput,
    SendMessageInput, StopThreadInput, Subscription, ThreadPhase, ThreadStreamEvent,
};
use serde_json::Value;

use crate::identity_relay::{
    POLL_STEP, RealServer, SwitchRelay, THREAD_ID, WAIT_LIMIT, create_switch_launcher,
    distinct_port, free_port, seed_server_thread, spawn_shell_from_launcher, start_raw_client,
    wait_client_identity,
};
use crate::support::{self, composer};

pub const WIN_W: i32 = 1_100;
pub const WIN_H: i32 = 720;
pub const TITLE_A: &str = "Server A Thread";
pub const TITLE_B: &str = "Server B Thread";
pub const MSG_ID_A: &str = "msg-iso-a";
pub const MSG_ID_B: &str = "msg-iso-b";
pub const ROW_TEXT_A: &str = "Original row on server A";
pub const ROW_TEXT_B: &str = "Original row on server B";
pub const DRAFT_TEXT_A: &str = "Draft secret only for server A";
pub const LEAK_MSG_TEXT: &str = "Leaked message from server A";
pub const LEAK_TITLE: &str = "Leaked Title From A";

pub struct IsoServers {
    pub relay: Option<SwitchRelay>,
    pub server_a: Option<RealServer>,
    pub server_b: RealServer,
    pub _dirs: [composer::TempDir; 5],
    pub port_a: u16,
    pub secret: StartupSecret,
    pub env_a: String,
    pub env_b: String,
}

pub fn seed_pair(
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
    pub fn start(prefix: &str) -> (Self, LocalServerLauncher) {
        let sh = composer::TempDir::new(&format!("{prefix}-sh"));
        let (pa, launcher) = (free_port(), create_switch_launcher(sh.path()));
        let (pb, secret) = (distinct_port(pa), launcher.startup_secret());
        let (ha, wa, sa, env_a) =
            seed_pair(prefix, "a", pa, &secret, TITLE_A, (MSG_ID_A, ROW_TEXT_A));
        let (hb, wb, sb, env_b) =
            seed_pair(prefix, "b", pb, &secret, TITLE_B, (MSG_ID_B, ROW_TEXT_B));
        assert_ne!(env_a, env_b);
        let servers = Self {
            _dirs: [ha, hb, wa, wb, sh],
            port_a: pa,
            server_a: Some(sa),
            server_b: sb,
            relay: None,
            secret,
            env_a,
            env_b,
        };
        (servers, launcher)
    }

    pub fn bind_relay(&mut self) {
        self.relay = Some(SwitchRelay::bind_first(self._dirs[4].path(), self.port_a));
    }

    pub fn switch_to_port(&mut self, port: u16) {
        self.relay.as_mut().expect("relay bound").switch_to(port);
    }

    pub fn switch_to_b(&mut self) {
        self.switch_to_port(self.server_b.port());
    }
}

pub fn poll_until<R>(label: &str, mut step: impl FnMut() -> Option<R>) -> R {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        if let Some(value) = step() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        thread::sleep(POLL_STEP);
    }
}

pub fn wait_window_until(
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

pub fn wait_shell_event(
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

fn read_first_event<E, R>(mut sub: Subscription<E>, pick: impl Fn(E) -> Option<R>, lbl: &str) -> R {
    let mut cx = Context::from_waker(Waker::noop());
    let value = poll_until(lbl, || match pin!(sub.next()).as_mut().poll(&mut cx) {
        Poll::Ready(Some(event)) => pick(event),
        Poll::Ready(None) => panic!("{lbl} stream closed"),
        Poll::Pending => None,
    });
    let _ = sub.unsubscribe();
    value
}

pub fn read_server_state(base_url: &str, secret: StartupSecret) -> (Vec<String>, Value) {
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

pub fn open_live_window_on_a(
    cx: &mut TestAppContext,
    servers: &mut IsoServers,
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
    servers.bind_relay();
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

pub fn message_texts(projection: &Value) -> Vec<String> {
    projection
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|i| i.get("body")?.get("text")?.as_str().map(str::to_string))
        .collect()
}

pub fn assert_server_b_untouched(base_url: &str, secret: StartupSecret) {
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

pub fn wait_shell_connected(shell: &ShellHandle, expected_env: &str, label: &str) {
    let target = expected_env.to_string();
    let _ = wait_shell_event(shell, label, |e| {
        matches!(
            e,
            ShellEvent::Snapshot(s)
                if s.view.state == ConnectionState::Connected
                    && s.view.identity.as_deref() == Some(target.as_str())
        )
    });
}

pub fn wait_thread_phase(shell: &ShellHandle, env: &str, phase: ThreadPhase, label: &str) {
    let target = env.to_string();
    let _ = wait_shell_event(shell, label, |e| {
        matches!(
            e,
            ShellEvent::Thread(Some(d))
                if d.environment_id.as_deref() == Some(target.as_str()) && d.phase == phase
        )
    });
}

pub fn expect_mismatch<T>(result: Option<&Result<T, ClientError>>, label: &str) {
    let err = result.expect(label).as_ref().err().expect(label);
    assert_eq!(
        err.reason(),
        Some(FailureReason::EnvironmentMismatch),
        "{label}"
    );
}

pub fn send_all_five_for_identity(shell: &ShellHandle, env_a: &str) {
    let (t, id) = (shell.for_identity(Some(env_a.to_string())), THREAD_ID);
    t.start_send_message(
        "c-send".into(),
        SendMessageInput {
            thread_id: id.into(),
            message_id: "m-leak".into(),
            text: LEAK_MSG_TEXT.into(),
            delivery: MessageDelivery::Automatic,
        },
    )
    .expect("send");
    t.start_rename_thread(
        "c-rename".into(),
        RenameThreadInput {
            thread_id: id.into(),
            title: LEAK_TITLE.into(),
        },
    )
    .expect("rename");
    t.start_delete_thread(
        "c-delete".into(),
        DeleteThreadInput {
            thread_id: id.into(),
        },
    )
    .expect("delete");
    t.start_stop_thread(
        "c-stop".into(),
        StopThreadInput {
            thread_id: id.into(),
        },
    )
    .expect("stop");
    t.start_approval_answer(
        "c-answer".into(),
        AnswerApprovalRequestInput {
            thread_id: id.into(),
            request_id: "req-1".into(),
            decision: ApprovalDecision::Approve,
        },
    )
    .expect("answer");
}

pub fn open_route_with_ready_agent(
    vis: &mut VisualTestContext,
    win: AnyWindowHandle,
    route: Route,
) {
    composer::with_main_view(vis, win, |v, w, cx| v.open_route(route, w, cx));
    support::agent::apply_environment_now(vis, win, support::agent::agent_environment("ready", 2));
    support::draw(vis);
}

pub fn open_thread_a_live(vis: &mut VisualTestContext, win: AnyWindowHandle, env_a: &str) {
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
