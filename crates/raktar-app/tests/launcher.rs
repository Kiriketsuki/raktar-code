use std::fs;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::launcher::{LauncherConfig, LauncherError, LocalServerLauncher, MigrationReport};
use raktar_app::port_scan::DEFAULT_PORT;
use raktar_app::server_binary::find_server_binary;
use raktar_app::supervision::{
    READINESS_TIMEOUT, RefusalKind, STOP_WAIT_TIMEOUT, StartupFailureKind, SupervisionEffect,
    SupervisionState,
};
use raktar_launch::HomeFolderError;

const TEST_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_INTERVAL: Duration = Duration::from_millis(20);
const OWNER_RECORD_FILE: &str = "owner-runtime.json";
const IDENTITY_FILE: &str = "environment-identity";
const STATE_DB_FILE: &str = "state.db";
const EXAMPLE_EXE_STEM: &str = "launcher_probe_server";
const WORKING_FOLDER_FILE: &str = "probe-working-folder.txt";
#[cfg(windows)]
const HOME_FOLDER_VAR: &str = "USERPROFILE";
#[cfg(not(windows))]
const HOME_FOLDER_VAR: &str = "HOME";

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
static LAUNCHER_TEST_LOCK: Mutex<()> = Mutex::new(());

fn test_lock() -> MutexGuard<'static, ()> {
    LAUNCHER_TEST_LOCK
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
            "raktar-app-launcher-{name}-{}-{id}",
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

struct CurrentDir {
    original: PathBuf,
}

impl CurrentDir {
    fn change_to(path: &Path) -> Self {
        let original = std::env::current_dir().expect("read current folder");
        std::env::set_current_dir(path).expect("change current folder");
        Self { original }
    }
}

impl Drop for CurrentDir {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.original);
    }
}

#[cfg(windows)]
fn person_home_folder() -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").expect("USERPROFILE"))
}

#[cfg(not(windows))]
fn person_home_folder() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").expect("HOME"))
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

fn launcher(home: &TempHome, binary: PathBuf) -> LocalServerLauncher {
    LocalServerLauncher::with_binary(LauncherConfig::new(home.path.clone()), binary)
        .expect("create launcher")
}

fn collect_until<F>(
    launcher: &mut LocalServerLauncher,
    started: Instant,
    label: &str,
    mut done: F,
) -> Vec<SupervisionEffect>
where
    F: FnMut(&LocalServerLauncher) -> bool,
{
    let mut effects = Vec::new();
    loop {
        let step_effects = launcher.step(started.elapsed()).expect("launcher step");
        effects.extend(step_effects);
        if done(launcher) {
            return effects;
        }
        assert!(
            started.elapsed() < TEST_TIMEOUT,
            "timed out waiting for {label}; state {:?}",
            launcher.state()
        );
        thread::sleep(POLL_INTERVAL);
    }
}

fn wait_for_running(launcher: &mut LocalServerLauncher, started: Instant) {
    collect_until(launcher, started, "running", |item| {
        matches!(item.state(), SupervisionState::Running)
    });
}

fn wait_for_refused(
    launcher: &mut LocalServerLauncher,
    started: Instant,
) -> Vec<SupervisionEffect> {
    collect_until(launcher, started, "refused", |item| {
        matches!(item.state(), SupervisionState::Refused { .. })
    })
}

fn start_running(launcher: &mut LocalServerLauncher) -> Instant {
    let started = Instant::now();
    launcher.start(Duration::ZERO).expect("start launcher");
    wait_for_running(launcher, started);
    started
}

#[test]
fn a28_server_starts_in_home_folder_of_the_person() {
    let _guard = test_lock();
    let state_home = TempHome::new("a28-probe-working-folder");
    let other_folder = TempHome::new("a28-current-folder");
    let _cwd = CurrentDir::change_to(&other_folder.path);
    let mut item = launcher(&state_home, helper_binary());
    let started = start_running(&mut item);
    let recorded = fs::read_to_string(state_home.path.join(WORKING_FOLDER_FILE))
        .expect("probe working folder record");
    let seen = PathBuf::from(recorded.trim());
    let expected = person_home_folder();
    assert_eq!(
        fs::canonicalize(&seen).expect("canonical seen folder"),
        fs::canonicalize(&expected).expect("canonical home folder")
    );
    assert_ne!(
        fs::canonicalize(&seen).expect("canonical seen folder"),
        fs::canonicalize(&other_folder.path).expect("canonical other folder")
    );
    item.quit(started.elapsed()).expect("quit");
}

#[test]
fn f1_relative_state_home_resolves_against_app_folder() {
    let _guard = test_lock();
    let app_folder = TempHome::new("f1-relative-state-home");
    let expected_state = app_folder.path.join("state-home");
    fs::create_dir(&expected_state).expect("create expected state home");
    let _cwd = CurrentDir::change_to(&app_folder.path);
    let config = LauncherConfig::new(PathBuf::from("state-home"));
    let mut item =
        LocalServerLauncher::with_binary(config, find_server_binary().expect("real server"))
            .expect("create launcher");
    let started = start_running(&mut item);
    assert!(matches!(item.state(), SupervisionState::Running));
    assert!(expected_state.join(OWNER_RECORD_FILE).is_file());
    item.quit(started.elapsed()).expect("quit");
}

#[test]
fn f1_relative_binary_path_resolves_against_app_folder() {
    let _guard = test_lock();
    let state_home = TempHome::new("f1-relative-binary-state");
    let app_folder = TempHome::new("f1-relative-binary-folder");
    let server_binary = find_server_binary().expect("real server");
    let file_name = server_binary.file_name().expect("server binary name");
    let bin_folder = app_folder.path.join("bin");
    fs::create_dir(&bin_folder).expect("create bin folder");
    fs::copy(&server_binary, bin_folder.join(file_name)).expect("copy server binary");
    let _cwd = CurrentDir::change_to(&app_folder.path);
    let relative_binary = Path::new("bin").join(file_name);
    let config = LauncherConfig::new(state_home.path.clone());
    let mut item =
        LocalServerLauncher::with_binary(config, relative_binary).expect("create launcher");
    let started = start_running(&mut item);
    assert!(matches!(item.state(), SupervisionState::Running));
    assert!(state_home.path.join(OWNER_RECORD_FILE).is_file());
    item.quit(started.elapsed()).expect("quit");
}

#[test]
fn f2_missing_home_folder_path_returns_not_folder_error() {
    let _guard = test_lock();
    let state_home = TempHome::new("f2-missing-home-folder");
    let missing_home = state_home.path.join("missing-home");
    let config = LauncherConfig::new(state_home.path.clone());
    let env = |name: &str| (name == HOME_FOLDER_VAR).then(|| missing_home.clone().into_os_string());
    let error = match LocalServerLauncher::with_binary_and_env(config, helper_binary(), env) {
        Ok(_) => panic!("missing home folder path must fail"),
        Err(error) => error,
    };
    assert_eq!(error, LauncherError::HomeFolder(HomeFolderError::NotFolder));
    assert_eq!(error.tag(), "home-folder-not-a-folder");
}

#[test]
fn b48_missing_home_folder_returns_error_and_starts_no_server() {
    let _guard = test_lock();
    let state_home = TempHome::new("b48-probe-working-folder");
    let config = LauncherConfig::new(state_home.path.clone());
    let error = match LocalServerLauncher::with_binary_and_env(config, helper_binary(), |_| None) {
        Ok(_) => panic!("missing home folder must fail"),
        Err(error) => error,
    };
    assert_eq!(
        error,
        LauncherError::HomeFolder(HomeFolderError::Unavailable)
    );
    assert_eq!(error.tag(), "home-folder-unavailable");
    let entries: Vec<_> = fs::read_dir(&state_home.path)
        .expect("read state home")
        .collect();
    assert!(entries.is_empty());
}

#[test]
fn a11_occupied_default_port_scans_upward_and_binds_loopback() {
    let _guard = test_lock();
    let home = TempHome::new("a11");
    let occupied = TcpListener::bind(("127.0.0.1", DEFAULT_PORT)).ok();
    let mut item = launcher(&home, find_server_binary().expect("real server"));
    let started = start_running(&mut item);
    let port = item.selected_port().expect("selected port");
    assert_ne!(port, DEFAULT_PORT);
    assert!(port > DEFAULT_PORT);
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(2))
        .expect("connect to chosen loopback port");
    drop(stream);
    assert!(home.path.join(OWNER_RECORD_FILE).is_file());
    item.quit(started.elapsed()).expect("quit");
    assert_eq!(item.state(), &SupervisionState::Idle);
    assert!(!home.path.join(OWNER_RECORD_FILE).exists());
    drop(occupied);
}

#[test]
fn a14_real_server_readiness_report_moves_shell_to_running() {
    let _guard = test_lock();
    let home = TempHome::new("a14-ready");
    let mut item = launcher(&home, find_server_binary().expect("real server"));
    let started = start_running(&mut item);
    assert_eq!(item.protocol_version(), Some(1));
    assert!(matches!(item.state(), SupervisionState::Running));
    let port = item.selected_port().expect("selected port");
    let expected_address = format!("http://127.0.0.1:{port}");
    assert_eq!(item.local_address(), Some(expected_address.as_str()));
    item.quit(started.elapsed()).expect("quit");
    assert_eq!(item.state(), &SupervisionState::Idle);
}

#[test]
fn b164_local_address_uses_loopback_host_for_another_bind_host() {
    let _guard = test_lock();
    let home = TempHome::new("bind-host-local-address");
    let mut config = LauncherConfig::new(home.path.clone());
    config.bind_host = "::1".parse().expect("address");
    let mut item = LocalServerLauncher::with_binary(config, helper_binary()).expect("launcher");
    let started = start_running(&mut item);
    let port = item.selected_port().expect("selected port");
    let expected = format!("http://127.0.0.1:{port}");
    assert_eq!(item.local_address(), Some(expected.as_str()));
    item.quit(started.elapsed()).expect("quit");
}

#[test]
fn a14_missing_readiness_reports_timeout_and_keeps_waiting() {
    let _guard = test_lock();
    let home = TempHome::new("a14-probe-no-readiness");
    let mut item = launcher(&home, helper_binary());
    item.start(Duration::ZERO).expect("start launcher");
    let effects = item.step(Duration::from_millis(100)).expect("step");
    assert!(effects.is_empty());
    assert!(matches!(item.state(), SupervisionState::Launching { .. }));
    let timed_out = item.step(READINESS_TIMEOUT).expect("timeout step");
    assert_eq!(
        timed_out,
        vec![SupervisionEffect::ReportStartupFailure(
            StartupFailureKind::ReadinessTimeout
        )]
    );
    assert!(matches!(item.state(), SupervisionState::Launching { .. }));
    let later = item
        .step(READINESS_TIMEOUT + Duration::from_secs(1))
        .expect("later step");
    assert!(later.is_empty());
    item.quit(READINESS_TIMEOUT + Duration::from_secs(2))
        .expect("quit");
    assert_eq!(item.state(), &SupervisionState::Idle);
}

#[test]
fn b27_migration_progress_extends_readiness_wait_from_probe_server() {
    let _guard = test_lock();
    let home = TempHome::new("b27-probe-progress");
    let mut item = launcher(&home, helper_binary());
    item.start(Duration::ZERO).expect("start helper");
    let progress_now = Duration::from_secs(10);
    let expected_deadline = READINESS_TIMEOUT + progress_now;
    let started = Instant::now();
    loop {
        let effects = item.step(progress_now).expect("step");
        assert!(!effects.iter().any(|effect| {
            *effect == SupervisionEffect::ReportStartupFailure(StartupFailureKind::ReadinessTimeout)
        }));
        if let SupervisionState::Launching {
            readiness_deadline, ..
        } = item.state()
            && *readiness_deadline == expected_deadline
        {
            break;
        }
        assert!(
            started.elapsed() < TEST_TIMEOUT,
            "timed out waiting for progress report; state {:?}",
            item.state()
        );
        thread::sleep(POLL_INTERVAL);
    }
    let at_original_limit = item.step(READINESS_TIMEOUT).expect("original limit");
    assert!(at_original_limit.is_empty());
    assert!(matches!(item.state(), SupervisionState::Launching { .. }));
    let timed_out = item.step(expected_deadline).expect("extended deadline");
    assert_eq!(
        timed_out,
        vec![SupervisionEffect::ReportStartupFailure(
            StartupFailureKind::ReadinessTimeout
        )]
    );
    item.quit(expected_deadline).expect("quit");
    assert_eq!(item.state(), &SupervisionState::Idle);
}

#[test]
fn a15_early_exits_backoff_three_times_and_report_failure() {
    let _guard = test_lock();
    let home = TempHome::new("a15");
    fs::create_dir(home.path.join(IDENTITY_FILE)).expect("block identity");
    let mut item = launcher(&home, find_server_binary().expect("real server"));
    let started = Instant::now();
    let mut launches = 1_u32;
    item.start(Duration::ZERO).expect("start launcher");
    let mut effects = Vec::new();
    loop {
        let step_effects = item.step(started.elapsed()).expect("step");
        launches += step_effects
            .iter()
            .filter(|effect| **effect == SupervisionEffect::LaunchServer)
            .count() as u32;
        effects.extend(step_effects);
        if effects.iter().any(|effect| {
            *effect
                == SupervisionEffect::ReportStartupFailure(StartupFailureKind::RepeatedEarlyExit)
        }) {
            break;
        }
        assert!(
            started.elapsed() < TEST_TIMEOUT,
            "timed out waiting for failure report; state {:?}",
            item.state()
        );
        thread::sleep(POLL_INTERVAL);
    }
    assert_eq!(launches, 3);
    assert!(matches!(
        item.state(),
        SupervisionState::RestartWaiting { delay, .. } if *delay == Duration::from_secs(2)
    ));
    let reports = effects
        .iter()
        .filter(|effect| {
            **effect
                == SupervisionEffect::ReportStartupFailure(StartupFailureKind::RepeatedEarlyExit)
        })
        .count();
    assert_eq!(reports, 1);
    let retry_now = started.elapsed() + Duration::from_secs(2);
    let retried = item.step(retry_now).expect("retry step");
    assert!(retried.contains(&SupervisionEffect::LaunchServer));
    item.quit(retry_now + POLL_INTERVAL).expect("quit");
    assert_eq!(item.state(), &SupervisionState::Idle);
}

#[test]
fn a16_owned_state_home_refuses_and_keeps_the_owner_running() {
    let _guard = test_lock();
    let home = TempHome::new("a16-owned");
    let real = find_server_binary().expect("real server");
    let mut owner = launcher(&home, real.clone());
    let owner_started = start_running(&mut owner);
    let owner_port = owner.selected_port().expect("owner port");
    let mut second = launcher(&home, real);
    let second_started = Instant::now();
    second.start(Duration::ZERO).expect("start second launcher");
    let effects = wait_for_refused(&mut second, second_started);
    assert_eq!(
        second.state(),
        &SupervisionState::Refused {
            kind: RefusalKind::OwnedStateHome
        }
    );
    assert_eq!(
        effects,
        vec![SupervisionEffect::ReportStartupRefusal(
            RefusalKind::OwnedStateHome
        )]
    );
    let later = second.step(Duration::from_secs(120)).expect("refused tick");
    assert!(later.is_empty());
    assert!(matches!(
        second.state(),
        SupervisionState::Refused {
            kind: RefusalKind::OwnedStateHome
        }
    ));
    second.quit(Duration::from_secs(121)).expect("quit refused");
    assert_eq!(second.state(), &SupervisionState::Idle);
    assert!(matches!(owner.state(), SupervisionState::Running));
    let address = SocketAddr::from(([127, 0, 0, 1], owner_port));
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(2))
        .expect("owner still serves its port");
    drop(stream);
    owner
        .quit(owner_started.elapsed() + POLL_INTERVAL)
        .expect("quit owner");
}

#[test]
fn a16_incompatible_database_refuses_and_stops_restarts() {
    let _guard = test_lock();
    let home = TempHome::new("a16-incompatible");
    let versions = raktar_store::test_support::newer_schema_history();
    raktar_store::test_support::write_schema_history(&home.path.join(STATE_DB_FILE), &versions)
        .expect("write incompatible database");
    let mut item = launcher(&home, find_server_binary().expect("real server"));
    let started = Instant::now();
    item.start(Duration::ZERO).expect("start launcher");
    let effects = wait_for_refused(&mut item, started);
    assert_eq!(
        item.state(),
        &SupervisionState::Refused {
            kind: RefusalKind::IncompatibleDatabase
        }
    );
    assert_eq!(
        effects,
        vec![SupervisionEffect::ReportStartupRefusal(
            RefusalKind::IncompatibleDatabase
        )]
    );
    let later = item.step(Duration::from_secs(120)).expect("refused tick");
    assert!(later.is_empty());
    item.quit(Duration::from_secs(121)).expect("quit refused");
    assert_eq!(item.state(), &SupervisionState::Idle);
}

#[test]
fn a17_quit_stops_a_running_server_with_the_stop_line() {
    let _guard = test_lock();
    let home = TempHome::new("a17-stop");
    let mut item = launcher(&home, find_server_binary().expect("real server"));
    let started = start_running(&mut item);
    assert!(home.path.join(OWNER_RECORD_FILE).is_file());
    let quit_started = Instant::now();
    let effects = item.quit(started.elapsed()).expect("quit");
    let quit_elapsed = quit_started.elapsed();
    assert!(effects.contains(&SupervisionEffect::StopServer {
        timeout: STOP_WAIT_TIMEOUT,
    }));
    assert_eq!(item.state(), &SupervisionState::Idle);
    assert!(quit_elapsed < STOP_WAIT_TIMEOUT);
    assert!(!home.path.join(OWNER_RECORD_FILE).exists());
}

#[test]
fn a17_quit_kills_a_server_that_ignores_stop_after_five_seconds() {
    let _guard = test_lock();
    let home = TempHome::new("a17-probe-ignore-stop");
    let mut item = launcher(&home, helper_binary());
    let started = start_running(&mut item);
    let quit_started = Instant::now();
    item.quit(started.elapsed()).expect("quit ignoring server");
    let quit_elapsed = quit_started.elapsed();
    assert_eq!(item.state(), &SupervisionState::Idle);
    assert!(quit_elapsed >= STOP_WAIT_TIMEOUT);
    assert!(quit_elapsed < STOP_WAIT_TIMEOUT + STOP_WAIT_TIMEOUT);
}

#[test]
fn config_rejects_a_non_loopback_bind_host() {
    let _guard = test_lock();
    let home = TempHome::new("bind-host");
    let mut config = LauncherConfig::new(home.path.clone());
    config.bind_host = "0.0.0.0".parse().expect("address");
    let error = match LocalServerLauncher::with_binary(
        config,
        find_server_binary().expect("real server"),
    ) {
        Err(error) => error,
        Ok(_) => panic!("non-loopback host must fail"),
    };
    assert!(matches!(error, LauncherError::NonLoopbackBindHost));
}

#[test]
fn launcher_rejects_start_twice() {
    let _guard = test_lock();
    let home = TempHome::new("start-twice");
    let mut item = launcher(&home, find_server_binary().expect("real server"));
    let started = start_running(&mut item);
    let error = item.start(Duration::ZERO).expect_err("second start");
    assert!(matches!(error, LauncherError::InvalidState));
    item.quit(started.elapsed()).expect("quit");
}

#[test]
fn b27_launcher_carries_migration_report_step_content() {
    let _guard = test_lock();
    let home = TempHome::new("b27-probe-progress");
    let mut item = launcher(&home, helper_binary());
    let started = Instant::now();
    item.start(Duration::ZERO).expect("start probe");
    let mut reports = Vec::new();
    while reports.len() < 3 {
        item.step(started.elapsed()).expect("step probe");
        reports.extend(item.take_migration_reports());
        assert!(
            started.elapsed() < TEST_TIMEOUT,
            "timed out waiting for migration reports: {reports:?}"
        );
        thread::sleep(POLL_INTERVAL);
    }
    assert_eq!(
        reports,
        vec![
            MigrationReport::Start,
            MigrationReport::Step {
                step_number: 1,
                step_count: 1,
                long_step: false,
            },
            MigrationReport::Finish,
        ]
    );
    item.quit(started.elapsed()).expect("quit probe");
}
