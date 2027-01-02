//! Group A gap screen integration tests for task 477 (A1, A2, A4).

mod support;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::approval_texts::{APPROVAL_CONNECTION_NOT_READY_REASON, answer_error_text};
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::home_view::HOME_ADD_CONTROL_ID;
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{AppRuntime, install_quit_observer, open_main_window};
use raktar_app::providers_texts as ptexts;
use raktar_app::route_view::{CatalogData, Route};
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::storage::FileStateStore;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{
    CatalogPhase, CheckRequestInput, ClientError, ConnectionState, ConnectionUpdate,
    CreateProjectInput, CreateThreadInput, FailureReason, LocalAgentSettingsUpdate,
    MessageDelivery, PermissionMode, SendMessageInput, WorkStyle,
};
use serde_json::{Map, Value, json};
use support::composer::{TempDir, connected_snapshot, reconnecting_snapshot, with_main_view};

const DRAW_PASSES: usize = 3;
const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const AGENT_EXE_STEM: &str = "two_approval_agent";
const AGENT_LOG_FILE: &str = "agent.log";
const PROVIDER_ID: &str = "local-acp";
const PROJECT_ID: &str = "project-a19-real";
const THREAD_ID: &str = "thread-a19-real";
const FIRST_MSG_ID: &str = "msg-a19-start";
const FIRST_MSG_TEXT: &str = "start";
const FIRST_TURN_DONE: &str = "First turn ended.";
const ENV_NAME: &str = "Local";
const PROBLEM_TEXT: &str = "The server rejected the stored settings, so default settings apply.";
const PROV_HIDDEN: [&str; 5] = [
    "providers-settings-reset-banner",
    "providers-settings-reset-button",
    "providers-enabled",
    "providers-check",
    "providers-add-variable",
];
const BANNED_ROLES: [&str; 5] = ["TextInput", "MenuItem", "ComboBox", "ListBox", "Tab"];
const CHROME_BTNS: [&str; 6] = [
    "window-minimize",
    "window-maximize",
    "window-close",
    "sidebar-toggle",
    "sidebar-settings",
    HOME_ADD_CONTROL_ID,
];

macro_rules! sh_ok {
    ($sh:expr, $evs:expr, $c:expr, $v:ident, $m:ident, $arg:expr) => {{
        let (id, val) = ($c.to_string(), $arg);
        $sh.with(|h| h.for_identity(h.live_connection().1).$m(id, val)).expect($c);
        wait_event($sh, $evs, |e| matches!(e, ShellEvent::$v { command_id, result } if command_id == $c && result.is_ok()))
    }};
}

#[derive(Clone)]
struct SharedShell(Arc<Mutex<Option<ShellHandle>>>);
impl SharedShell {
    fn new(handle: ShellHandle) -> Self {
        Self(Arc::new(Mutex::new(Some(handle))))
    }
    fn with<R>(&self, f: impl FnOnce(&ShellHandle) -> R) -> R {
        f(self.0.lock().expect("lock").as_ref().expect("live"))
    }
    fn shutdown(&self) {
        if let Some(h) = self.0.lock().expect("lock").take() {
            h.shutdown().expect("shutdown shell");
        }
    }
}
impl ApprovalAnswerPort for SharedShell {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.with(|h| {
            h.for_identity(h.live_connection().1)
                .start_approval_answer(call.command_id, call.input)
                .map_err(|e| e.message().to_string())
        })
    }
}

struct ShellGuard(SharedShell);
impl Drop for ShellGuard {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

struct RealA19Harness {
    _guard: ShellGuard,
    _home: TempDir,
    shell: SharedShell,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    started: Instant,
    environment_id: String,
    connected_snapshot: ShellEvent,
    latest_projection: Option<Value>,
}

fn draw(v: &mut VisualTestContext) {
    (0..DRAW_PASSES).for_each(|_| support::draw(v));
}
fn visible(v: &mut VisualTestContext, sel: &str) {
    let b = support::bounds_of(v, sel).unwrap_or_else(|| panic!("missing {sel}"));
    assert!(b.size.width.as_f32() > 0.0 && b.size.height.as_f32() > 0.0);
}
fn click(v: &mut VisualTestContext, sel: &str) {
    let b = support::bounds_of(v, sel).unwrap_or_else(|| panic!("missing {sel}"));
    v.simulate_click(b.center(), Modifiers::none());
    draw(v);
}
fn deliver(v: &mut VisualTestContext, w: AnyWindowHandle, ev: ShellEvent, now: Duration) {
    with_main_view(v, w, |m, _, cx| {
        m.apply_shell_event(ev, now, cx);
        m.poll_at(now, cx);
    });
    draw(v);
}

fn reconnecting_snapshot_for(environment_id: &str) -> ShellEvent {
    let fail = ClientError::transport(FailureReason::ConnectionBreak, "connection break");
    let update = ConnectionUpdate {
        state: ConnectionState::Reconnecting,
        failure: Some(fail),
        retry_delay: None,
        address_generation: 0,
        identity: Some(environment_id.to_string()),
    };
    ShellEvent::Snapshot(ShellSnapshot {
        view: raktar_app::local_connection::LocalConnectionView::initial().apply_update(update),
        server_ready: true,
        readiness_seen: true,
    })
}

fn agent_binary() -> PathBuf {
    let server = raktar_app::server_binary::find_server_binary().expect("find server binary");
    let exe = format!("{AGENT_EXE_STEM}{}", std::env::consts::EXE_SUFFIX);
    let helper = server.parent().expect("profile").join("examples").join(exe);
    assert!(helper.is_file(), "missing example at {}", helper.display());
    helper
}

fn wait_event(
    shell: &SharedShell,
    buf: &mut Vec<ShellEvent>,
    mut done: impl FnMut(&ShellEvent) -> bool,
) -> ShellEvent {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        shell.with(|h| buf.extend(h.drain_events()));
        if let Some(ev) = buf.iter().find(|e| done(e)) {
            return ev.clone();
        }
        assert!(Instant::now() < deadline, "real server event timed out");
        thread::sleep(POLL_STEP);
    }
}

fn configure_agent(sh: &SharedShell, evs: &mut Vec<ShellEvent>, log: &Path) -> String {
    let up = LocalAgentSettingsUpdate {
        enabled: true,
        display_name: Some("Two approval agent".into()),
        executable: agent_binary().to_string_lossy().into_owned(),
        arguments: vec!["--log".into(), log.to_string_lossy().into_owned()],
        environment_variables: Vec::new(),
    };
    sh_ok!(
        sh,
        evs,
        "s",
        LocalAgentSettingsUpdate,
        start_local_agent_settings_update,
        up
    );
    let ck = CheckRequestInput {
        provider_id: Some(PROVIDER_ID.into()),
    };
    let ShellEvent::CheckRequest { result: Ok(r), .. } =
        sh_ok!(sh, evs, "c", CheckRequest, request_check, ck)
    else {
        unreachable!("check reply");
    };
    r.provider_records
        .iter()
        .find(|x| x.provider_id == PROVIDER_ID)
        .and_then(|x| x.models.first())
        .map(|m| m.id.clone())
        .unwrap_or_else(|| "default".into())
}

fn create_project_and_thread(
    sh: &SharedShell,
    evs: &mut Vec<ShellEvent>,
    ws: &Path,
    model: String,
) {
    let proj = CreateProjectInput {
        project_id: PROJECT_ID.into(),
        title: "Project".into(),
        workspace_root: ws.to_string_lossy().into_owned(),
        create_folder: true,
    };
    sh_ok!(sh, evs, "p", ProjectCreate, start_project_create, proj);
    let thread = CreateThreadInput {
        thread_id: Some(THREAD_ID.into()),
        project_id: PROJECT_ID.into(),
        title: "Approval thread".into(),
        provider_id: PROVIDER_ID.into(),
        model,
        permission_mode: PermissionMode::AskFirst,
        work_style: WorkStyle::NormalWork,
        first_message: None,
    };
    sh_ok!(sh, evs, "t", CreateThread, start_create_thread, thread);
    sh.with(|h| {
        h.for_identity(h.live_connection().1)
            .set_thread(Some(THREAD_ID.into()))
    })
    .expect("sub");
}

fn open_app(
    cx: &mut TestAppContext,
    dir: &Path,
    t0: Instant,
) -> (AnyWindowHandle, VisualTestContext) {
    cx.update(|a| {
        a.set_global(raktar_app::preferences::DevicePreferences::defaults());
        a.set_global(raktar_app::theme::Theme::light());
        let p = initial_placement(None, None, None, &[]);
        let store = Some(FileStateStore::new(dir));
        a.set_global(AppRuntime::new(None, PlacementTracker::new(p), store, t0));
        install_quit_observer(a);
        open_main_window(a);
    });
    cx.run_until_parked();
    let w = cx.windows()[0];
    let mut v = VisualTestContext::from_window(w, cx);
    support::activate(&mut v);
    (w, v)
}

fn two_pending_ids(proj: &Value) -> Option<(String, String)> {
    let pending = proj.get("pending_requests")?.as_array()?;
    let items = proj.get("items")?.as_array()?;
    let req = |d: &str| {
        items.iter().find_map(|i| {
            let b = i.get("body")?;
            let ok =
                i.get("type")?.as_str()? == "approval_request" && b.get("detail")?.as_str()? == d;
            ok.then(|| b.get("request_id")?.as_str().map(str::to_string))?
        })
    };
    let (f, s) = (pending.len() == 2).then(|| (req("echo first"), req("echo second")))?;
    let (f, s) = (f?, s?);
    let has = |id: &str| pending.iter().any(|e| e["request_id"].as_str() == Some(id));
    (has(&f) && has(&s)).then_some((f, s))
}

fn start_real_a19(cx: &mut TestAppContext) -> (RealA19Harness, String, String) {
    let home = TempDir::new("a19-real");
    let binary = raktar_app::server_binary::find_server_binary().expect("find server");
    let cfg = LauncherConfig::new(home.path().to_path_buf());
    let launcher = LocalServerLauncher::with_binary(cfg, binary).expect("launcher");
    let mut local_shell = raktar_app::shell_connection::LocalConnectionShell::new(launcher);
    local_shell.start(Duration::ZERO).expect("start shell");
    let shell = SharedShell::new(ShellHandle::spawn(local_shell, Instant::now()).expect("spawn"));
    let _guard = ShellGuard(shell.clone());
    let mut evs = Vec::new();
    let connected = wait_event(
        &shell,
        &mut evs,
        |e| matches!(e, ShellEvent::Snapshot(s) if s.view.state == ConnectionState::Connected),
    );
    let ShellEvent::Snapshot(ref snap) = connected else {
        unreachable!()
    };
    let environment_id = snap.view.identity.clone().expect("environment id");
    let model = configure_agent(&shell, &mut evs, &home.path().join(AGENT_LOG_FILE));
    create_project_and_thread(&shell, &mut evs, &home.path().join("workspace"), model);
    let started = Instant::now();
    let (window, visual) = open_app(cx, home.path(), started);
    let connected_snapshot = connected;
    let latest_projection = None;
    let mut h = RealA19Harness {
        _guard,
        _home: home,
        shell,
        window,
        visual,
        started,
        environment_id,
        connected_snapshot,
        latest_projection,
    };
    h.open_thread(evs);
    let (first_id, second_id) = h.send_start_and_wait_cards();
    (h, first_id, second_id)
}

impl RealA19Harness {
    fn feed(&mut self, events: Vec<ShellEvent>) {
        let now = self.started.elapsed();
        for ev in &events {
            if let ShellEvent::Thread(Some(d)) = ev
                && d.thread_id == THREAD_ID
                && let Some(c) = d.content()
            {
                self.latest_projection = Some(c.clone());
            }
        }
        with_main_view(&mut self.visual, self.window, |v, _, cx| {
            for e in events {
                v.apply_shell_event(e, now, cx);
            }
            v.poll_at(now, cx);
        });
        draw(&mut self.visual);
    }

    fn open_thread(&mut self, initial_events: Vec<ShellEvent>) {
        let port = Box::new(self.shell.clone());
        let route = Route::Thread {
            environment_id: self.environment_id.clone(),
            thread_id: THREAD_ID.into(),
        };
        let (thread_evs, other_evs): (Vec<_>, Vec<_>) = initial_events
            .into_iter()
            .partition(|e| matches!(e, ShellEvent::Thread(_)));
        with_main_view(&mut self.visual, self.window, |v, win, cx| {
            v.welcome_start_without_agent(cx);
            v.set_timeline_answer_port(port, cx);
            v.open_route(route, win, cx);
        });
        self.feed(other_evs);
        self.feed(thread_evs);
    }

    fn wait_pumped(&mut self, label: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            let evs = self.shell.with(ShellHandle::drain_events);
            self.feed(evs);
            if done(self) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {label}");
            thread::sleep(POLL_STEP);
        }
    }

    fn send_start_and_wait_cards(&mut self) -> (String, String) {
        let msg = SendMessageInput {
            thread_id: THREAD_ID.into(),
            message_id: FIRST_MSG_ID.into(),
            text: FIRST_MSG_TEXT.into(),
            delivery: MessageDelivery::Automatic,
        };
        let cmd = "cmd-start".to_string();
        self.shell
            .with(|h| {
                h.for_identity(h.live_connection().1)
                    .start_send_message(cmd, msg)
            })
            .expect("send start");
        let mut pair = None;
        self.wait_pumped("two pending approval cards", |h| {
            let Some((f, s)) = h.latest_projection.as_ref().and_then(two_pending_ids) else {
                return false;
            };
            let fk = format!("timeline-approval-approve-{f}");
            let sk = format!("timeline-approval-approve-{s}");
            let ok = support::bounds_of(&mut h.visual, &fk).is_some()
                && support::bounds_of(&mut h.visual, &sk).is_some();
            if ok {
                pair = Some((f, s));
            }
            ok
        });
        pair.expect("two pending request ids")
    }
}

// Answer a question. Approve after reconnect and finish the turn on screen. 12 A19.
#[gpui::test]
fn spec12_a19_approve_after_reconnect_completes_turn_on_screen(cx: &mut TestAppContext) {
    let (mut h, f, s) = start_real_a19(cx);
    let sel = |p: &str, id: &str| format!("timeline-approval-{p}-{id}");
    let (af, as_) = (sel("approve", &f), sel("approve", &s));
    let (df, ds, ef) = (sel("decline", &f), sel("decline", &s), sel("error", &f));
    let log = h._home.path().join(AGENT_LOG_FILE);
    let read_log = || std::fs::read_to_string(&log).unwrap_or_default();
    deliver(
        &mut h.visual,
        h.window,
        reconnecting_snapshot_for(&h.environment_id),
        h.started.elapsed(),
    );
    click(&mut h.visual, &af);
    visible(&mut h.visual, &ef);
    let err = answer_error_text(APPROVAL_CONNECTION_NOT_READY_REASON);
    assert!(support::a11y_tree(&mut h.visual).contains(&err));
    visible(&mut h.visual, &af);
    assert!(!read_log().contains("answer:1001:"));
    deliver(
        &mut h.visual,
        h.window,
        h.connected_snapshot.clone(),
        h.started.elapsed(),
    );
    click(&mut h.visual, &af);
    assert!(support::bounds_of(&mut h.visual, &ef).is_none());
    h.wait_pumped("first approval reply on screen", |h| {
        support::bounds_of(&mut h.visual, &af).is_none()
            && read_log().contains("answer:1001:allow-once")
    });
    visible(&mut h.visual, &as_);
    click(&mut h.visual, &as_);
    h.wait_pumped("real turn completion", |h| {
        support::bounds_of(&mut h.visual, &as_).is_none()
            && support::a11y_tree(&mut h.visual).contains(FIRST_TURN_DONE)
    });
    for k in [&af, &as_, &df, &ds, &ef] {
        assert!(
            support::bounds_of(&mut h.visual, k).is_none(),
            "{k} visible"
        );
    }
    assert!(read_log().contains("answer:1002:allow-once"));
    assert!(support::a11y_tree(&mut h.visual).contains(FIRST_TURN_DONE));
}

fn rejected_env() -> raktar_app::environment_data::EnvironmentViewData {
    let ss = json!({"display_name":"","problem":{"kind":raktar_wire::SETTINGS_FILE_REJECTED,"message":PROBLEM_TEXT}});
    let agent = LocalAgentSettings {
        provider_id: raktar_app::providers_form_model::DEFAULT_PROVIDER_ID.into(),
        enabled: true,
        display_name: Some("Agent".into()),
        executable: "/bin/agent".into(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    };
    raktar_app::environment_data::EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({"display_name": ENV_NAME})),
        server_settings: Arc::new(ss),
        provider_records: Arc::new(json!([])),
        keyboard_bindings: Arc::new(raktar_app::environment_bindings::KeyboardBindings::default()),
        local_agent_settings: Arc::new(vec![agent]),
        startup_report: Arc::new(None),
    }))
}

// Set up the agent. Disconnected rejected providers page shows only the connection note. 15 A70, B212.
#[gpui::test]
fn spec15_a70_b212_disconnected_rejected_providers_shows_only_connection_note(
    cx: &mut TestAppContext,
) {
    let dir = TempDir::new("a70-b212-rejected");
    let (w, mut v) = open_app(cx, dir.path(), Instant::now());
    let page = Some(raktar_app::settings_model::SettingsPageId::Providers);
    with_main_view(&mut v, w, |m, win, cx| {
        m.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        m.apply_catalog_data(CatalogData::default(), cx);
        m.welcome_start_without_agent(cx);
        m.apply_environment_data(rejected_env(), cx);
        m.apply_shell_event(reconnecting_snapshot(), Duration::ZERO, cx);
        m.open_settings(page, win, cx);
        m.poll_at(Duration::ZERO, cx);
    });
    draw(&mut v);
    let (note, down) = (
        ptexts::not_connected_note(ENV_NAME),
        support::a11y_tree(&mut v),
    );
    assert!(down.contains(&note));
    for s in PROV_HIDDEN {
        assert!(v.debug_bounds(s).is_none(), "{s} online");
    }
    let labels = [
        ptexts::DISPLAY_NAME_LABEL,
        ptexts::EXECUTABLE_LABEL,
        ptexts::RECORD_HEADING,
    ];
    for t in labels {
        assert!(!down.contains(t), "form text {t:?} offline");
    }
    deliver(&mut v, w, connected_snapshot(), Duration::ZERO);
    with_main_view(&mut v, w, |m, _, cx| {
        m.apply_environment_data(rejected_env(), cx);
        m.poll_at(Duration::ZERO, cx);
    });
    draw(&mut v);
    assert!(!support::a11y_tree(&mut v).contains(&note));
    for s in &PROV_HIDDEN[..3] {
        visible(&mut v, s);
    }
}

fn aria<'a>(n: &'a Value, k: &str) -> Option<&'a str> {
    n.get("aria")?.get(k)?.as_str()
}
fn subtree(nodes: &Map<String, Value>, root: &str) -> HashSet<String> {
    let (mut seen, mut st) = (HashSet::new(), vec![root.to_string()]);
    while let Some(id) = st.pop() {
        if seen.insert(id.clone())
            && let Some(ch) = nodes.get(&id).and_then(|n| n["children"].as_array())
        {
            st.extend(ch.iter().filter_map(Value::as_str).map(str::to_string));
        }
    }
    seen
}
fn has_text(val: &Value, needle: &str) -> bool {
    match val {
        Value::String(s) => s.contains(needle),
        Value::Array(xs) => xs.iter().any(|x| has_text(x, needle)),
        Value::Object(m) => m.values().any(|x| has_text(x, needle)),
        _ => false,
    }
}

fn assert_home_tree(v: &mut VisualTestContext) {
    let root: Value = serde_json::from_str(&support::a11y_tree(v)).expect("parse a11y json");
    let nodes = root["nodes"].as_object().expect("nodes map");
    let (mut saw_add, mut allowed_nt) = (false, HashSet::new());
    for (nid, n) in nodes {
        let role = aria(n, "role");
        assert!(role.is_none_or(|r| !BANNED_ROLES.contains(&r)));
        if role != Some("Button") {
            continue;
        }
        let id = n["element_id"]
            .as_str()
            .map(support::normalize_element_id)
            .unwrap_or("");
        if id == HOME_ADD_CONTROL_ID {
            saw_add = true;
            assert_eq!(aria(n, "label"), Some(raktar_app::texts::ADD_PROJECT_LABEL));
        } else if id == raktar_app::thread_list_view::SIDEBAR_NEW_THREAD_ID {
            let desc = aria(n, "description").unwrap_or("");
            assert!(desc.contains(raktar_app::shared_texts::DISABLED_DESCRIPTION));
            allowed_nt.extend(subtree(nodes, nid));
        } else {
            assert!(CHROME_BTNS.contains(&id), "extra button {id:?}");
        }
    }
    assert!(saw_add, "missing home-add-project");
    for (nid, n) in nodes {
        assert!(!has_text(n, "Send"), "Send in {nid}");
        let nt = raktar_app::texts::DRAFT_NEW_THREAD_TEXT;
        assert!(
            allowed_nt.contains(nid) || !has_text(n, nt),
            "New thread in {nid}"
        );
    }
}

// Start the app. Empty home shows only add project and no thread action. 08 A23, B44.
#[gpui::test]
fn spec08_a23_b44_empty_home_shows_only_add_project_and_no_thread_actions(cx: &mut TestAppContext) {
    let dir = TempDir::new("a23-b44-empty-home");
    let (w, mut v) = open_app(cx, dir.path(), Instant::now());
    let empty = CatalogData {
        phase: CatalogPhase::Live,
        ..Default::default()
    };
    with_main_view(&mut v, w, |m, _, cx| {
        m.welcome_start_without_agent(cx);
        m.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        m.apply_catalog_data(empty, cx);
        m.poll_at(Duration::ZERO, cx);
    });
    draw(&mut v);
    let route = with_main_view(&mut v, w, |m, _, _| m.route_view().route().clone());
    assert_eq!(route, Route::Home);
    visible(&mut v, HOME_ADD_CONTROL_ID);
    let gone = [
        raktar_app::draft_view::DRAFT_VIEW_ID,
        raktar_app::draft_view::DRAFT_COMPOSER_ID,
        raktar_app::home_view::HOME_RETRY_CONTROL_ID,
        "composer-send",
    ];
    gone.iter()
        .for_each(|s| assert!(v.debug_bounds(s).is_none(), "{s} visible"));
    assert_home_tree(&mut v);
}
