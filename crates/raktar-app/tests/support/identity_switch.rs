#![allow(dead_code)]
//! Real-server and real-stream-controller harness for identity change tests.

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

use raktar_app::local_connection::LocalConnectionView;
use raktar_app::local_state::Draft;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_runner::{ShellEvent, ShellSnapshot};
use raktar_app::startup_secret::{StartupSecret, current_window_number};
use raktar_app::stream_controller::{StreamAction, StreamController};
use raktar_client::{
    CatalogPhase, CatalogStreamEvent, ClientError, ConnectionClient, ConnectionConfig,
    ConnectionState, ConnectionUpdate, CreateProjectInput, CreateThreadInput, CreateThreadMessage,
    DeleteThreadInput, KeepAliveTiming, PermissionMode, Subscription, ThreadStreamEvent, WorkStyle,
};
use raktar_launch::{
    LaunchMessage, ServerReport, read_server_report, write_launch_message, write_stop_request,
};
use raktar_wire::StartupToken;

pub const WAIT_LIMIT: Duration = Duration::from_secs(60);
pub const STOP_WAIT_LIMIT: Duration = Duration::from_secs(5);
pub const POLL_STEP: Duration = Duration::from_millis(25);
const EXIT_POLL_STEP: Duration = Duration::from_millis(10);
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const PROJECT_ID: &str = "p1";
pub const PROJECT_TITLE: &str = "Harbor Notes";
pub const THREAD_ID: &str = "t1";
const PROVIDER_ID: &str = "local-acp";
const DEFAULT_MODEL: &str = "default";
const DRAFT_CREATED_AT_MS: i64 = 1;
const CLOCK_ERROR: &str = "the startup token clock is not valid";
const TOKEN_ERROR: &str = "the startup token could not be derived";

static TEST_LOCK: Mutex<()> = Mutex::new(());

pub fn lock_tests() -> MutexGuard<'static, ()> {
    TEST_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

pub fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind loopback");
    listener.local_addr().expect("local addr").port()
}

pub fn distinct_port(avoid: u16) -> u16 {
    std::iter::repeat_with(free_port)
        .find(|&port| port != avoid)
        .expect("distinct port")
}

pub struct RealServer {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    port: u16,
}

impl RealServer {
    pub fn start(home: &Path, port: u16, secret: &StartupSecret) -> Self {
        let mut command = Command::new(find_server_binary().expect("find server binary"));
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        let mut child = command.spawn().expect("spawn real server");
        let (mut stdin, stdout) = (
            child.stdin.take().expect("server stdin"),
            child.stdout.take().expect("server stdout"),
        );
        let window = current_window_number(SystemTime::now()).expect("startup window");
        let launch = LaunchMessage {
            home_path: std::path::absolute(home).expect("abs home"),
            bind_host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port,
            startup_secret: secret.as_str().into(),
            startup_token: secret.startup_token(window).expect("startup token"),
        };
        write_launch_message(&mut stdin, &launch).expect("write launch");
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some(report)) = read_server_report(&mut reader) {
                if tx.send(report).is_err() {
                    break;
                }
            }
        });
        wait_server_ready(&rx);
        Self {
            child: Some(child),
            stdin: Some(stdin),
            port,
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

impl Drop for RealServer {
    fn drop(&mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = write_stop_request(&mut stdin);
        }
        let Some(mut child) = self.child.take() else {
            return;
        };
        if !wait_child_exit(&mut child, STOP_WAIT_LIMIT) {
            let _ = child.kill();
            let _ = wait_child_exit(&mut child, STOP_WAIT_LIMIT);
        }
    }
}

fn wait_server_ready(reports: &Receiver<ServerReport>) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        match reports.recv_timeout(POLL_STEP) {
            Ok(ServerReport::Readiness(_)) => return,
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {
                assert!(Instant::now() < deadline, "server did not report ready");
            }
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

pub fn run_future<T>(future: impl Future<Output = T>, label: &str) -> T {
    let (mut fut, mut cx) = (pin!(future), Context::from_waker(Waker::noop()));
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        if let Poll::Ready(value) = fut.as_mut().poll(&mut cx) {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        thread::sleep(POLL_STEP);
    }
}

pub fn start_raw_client(
    base_url: &str,
    secret: StartupSecret,
) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    let source = Box::new(move || {
        let window = current_window_number(SystemTime::now())
            .map_err(|_| ClientError::input(CLOCK_ERROR))?;
        secret
            .startup_token(window)
            .map(StartupToken::new)
            .map_err(|_| ClientError::input(TOKEN_ERROR))
    });
    let config = ConnectionConfig {
        base_url: base_url.to_string(),
        startup_token_source: source,
        keep_alive: KeepAliveTiming::default(),
        expected_environment_identity: None,
    };
    let (client, updates) = ConnectionClient::start(config).expect("start client");
    client.set_server_ready_at(base_url).expect("mark ready");
    (client, updates)
}

pub fn wait_client_identity(updates: &Receiver<ConnectionUpdate>) -> String {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        match updates.recv_timeout(POLL_STEP) {
            Ok(update)
                if update.state == ConnectionState::Connected && update.identity.is_some() =>
            {
                return update.identity.expect("identity");
            }
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {
                assert!(Instant::now() < deadline, "client did not connect");
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => panic!("updates closed"),
        }
    }
}

pub fn seed_server_thread(
    base_url: &str,
    secret: StartupSecret,
    workspace: &Path,
    cmd_project: &str,
    cmd_thread: &str,
    title: &str,
    message: Option<(&str, &str)>,
) -> String {
    let (client, updates) = start_raw_client(base_url, secret);
    let identity = wait_client_identity(&updates);
    let project = CreateProjectInput {
        project_id: PROJECT_ID.to_string(),
        title: PROJECT_TITLE.to_string(),
        workspace_root: workspace.to_string_lossy().into_owned(),
        create_folder: true,
    };
    let thread = CreateThreadInput {
        thread_id: Some(THREAD_ID.to_string()),
        project_id: PROJECT_ID.to_string(),
        title: title.to_string(),
        provider_id: PROVIDER_ID.to_string(),
        model: DEFAULT_MODEL.to_string(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::NormalWork,
        first_message: message.map(|(id, text)| CreateThreadMessage {
            message_id: Some(id.to_string()),
            text: text.to_string(),
        }),
    };
    run_future(client.create_project(cmd_project, project), "project").expect("create project");
    run_future(client.create_thread(cmd_thread, thread), "thread").expect("create thread");
    client.shutdown().expect("shutdown helper client");
    identity
}

pub fn delete_thread_on_server(base_url: &str, secret: StartupSecret, cmd_id: &str) {
    let (client, updates) = start_raw_client(base_url, secret);
    let _ = wait_client_identity(&updates);
    let input = DeleteThreadInput {
        thread_id: THREAD_ID.to_string(),
    };
    run_future(client.delete_thread(cmd_id, input), "delete thread").expect("delete thread");
    client.shutdown().expect("shutdown delete client");
}

pub fn make_draft(draft_id: &str, env_id: &str, text: &str) -> Draft {
    Draft {
        draft_id: draft_id.to_string(),
        environment_id: env_id.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms: DRAFT_CREATED_AT_MS,
        text: text.to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn drain_sub<E>(slot: &mut Option<Subscription<E>>, is_term: fn(&E) -> bool, closed: E) -> Vec<E> {
    let (mut out, mut done) = (Vec::new(), false);
    if let Some(sub) = slot.as_mut() {
        let mut cx = Context::from_waker(Waker::noop());
        while let Poll::Ready(item) = pin!(sub.next()).as_mut().poll(&mut cx) {
            let Some(event) = item else {
                out.push(closed);
                done = true;
                break;
            };
            done = is_term(&event);
            out.push(event);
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

pub struct StreamBridge {
    client: Option<ConnectionClient>,
    updates: Receiver<ConnectionUpdate>,
    pub view: LocalConnectionView,
    last_conn: ConnectionState,
    pub streams: StreamController,
    cat_sub: Option<Subscription<CatalogStreamEvent>>,
    thr_sub: Option<Subscription<ThreadStreamEvent>>,
    cat_rev: Option<u64>,
    thr_rev: Option<u64>,
    seen_updates: Vec<ConnectionUpdate>,
}

impl StreamBridge {
    pub fn start(base_url: &str, secret: StartupSecret) -> Self {
        let (client, updates) = start_raw_client(base_url, secret);
        let mut bridge = Self {
            client: Some(client),
            updates,
            view: LocalConnectionView::initial(),
            last_conn: ConnectionState::Connecting,
            streams: StreamController::new(),
            cat_sub: None,
            thr_sub: None,
            cat_rev: None,
            thr_rev: None,
            seen_updates: Vec::new(),
        };
        let actions = bridge.streams.start(Instant::now());
        bridge.run_actions(actions);
        bridge
    }

    pub fn client(&self) -> &ConnectionClient {
        self.client.as_ref().expect("client running")
    }

    pub fn snapshot(&self) -> ShellSnapshot {
        ShellSnapshot {
            view: self.view.clone(),
            server_ready: true,
            readiness_seen: true,
        }
    }

    pub fn poll(&mut self, now: Instant) -> Vec<ShellEvent> {
        let mut events = Vec::new();
        while let Ok(update) = self.updates.try_recv() {
            self.seen_updates.push(update.clone());
            self.view = self.view.clone().apply_update(update);
            self.streams.set_identity(self.view.identity.as_deref());
            if let Some(client) = self.client.as_ref() {
                self.streams
                    .set_profile(client.profile_stamp_with_generation().1);
            }
            self.apply_conn(self.view.state, now);
            events.push(ShellEvent::Snapshot(self.snapshot()));
        }
        self.pump_streams(now);
        let actions = self.streams.tick(now);
        self.run_actions(actions);
        self.collect_events(events)
    }

    fn pump_streams(&mut self, now: Instant) {
        let cat_events = drain_sub(
            &mut self.cat_sub,
            |e| {
                matches!(
                    e,
                    CatalogStreamEvent::Error(_)
                        | CatalogStreamEvent::Closed
                        | CatalogStreamEvent::Failed(_)
                )
            },
            CatalogStreamEvent::Closed,
        );
        for event in cat_events {
            let actions = self.streams.catalog_event(event, now);
            self.run_actions(actions);
        }
        let thr_events = drain_sub(
            &mut self.thr_sub,
            |e| {
                matches!(
                    e,
                    ThreadStreamEvent::Error(_)
                        | ThreadStreamEvent::Closed
                        | ThreadStreamEvent::Failed(_)
                )
            },
            ThreadStreamEvent::Closed,
        );
        for event in thr_events {
            let actions = self.streams.thread_event(event, now);
            self.run_actions(actions);
        }
    }

    fn apply_conn(&mut self, state: ConnectionState, now: Instant) {
        let previous = self.last_conn;
        if previous == state {
            return;
        }
        self.last_conn = state;
        let actions =
            if previous == ConnectionState::Connected && state != ConnectionState::Connected {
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
                StreamAction::SubscribeCatalog(cursor) => self.open_catalog(cursor),
                StreamAction::ReloadCatalog => self.open_catalog(None),
                StreamAction::CloseCatalog => close_sub(&mut self.cat_sub),
                StreamAction::SubscribeThread {
                    thread_id,
                    cursor,
                    stream_text,
                } => self.open_thread(&thread_id, cursor, stream_text),
                StreamAction::UnsubscribeThread => close_sub(&mut self.thr_sub),
            }
        }
    }

    fn open_catalog(&mut self, cursor: Option<u64>) {
        close_sub(&mut self.cat_sub);
        if let Some(client) = self.client.as_ref() {
            match client.subscribe_catalog(cursor) {
                Ok(sub) => self.cat_sub = Some(sub),
                Err(_) => {
                    let actions = self
                        .streams
                        .catalog_event(CatalogStreamEvent::Closed, Instant::now());
                    self.run_actions(actions);
                }
            }
        }
    }

    fn open_thread(&mut self, thread_id: &str, cursor: Option<u64>, stream_text: bool) {
        close_sub(&mut self.thr_sub);
        if let Some(client) = self.client.as_ref() {
            match client.subscribe_thread(thread_id, cursor, stream_text) {
                Ok(sub) => self.thr_sub = Some(sub),
                Err(_) => {
                    let actions = self
                        .streams
                        .thread_event(ThreadStreamEvent::Closed, Instant::now());
                    self.run_actions(actions);
                }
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

    pub fn resync_events(&self) -> Vec<ShellEvent> {
        let mut events = vec![
            ShellEvent::Snapshot(self.snapshot()),
            ShellEvent::Catalog {
                environment_id: self.streams.identity().map(str::to_string),
                data: self.streams.catalog_data(),
            },
        ];
        if let Some(thread) = self.streams.thread_data() {
            events.push(ShellEvent::Thread(Some(thread)));
        }
        events
    }

    pub fn open_stream_thread(&mut self, thread_id: &str) -> Vec<ShellEvent> {
        let actions = self
            .streams
            .route_changed(Some(thread_id.to_string()), Instant::now());
        self.run_actions(actions);
        self.collect_events(Vec::new())
    }

    pub fn wait_connected_live(&mut self, expected_identity: &str) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while !(self.view.state == ConnectionState::Connected
            && self.view.identity.as_deref() == Some(expected_identity)
            && self.streams.catalog_data().phase == CatalogPhase::Live)
        {
            let _ = self.poll(Instant::now());
            assert!(Instant::now() < deadline, "bridge did not reach live state");
            thread::sleep(POLL_STEP);
        }
    }

    pub fn switch_to(&mut self, base_url: &str, expected_identity: &str) -> Vec<ShellEvent> {
        self.seen_updates.clear();
        self.client()
            .set_server_address(base_url)
            .expect("set server address");
        let deadline = Instant::now() + WAIT_LIMIT;
        let mut all = Vec::new();
        loop {
            all.extend(self.poll(Instant::now()));
            let saw_connected = self.seen_updates.iter().any(|update| {
                update.state == ConnectionState::Connected
                    && update.identity.as_deref() == Some(expected_identity)
            });
            let live_catalog = self.streams.catalog_data().phase == CatalogPhase::Live
                && self.streams.catalog_data().thread(THREAD_ID).is_some();
            if saw_connected && live_catalog {
                return all;
            }
            assert!(Instant::now() < deadline, "did not connect to new server");
            thread::sleep(POLL_STEP);
        }
    }

    pub fn shutdown(mut self) {
        close_sub(&mut self.cat_sub);
        close_sub(&mut self.thr_sub);
        if let Some(client) = self.client.take() {
            client.shutdown().expect("shutdown bridge client");
        }
    }
}

impl Drop for StreamBridge {
    fn drop(&mut self) {
        close_sub(&mut self.cat_sub);
        close_sub(&mut self.thr_sub);
        if let Some(client) = self.client.take() {
            let _ = client.shutdown();
        }
    }
}
