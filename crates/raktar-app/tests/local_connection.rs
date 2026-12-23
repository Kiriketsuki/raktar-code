use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::local_connection::{
    LOCAL_ENVIRONMENT_MISMATCH_NOTE, LocalConnectionView, StartupNotice,
};
use raktar_app::local_state::{Draft, LocalState, SavedThreadTexts, ThreadTextKey};
use raktar_app::saved_text::set_thread_text;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::supervision::{
    READINESS_TIMEOUT, RefusalKind, StartupFailureKind, SupervisionEffect,
};
use raktar_client::{ClientError, ConnectionState, ConnectionUpdate, FailureReason};

const TEST_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_INTERVAL: Duration = Duration::from_millis(20);
const IDENTITY_FILE: &str = "environment-identity";
const EXAMPLE_EXE_STEM: &str = "launcher_probe_server";

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
static SHELL_TEST_LOCK: Mutex<()> = Mutex::new(());

fn test_lock() -> MutexGuard<'static, ()> {
    SHELL_TEST_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-shell-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn update(
    state: ConnectionState,
    failure: Option<ClientError>,
    identity: Option<&str>,
) -> ConnectionUpdate {
    ConnectionUpdate {
        state,
        failure,
        retry_delay: None,
        identity: identity.map(str::to_string),
    }
}

fn draft() -> Draft {
    Draft {
        draft_id: "draft-1".to_string(),
        environment_id: "env-a".to_string(),
        project_id: "project-1".to_string(),
        created_at_ms: 1,
        text: "hello".to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
    }
}

fn shell_for(home: &TempHome) -> LocalConnectionShell {
    let launcher = LocalServerLauncher::with_binary(
        LauncherConfig::new(home.path.clone()),
        find_server_binary().expect("find server binary"),
    )
    .expect("create launcher");
    LocalConnectionShell::new(launcher)
}

fn helper_binary() -> PathBuf {
    let server = find_server_binary().expect("find real server binary");
    let profile = server.parent().expect("server profile folder");
    let helper = profile.join("examples").join(format!(
        "{EXAMPLE_EXE_STEM}{}",
        std::env::consts::EXE_SUFFIX
    ));
    assert!(
        helper.is_file(),
        "missing helper example binary at {}",
        helper.display()
    );
    helper
}

#[test]
fn b164_b165_initial_view_shows_connecting_before_the_first_report() {
    let view = LocalConnectionView::initial();
    assert_eq!(view.state, ConnectionState::Connecting);
    assert!(view.reason.is_none());
    assert!(view.identity.is_none());
    assert!(view.startup_notice.is_none());
    assert!(view.note().is_none());
}

#[test]
fn b162_e49_local_mismatch_note_comes_from_the_typed_reason() {
    let mismatch =
        ClientError::protocol_with(FailureReason::EnvironmentMismatch, "environment mismatch");
    let mut view = LocalConnectionView::initial().apply_update(update(
        ConnectionState::Connected,
        None,
        Some("env-a"),
    ));
    view.cache_mut("env-a")
        .cached_views
        .insert("thread-1".to_string(), "row".to_string());
    let failed = view.apply_update(update(
        ConnectionState::Failed,
        Some(mismatch),
        Some("env-a"),
    ));
    assert_eq!(failed.state, ConnectionState::Failed);
    assert_eq!(failed.reason, Some(FailureReason::EnvironmentMismatch));
    let note = failed.note().expect("mismatch note");
    assert_eq!(note, LOCAL_ENVIRONMENT_MISMATCH_NOTE);
    let lower = note.to_ascii_lowercase();
    assert!(lower.contains("another environment answers at the local address"));
    assert!(lower.contains("restart the app"));
    assert_eq!(
        failed
            .caches
            .get("env-a")
            .map(|cache| cache.cached_views.len()),
        Some(1)
    );
    let temporary = ClientError::transport(FailureReason::TimeLimit, "time limit");
    let reconnecting = failed.apply_update(update(
        ConnectionState::Reconnecting,
        Some(temporary),
        Some("env-a"),
    ));
    assert!(reconnecting.note().is_none());
}

#[test]
fn b161_same_identity_keeps_cache_and_another_identity_deletes_it() {
    let mut view = LocalConnectionView::initial().apply_update(update(
        ConnectionState::Connected,
        None,
        Some("env-a"),
    ));
    {
        let cache = view.cache_mut("env-a");
        cache
            .cached_views
            .insert("thread-1".to_string(), "row".to_string());
        cache
            .query_data
            .insert("catalog".to_string(), "data".to_string());
        cache.drafts.insert("draft-1".to_string(), draft());
        cache.thread_texts = set_thread_text(
            LocalState::default(),
            &ThreadTextKey::new("env-a", "thread-1"),
            "unsent",
        )
        .thread_texts;
    }
    let same =
        view.clone()
            .apply_update(update(ConnectionState::Reconnecting, None, Some("env-a")));
    assert_eq!(same.caches, view.caches);
    let changed = view.apply_update(update(ConnectionState::Connected, None, Some("env-b")));
    assert_eq!(changed.identity.as_deref(), Some("env-b"));
    assert!(!changed.caches.contains_key("env-a"));
    assert!(
        changed
            .caches
            .values()
            .all(|cache| cache.cached_views.is_empty()
                && cache.query_data.is_empty()
                && cache.drafts.is_empty()
                && cache.thread_texts == SavedThreadTexts::default())
    );
}

#[test]
fn e5_e7_e8_startup_notice_keeps_the_connection_state() {
    let base = LocalConnectionView::initial().apply_update(update(
        ConnectionState::Reconnecting,
        Some(ClientError::transport(
            FailureReason::TimeLimit,
            "time limit",
        )),
        Some("env-a"),
    ));
    let cases = [
        (
            SupervisionEffect::ReportStartupRefusal(RefusalKind::IncompatibleDatabase),
            StartupNotice::Refusal(RefusalKind::IncompatibleDatabase),
        ),
        (
            SupervisionEffect::ReportStartupFailure(StartupFailureKind::ReadinessTimeout),
            StartupNotice::Failure(StartupFailureKind::ReadinessTimeout),
        ),
        (
            SupervisionEffect::ReportStartupFailure(StartupFailureKind::RepeatedEarlyExit),
            StartupNotice::Failure(StartupFailureKind::RepeatedEarlyExit),
        ),
    ];
    for (effect, expected) in cases {
        let next = base.clone().apply_effects(&[effect]);
        assert_eq!(next.state, base.state);
        assert_eq!(next.reason, base.reason);
        assert_eq!(next.identity, base.identity);
        let notice = next.startup_notice.expect("startup notice");
        assert_eq!(notice, expected);
        assert!(!notice.message().is_empty());
    }
}

#[test]
fn a48_a52_shell_wires_local_loopback_address_and_identity() {
    let _guard = test_lock();
    let home = TempHome::new("connect");
    let mut shell = shell_for(&home);
    shell.start(Duration::ZERO).expect("start shell");
    let started = Instant::now();
    while shell.view().state != ConnectionState::Connected {
        shell.step(started.elapsed()).expect("step shell");
        assert!(
            started.elapsed() < TEST_TIMEOUT,
            "shell did not connect: {:?}",
            shell.view()
        );
        thread::sleep(POLL_INTERVAL);
    }
    let port = shell.launcher().selected_port().expect("selected port");
    let expected = format!("http://127.0.0.1:{port}");
    assert_eq!(shell.launcher().local_address(), Some(expected.as_str()));
    assert!(shell.launcher().readiness_report().is_some());
    assert!(
        shell
            .view()
            .identity
            .as_deref()
            .is_some_and(|identity| !identity.is_empty())
    );
    assert!(shell.view().note().is_none());
    shell.quit(started.elapsed()).expect("quit shell");
}

#[test]
fn a52_e8_shell_reports_startup_failure_and_keeps_connection_state() {
    let _guard = test_lock();
    let home = TempHome::new("early-exit");
    fs::create_dir(home.path.join(IDENTITY_FILE)).expect("block identity file");
    let mut shell = shell_for(&home);
    shell.start(Duration::ZERO).expect("start shell");
    let started = Instant::now();
    while shell.view().startup_notice
        != Some(StartupNotice::Failure(
            StartupFailureKind::RepeatedEarlyExit,
        ))
    {
        shell.step(started.elapsed()).expect("step shell");
        assert!(
            started.elapsed() < TEST_TIMEOUT,
            "no startup failure notice: {:?}",
            shell.view()
        );
        thread::sleep(POLL_INTERVAL);
    }
    assert_eq!(shell.view().state, ConnectionState::Connecting);
    assert!(shell.launcher().readiness_report().is_none());
    let notice = shell.view().startup_notice.expect("startup notice");
    assert_eq!(
        notice.message(),
        StartupFailureKind::RepeatedEarlyExit.message()
    );
    shell.quit(started.elapsed()).expect("quit shell");
}

#[test]
fn a52_b164_b165_held_readiness_contacts_no_address_and_keeps_connecting() {
    let _guard = test_lock();
    let home = TempHome::new("probe-no-readiness");
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind probe listener");
    listener
        .set_nonblocking(true)
        .expect("nonblocking listener");
    let port = listener.local_addr().expect("listener address").port();
    let mut config = LauncherConfig::new(home.path.clone());
    config.configured_port = Some(port);
    let launcher =
        LocalServerLauncher::with_binary(config, helper_binary()).expect("create launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    let started = Instant::now();
    for _ in 0..5 {
        shell.step(started.elapsed()).expect("step shell");
        thread::sleep(POLL_INTERVAL);
    }
    assert_eq!(shell.view().state, ConnectionState::Connecting);
    assert!(shell.launcher().readiness_report().is_none());
    assert!(
        listener.accept().is_err(),
        "the app contacted the server address before readiness"
    );
    shell
        .quit(started.elapsed() + POLL_INTERVAL)
        .expect("quit shell");
}

#[test]
fn e7_shell_reports_readiness_timeout_and_keeps_connecting() {
    let _guard = test_lock();
    let home = TempHome::new("probe-readiness-timeout");
    let launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(home.path.clone()), helper_binary())
            .expect("create launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    let effects = shell.step(READINESS_TIMEOUT).expect("step shell");
    assert!(effects.contains(&SupervisionEffect::ReportStartupFailure(
        StartupFailureKind::ReadinessTimeout
    )));
    assert_eq!(
        shell.view().startup_notice,
        Some(StartupNotice::Failure(StartupFailureKind::ReadinessTimeout))
    );
    assert_eq!(shell.view().state, ConnectionState::Connecting);
    shell
        .quit(READINESS_TIMEOUT + POLL_INTERVAL)
        .expect("quit shell");
}

#[test]
fn e5_e7_e8_readiness_clears_the_notice_and_b7_retry_waits_for_reconnecting_or_failed() {
    let notified =
        LocalConnectionView::initial().apply_effects(&[SupervisionEffect::ReportStartupFailure(
            StartupFailureKind::ReadinessTimeout,
        )]);
    assert!(notified.startup_notice.is_some());
    assert!(!notified.retry_available());
    let ready = notified.apply_readiness(true);
    assert!(ready.startup_notice.is_none());
    let reconnect = LocalConnectionView::initial().apply_update(update(
        ConnectionState::Reconnecting,
        Some(ClientError::transport(
            FailureReason::TimeLimit,
            "time limit",
        )),
        Some("env-a"),
    ));
    assert!(reconnect.retry_available());
    let failed = reconnect.clone().apply_update(update(
        ConnectionState::Failed,
        Some(ClientError::transport(FailureReason::NoAnswer, "no answer")),
        Some("env-a"),
    ));
    assert!(failed.retry_available());
    let connected = reconnect.apply_update(update(ConnectionState::Connected, None, Some("env-a")));
    assert!(!connected.retry_available());
}
