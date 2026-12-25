mod support;

use std::fs;
use std::future::Future;
use std::io::BufReader;
use std::net::{IpAddr, Ipv4Addr, TcpListener};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::pin::pin;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{
    Mutex, MutexGuard,
    mpsc::{self, Receiver},
};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use raktar_app::local_connection::{LOCAL_ENVIRONMENT_MISMATCH_NOTE, LocalConnectionView};
use raktar_app::local_state::{Draft, SidebarState, ThreadTextKey};
use raktar_app::route_view::Route;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_runner::{ShellEvent, ShellSnapshot};
use raktar_app::startup_secret::{StartupSecret, current_window_number};
use raktar_app::storage::{
    DRAFTS_FILE, FileStateStore, LocalStateStore, SIDEBAR_FILE, THREAD_TEXTS_FILE,
};
use raktar_app::stream_controller::{StreamAction, StreamController};
use raktar_client::{
    CatalogPhase, CatalogStreamEvent, ClientError, ConnectionClient, ConnectionConfig,
    ConnectionState, ConnectionUpdate, CreateProjectInput, CreateThreadInput, FailureReason,
    KeepAliveTiming, PermissionMode, Subscription, ThreadPhase, ThreadStreamEvent, WorkStyle,
};
use raktar_launch::{
    LaunchMessage, ServerReport, read_server_report, write_launch_message, write_stop_request,
};
use raktar_wire::StartupToken;
use support::composer;

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const STOP_WAIT_LIMIT: Duration = Duration::from_secs(5);
const POLL_STEP: Duration = Duration::from_millis(25);
const EXIT_POLL_STEP: Duration = Duration::from_millis(10);
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PROJECT_ID: &str = "p1";
const PROJECT_TITLE: &str = "Harbor Notes";
const THREAD_ID: &str = "t1";
const THREAD_TITLE: &str = "Release plan";
const DRAFT_ID: &str = "d1";
const DRAFT_CREATED_AT_MS: i64 = 1;
const PROVIDER_ID: &str = "local-acp";
const DEFAULT_MODEL: &str = "default";
const CMD_PROJECT: &str = "cmd-reconnect-project";
const CMD_THREAD: &str = "cmd-reconnect-thread";
const RESTART_THREAD_TEXT: &str = "kept thread text";
const RESTART_DRAFT_TEXT: &str = "kept draft text";
const MISMATCH_THREAD_TEXT: &str = "keep thread text on mismatch";
const MISMATCH_DRAFT_TEXT: &str = "keep draft on mismatch";
const NEW_PORT_THREAD_TEXT: &str = "keep thread text at new port";
const NEW_PORT_DRAFT_TEXT: &str = "keep draft at new port";
const CLOCK_ERROR: &str = "the startup token clock is not valid";
const TOKEN_ERROR: &str = "the startup token could not be derived";

static SERVER_TEST_LOCK: Mutex<()> = Mutex::new(());

fn test_lock() -> MutexGuard<'static, ()> {
    SERVER_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner())
}

fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind loopback");
    listener.local_addr().expect("local addr").port()
}

struct RealServer {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    port: u16,
}

impl RealServer {
    fn start(home: &Path, port: u16, secret: &StartupSecret) -> Self {
        let mut cmd = Command::new(find_server_binary().expect("find server binary"));
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let mut child = cmd.spawn().expect("spawn real server");
        let (mut stdin, stdout) = (
            child.stdin.take().expect("in"),
            child.stdout.take().expect("out"),
        );
        let w = current_window_number(SystemTime::now()).expect("startup window");
        let msg = LaunchMessage {
            home_path: std::path::absolute(home).expect("abs home"),
            bind_host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port,
            startup_secret: secret.as_str().into(),
            startup_token: secret.startup_token(w).expect("startup token"),
        };
        write_launch_message(&mut stdin, &msg).expect("write launch");
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            while let Ok(Some(rep)) = read_server_report(&mut r) {
                if tx.send(rep).is_err() {
                    break;
                }
            }
        });
        let mut srv = Self {
            child: Some(child),
            stdin: Some(stdin),
            port,
        };
        wait_server_ready(&rx);
        assert!(
            srv.child
                .as_mut()
                .expect("c")
                .try_wait()
                .expect("w")
                .is_none()
        );
        srv
    }
    fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}
impl Drop for RealServer {
    fn drop(&mut self) {
        if let Some(mut s) = self.stdin.take() {
            let _ = write_stop_request(&mut s);
        }
        let Some(mut c) = self.child.take() else {
            return;
        };
        if !wait_child_exit(&mut c, STOP_WAIT_LIMIT) {
            let _ = c.kill();
            let _ = wait_child_exit(&mut c, STOP_WAIT_LIMIT);
        }
    }
}

fn wait_server_ready(reports: &Receiver<ServerReport>) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        match reports.recv_timeout(POLL_STEP) {
            Ok(ServerReport::Readiness(_)) => return,
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => assert!(Instant::now() < deadline, "not ready"),
            Err(mpsc::RecvTimeoutError::Disconnected) => panic!("server closed before ready"),
        }
    }
}

fn wait_child_exit(child: &mut Child, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if !matches!(child.try_wait(), Ok(None)) {
            return true;
        }
        thread::sleep(EXIT_POLL_STEP);
    }
    !matches!(child.try_wait(), Ok(None))
}

fn run_future<T>(future: impl Future<Output = T>, label: &str) -> T {
    let (mut fut, mut cx) = (pin!(future), Context::from_waker(Waker::noop()));
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        if let Poll::Ready(val) = fut.as_mut().poll(&mut cx) {
            return val;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        thread::sleep(POLL_STEP);
    }
}

fn drain_sub<E>(slot: &mut Option<Subscription<E>>, is_term: fn(&E) -> bool, closed: E) -> Vec<E> {
    let (mut out, mut done) = (Vec::new(), false);
    if let Some(sub) = slot.as_mut() {
        let mut cx = Context::from_waker(Waker::noop());
        while let Poll::Ready(item) = pin!(sub.next()).as_mut().poll(&mut cx) {
            let Some(ev) = item else {
                out.push(closed);
                done = true;
                break;
            };
            done = is_term(&ev);
            out.push(ev);
            if done {
                break;
            }
        }
    }
    if done {
        *slot = None;
    }
    out
}

fn close_sub<E>(slot: &mut Option<Subscription<E>>) {
    if let Some(sub) = slot.take() {
        let _ = sub.unsubscribe();
    }
}

fn is_mismatch(u: &ConnectionUpdate) -> bool {
    u.state == ConnectionState::Failed
        && u.failure.as_ref().and_then(ClientError::reason)
            == Some(FailureReason::EnvironmentMismatch)
}

struct ClientBridge {
    client: Option<ConnectionClient>,
    updates: Receiver<ConnectionUpdate>,
    view: LocalConnectionView,
    last_conn: ConnectionState,
    server_ready: bool,
    streams: StreamController,
    cat_sub: Option<Subscription<CatalogStreamEvent>>,
    thr_sub: Option<Subscription<ThreadStreamEvent>>,
    cat_rev: Option<u64>,
    thr_rev: Option<u64>,
    seen: Vec<ConnectionUpdate>,
}

macro_rules! open_stream {
    ($self:expr, $slot:ident, $event_fn:ident, $closed:expr, $c:ident => $call:expr) => {{
        close_sub(&mut $self.$slot);
        if let Some($c) = $self.client.as_ref() {
            match $call {
                Ok(sub) => $self.$slot = Some(sub),
                Err(_) => {
                    let a = $self.streams.$event_fn($closed, Instant::now());
                    $self.run_actions(a);
                }
            }
        }
    }};
}

impl ClientBridge {
    fn start(base_url: &str, secret: StartupSecret) -> Self {
        let token_source = Box::new(move || {
            let w = current_window_number(SystemTime::now())
                .map_err(|_| ClientError::input(CLOCK_ERROR))?;
            secret
                .startup_token(w)
                .map(StartupToken::new)
                .map_err(|_| ClientError::input(TOKEN_ERROR))
        });
        let config = ConnectionConfig {
            base_url: base_url.into(),
            startup_token_source: token_source,
            keep_alive: KeepAliveTiming::default(),
            expected_environment_identity: None,
        };
        let (client, updates) = ConnectionClient::start(config).expect("start client");
        client.set_server_ready_at(base_url).expect("mark ready");
        let mut b = Self {
            client: Some(client),
            updates,
            view: LocalConnectionView::initial(),
            last_conn: ConnectionState::Connecting,
            server_ready: true,
            streams: StreamController::new(),
            cat_sub: None,
            thr_sub: None,
            cat_rev: None,
            thr_rev: None,
            seen: Vec::new(),
        };
        let actions = b.streams.start(Instant::now());
        b.run_actions(actions);
        b
    }

    fn client(&self) -> &ConnectionClient {
        self.client.as_ref().expect("client running")
    }

    fn create_project_and_thread(&self, workspace: &Path) {
        let project = CreateProjectInput {
            project_id: PROJECT_ID.into(),
            title: PROJECT_TITLE.into(),
            workspace_root: workspace.to_string_lossy().into_owned(),
            create_folder: true,
        };
        let thread = CreateThreadInput {
            thread_id: Some(THREAD_ID.into()),
            project_id: PROJECT_ID.into(),
            title: THREAD_TITLE.into(),
            provider_id: PROVIDER_ID.into(),
            model: DEFAULT_MODEL.into(),
            permission_mode: PermissionMode::Unrestricted,
            work_style: WorkStyle::NormalWork,
            first_message: None,
        };
        run_future(self.client().create_project(CMD_PROJECT, project), "p").expect("project");
        run_future(self.client().create_thread(CMD_THREAD, thread), "t").expect("thread");
    }

    fn snapshot(&self) -> ShellSnapshot {
        ShellSnapshot {
            view: self.view.clone(),
            server_ready: self.server_ready,
            readiness_seen: true,
        }
    }

    fn poll(&mut self, now: Instant) -> Vec<ShellEvent> {
        let mut events = Vec::new();
        // Forward every update immediately so back-to-back reconnect transitions are never skipped.
        while let Ok(u) = self.updates.try_recv() {
            self.seen.push(u.clone());
            self.view = self.view.clone().apply_update(u);
            self.streams.set_identity(self.view.identity.as_deref());
            self.apply_conn(self.view.state, now);
            events.push(ShellEvent::Snapshot(self.snapshot()));
        }
        macro_rules! pump_sub {
            ($slot:ident, $ty:ident, $handler:ident) => {
                for ev in drain_sub(
                    &mut self.$slot,
                    |e| matches!(e, $ty::Error(_) | $ty::Closed | $ty::Failed(_)),
                    $ty::Closed,
                ) {
                    let a = self.streams.$handler(ev, now);
                    self.run_actions(a);
                }
            };
        }
        pump_sub!(cat_sub, CatalogStreamEvent, catalog_event);
        pump_sub!(thr_sub, ThreadStreamEvent, thread_event);
        let actions = self.streams.tick(now);
        self.run_actions(actions);
        self.collect_events(events)
    }

    fn apply_conn(&mut self, state: ConnectionState, now: Instant) {
        let prev = self.last_conn;
        if prev == state {
            return;
        }
        self.last_conn = state;
        let actions = if prev == ConnectionState::Connected && state != ConnectionState::Connected {
            close_sub(&mut self.cat_sub);
            close_sub(&mut self.thr_sub);
            self.streams.connection_lost(now)
        } else if state == ConnectionState::Connected {
            self.streams.connection_ready(now)
        } else {
            Vec::new()
        };
        self.run_actions(actions);
    }

    fn run_actions(&mut self, actions: Vec<StreamAction>) {
        for action in actions {
            match action {
                StreamAction::SubscribeCatalog(cur) => {
                    open_stream!(self, cat_sub, catalog_event, CatalogStreamEvent::Closed, c => c.subscribe_catalog(cur))
                }
                StreamAction::ReloadCatalog => {
                    open_stream!(self, cat_sub, catalog_event, CatalogStreamEvent::Closed, c => c.subscribe_catalog(None))
                }
                StreamAction::CloseCatalog => close_sub(&mut self.cat_sub),
                StreamAction::SubscribeThread {
                    thread_id,
                    cursor,
                    stream_text,
                } => {
                    open_stream!(self, thr_sub, thread_event, ThreadStreamEvent::Closed, c => c.subscribe_thread(&thread_id, cursor, stream_text))
                }
                StreamAction::UnsubscribeThread => close_sub(&mut self.thr_sub),
            }
        }
    }

    fn collect_events(&mut self, mut events: Vec<ShellEvent>) -> Vec<ShellEvent> {
        let (cat, thr) = (
            self.streams.catalog_revision(),
            self.streams.thread_revision(),
        );
        if self.cat_rev.replace(cat) != Some(cat) {
            events.push(ShellEvent::Catalog {
                environment_id: self.streams.identity().map(str::to_string),
                data: self.streams.catalog_data(),
            });
        }
        if self.thr_rev.replace(thr) != Some(thr) {
            events.push(ShellEvent::Thread(self.streams.thread_data()));
        }
        events
    }

    fn close_all(&mut self) -> Option<ConnectionClient> {
        close_sub(&mut self.cat_sub);
        close_sub(&mut self.thr_sub);
        self.client.take()
    }

    fn shutdown(mut self) {
        if let Some(c) = self.close_all() {
            c.shutdown().expect("shutdown client");
        }
    }
}
impl Drop for ClientBridge {
    fn drop(&mut self) {
        if let Some(c) = self.close_all() {
            let _ = c.shutdown();
        }
    }
}

type Setup = (
    composer::TempDir,
    composer::TempDir,
    u16,
    StartupSecret,
    RealServer,
    Harness,
);

fn start_setup(cx: &mut TestAppContext, prefix: &str, draft: &str, thread: &str) -> Setup {
    let home_a = composer::TempDir::new(&format!("{prefix}-home-a"));
    let workspace = composer::TempDir::new(&format!("{prefix}-workspace"));
    let (port_a, secret) = (free_port(), StartupSecret::generate().expect("secret"));
    let server = RealServer::start(home_a.path(), port_a, &secret);
    let mut harness = Harness::connect(
        cx,
        &format!("{prefix}-app"),
        &server,
        secret.clone(),
        workspace.path(),
    );
    harness.open_and_wait_thread_live();
    harness.seed_texts(draft, thread);
    (home_a, workspace, port_a, secret, server, harness)
}

fn read_saved_bytes(dir: &Path) -> [Vec<u8>; 3] {
    [SIDEBAR_FILE, DRAFTS_FILE, THREAD_TEXTS_FILE].map(|f| fs::read(dir.join(f)).expect(f))
}

struct Harness {
    app_dir: composer::TempDir,
    bridge: ClientBridge,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    started: Instant,
    environment_id: String,
}

impl Harness {
    fn connect(
        cx: &mut TestAppContext,
        app_label: &str,
        srv: &RealServer,
        secret: StartupSecret,
        ws: &Path,
    ) -> Self {
        let mut bridge = ClientBridge::start(&srv.base_url(), secret);
        let deadline = Instant::now() + WAIT_LIMIT;
        let environment_id = loop {
            let _ = bridge.poll(Instant::now());
            if bridge.view.state == ConnectionState::Connected
                && let Some(id) = bridge.view.identity.clone()
            {
                break id;
            }
            assert!(Instant::now() < deadline, "client did not connect");
            thread::sleep(POLL_STEP);
        };
        bridge.create_project_and_thread(ws);
        let (app_dir, window, visual) = composer::open_window(cx, app_label, |_| {});
        let mut h = Self {
            app_dir,
            bridge,
            window,
            visual,
            started: Instant::now(),
            environment_id,
        };
        let initial = vec![
            ShellEvent::Snapshot(h.bridge.snapshot()),
            ShellEvent::Catalog {
                environment_id: h.bridge.streams.identity().map(str::to_string),
                data: h.bridge.streams.catalog_data(),
            },
        ];
        h.apply_events(initial);
        h.wait_pumped("live catalog", |h| {
            let tree = support::a11y_tree(&mut h.visual);
            let live = composer::with_main_view(&mut h.visual, h.window, |v, _, _| {
                let c = v.route_view().catalog();
                c.phase == CatalogPhase::Live && c.thread(THREAD_ID).is_some()
            });
            live && tree.contains(THREAD_TITLE)
        });
        h
    }

    fn apply_events(&mut self, events: Vec<ShellEvent>) {
        let now = self.started.elapsed();
        composer::with_main_view(&mut self.visual, self.window, |v, _, cx| {
            for ev in events {
                v.apply_shell_event(ev, now, cx);
            }
            v.poll_at(now, cx);
        });
        support::draw(&mut self.visual);
    }

    fn wait_pumped(&mut self, label: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            let events = self.bridge.poll(Instant::now());
            self.apply_events(events);
            if done(self) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {label}");
            thread::sleep(POLL_STEP);
        }
    }

    fn open_and_wait_thread_live(&mut self) {
        let route = Route::Thread {
            environment_id: self.environment_id.clone(),
            thread_id: THREAD_ID.into(),
        };
        composer::with_main_view(&mut self.visual, self.window, |v, w, cx| {
            v.open_route(route, w, cx)
        });
        support::activate(&mut self.visual);
        let actions = self
            .bridge
            .streams
            .route_changed(Some(THREAD_ID.into()), Instant::now());
        self.bridge.run_actions(actions);
        let events = self.bridge.collect_events(Vec::new());
        self.apply_events(events);
        self.wait_pumped("live thread", |h| {
            composer::with_main_view(&mut h.visual, h.window, |v, _, _| {
                v.route_view()
                    .thread()
                    .is_some_and(|d| d.thread_id == THREAD_ID && d.phase == ThreadPhase::Live)
            })
        });
    }

    fn seed_texts(&mut self, draft_text: &str, thread_text: &str) {
        let draft = Draft {
            draft_id: DRAFT_ID.into(),
            environment_id: self.environment_id.clone(),
            project_id: PROJECT_ID.into(),
            created_at_ms: DRAFT_CREATED_AT_MS,
            text: draft_text.into(),
            configured_provider: None,
            model: None,
            permission_mode: None,
            promotion_target: None,
            first_message_id: None,
            promotion_started_this_run: false,
        };
        composer::with_main_view(&mut self.visual, self.window, |v, _, cx| {
            v.seed_picture_drafts(vec![draft], cx)
        });
        composer::set_composer_text(&mut self.visual, self.window, thread_text);
        let settled = composer::wait_for(|| {
            let pending = composer::with_main_view(&mut self.visual, self.window, |v, _, cx| {
                v.poll_state_writes_due(cx);
                v.state_writes_pending(cx)
            });
            self.visual.run_until_parked();
            !pending
        });
        assert!(settled, "state writes did not settle");
        support::draw(&mut self.visual);
        self.assert_saved_texts(&self.environment_id, draft_text, thread_text);
    }

    fn wait_reconnected(&mut self, id: &str, need_thread: bool, label: &str) {
        self.wait_pumped(label, |h| {
            let saw = h.bridge.seen.iter().any(|u| {
                u.state == ConnectionState::Connected && u.identity.as_deref() == Some(id)
            });
            let ready = composer::with_main_view(&mut h.visual, h.window, |v, _, _| {
                let c = v.route_view().catalog();
                let cat_ok = c.phase == CatalogPhase::Live && c.thread(THREAD_ID).is_some();
                let thr_ok = !need_thread
                    || v.route_view()
                        .thread()
                        .is_some_and(|d| d.thread_id == THREAD_ID && d.phase == ThreadPhase::Live);
                cat_ok && thr_ok
            });
            saw && ready
        });
    }

    fn assert_route_and_texts(&mut self, thread_text: &str) {
        let expected = Route::Thread {
            environment_id: self.environment_id.clone(),
            thread_id: THREAD_ID.into(),
        };
        let route =
            composer::with_main_view(&mut self.visual, self.window, |v, _, _| v.route().clone());
        assert_eq!(route, expected);
        assert!(support::a11y_tree(&mut self.visual).contains(THREAD_TITLE));
        assert_eq!(
            composer::composer_text(&mut self.visual, self.window).as_deref(),
            Some(thread_text)
        );
    }

    fn assert_saved_texts(&self, id: &str, draft: &str, thread: &str) {
        let saved = FileStateStore::new(self.app_dir.path()).load_state();
        assert_eq!(
            saved.drafts.get(DRAFT_ID).map(|d| d.text.as_str()),
            Some(draft)
        );
        assert_eq!(
            saved
                .thread_texts
                .unsent_text(&ThreadTextKey::new(id, THREAD_ID)),
            Some(thread)
        );
    }

    fn assert_kept(&mut self, id: &str, draft: &str, thread: &str) {
        assert_eq!(self.bridge.view.state, ConnectionState::Connected);
        assert_eq!(self.bridge.view.identity.as_deref(), Some(id));
        self.assert_route_and_texts(thread);
        self.assert_saved_texts(id, draft, thread);
    }

    fn set_ready(&mut self, base: Option<&str>) {
        self.bridge.server_ready = base.is_some();
        match base {
            Some(url) => {
                self.bridge.seen.clear();
                self.bridge
                    .client()
                    .set_server_ready_at(url)
                    .expect("ready");
            }
            None => self
                .bridge
                .client()
                .set_server_not_ready()
                .expect("not ready"),
        }
    }
}

#[gpui::test]
fn a48_b156_server_restart_at_same_address_reconnects_and_keeps_rows_and_texts(
    cx: &mut TestAppContext,
) {
    let _guard = test_lock();
    let (home_a, _ws, port_a, secret, server1, mut h) =
        start_setup(cx, "a48", RESTART_DRAFT_TEXT, RESTART_THREAD_TEXT);
    let (id, base_a) = (h.environment_id.clone(), server1.base_url());
    h.set_ready(None);
    h.wait_pumped("reconnecting", |h| {
        h.bridge.view.state == ConnectionState::Reconnecting
    });
    h.assert_route_and_texts(RESTART_THREAD_TEXT);
    drop(server1);
    let server2 = RealServer::start(home_a.path(), port_a, &secret);
    h.set_ready(Some(&base_a));
    h.wait_reconnected(&id, true, "same-address reconnect");
    h.assert_kept(&id, RESTART_DRAFT_TEXT, RESTART_THREAD_TEXT);
    h.bridge.shutdown();
    drop(server2);
}

#[gpui::test]
fn a49_b157_e49_mismatch_changes_no_row_and_writes_no_saved_state(cx: &mut TestAppContext) {
    let _guard = test_lock();
    let home_b = composer::TempDir::new("a49-home-b");
    let (_home_a, _ws, port_a, secret, server1, mut h) =
        start_setup(cx, "a49", MISMATCH_DRAFT_TEXT, MISMATCH_THREAD_TEXT);
    let sidebar = SidebarState::new()
        .set_sidebar_open(true)
        .set_project_expanded(PROJECT_ID, true);
    FileStateStore::new(h.app_dir.path())
        .save_sidebar(&sidebar)
        .expect("save sidebar");
    let (id, base_a) = (h.environment_id.clone(), server1.base_url());
    let before = read_saved_bytes(h.app_dir.path());
    h.set_ready(None);
    h.wait_pumped("reconnecting", |h| {
        h.bridge.view.state == ConnectionState::Reconnecting
    });
    drop(server1);
    let server2 = RealServer::start(home_b.path(), port_a, &secret);
    h.set_ready(Some(&base_a));
    h.wait_pumped("mismatch failure", |h| {
        h.bridge.seen.iter().any(is_mismatch)
    });
    let found = h
        .bridge
        .seen
        .iter()
        .find(|u| is_mismatch(u))
        .expect("mismatch");
    assert_eq!(found.identity.as_deref(), Some(id.as_str()));
    let elapsed = h.started.elapsed();
    composer::with_main_view(&mut h.visual, h.window, |v, _, cx| v.poll_at(elapsed, cx));
    composer::settle_poll(&mut h.visual, h.window);
    support::draw(&mut h.visual);
    let tree = support::a11y_tree(&mut h.visual);
    assert!(tree.contains(LOCAL_ENVIRONMENT_MISMATCH_NOTE) && tree.contains(THREAD_TITLE));
    assert_eq!(
        composer::composer_text(&mut h.visual, h.window).as_deref(),
        Some(MISMATCH_THREAD_TEXT)
    );
    assert_eq!(read_saved_bytes(h.app_dir.path()), before);
    h.bridge.shutdown();
    drop(server2);
}

#[gpui::test]
fn a50_b160_b161_same_identity_at_new_address_keeps_open_view_and_draft(cx: &mut TestAppContext) {
    let _guard = test_lock();
    let (home_a, _ws, port_a, secret, server1, mut h) =
        start_setup(cx, "a50", NEW_PORT_DRAFT_TEXT, NEW_PORT_THREAD_TEXT);
    let id = h.environment_id.clone();
    drop(server1);
    let port_b = std::iter::repeat_with(free_port)
        .find(|&p| p != port_a)
        .expect("port_b");
    let server2 = RealServer::start(home_a.path(), port_b, &secret);
    h.bridge.seen.clear();
    h.bridge.server_ready = true;
    h.bridge
        .client()
        .set_server_address(&server2.base_url())
        .expect("set address");
    h.wait_reconnected(&id, true, "new-port reconnect");
    h.assert_kept(&id, NEW_PORT_DRAFT_TEXT, NEW_PORT_THREAD_TEXT);
    composer::with_main_view(&mut h.visual, h.window, |v, w, cx| {
        v.open_route(
            Route::Draft {
                draft_id: DRAFT_ID.into(),
            },
            w,
            cx,
        )
    });
    support::draw(&mut h.visual);
    assert_eq!(
        composer::composer_text(&mut h.visual, h.window).as_deref(),
        Some(NEW_PORT_DRAFT_TEXT)
    );
    h.bridge.shutdown();
    drop(server2);
}
