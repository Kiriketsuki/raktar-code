use std::cell::Cell;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use super::{
    DEFAULT_MACHINE_NAME, EXTERNAL_QUERY_TIMEOUT, HOST_NAME_QUERY_TIMEOUT, MachineNameLookup,
    MachinePlatform, QueryOutcome, WslInfo, collect_query_stdout, detect_wsl,
    parse_machine_info_pretty_hostname, resolve_machine_name, run_command_with_timeout, stop_child,
    wait_with_budget,
};

const FIVE_SECONDS: Duration = Duration::from_secs(5);
const SIX_SECONDS: Duration = Duration::from_secs(6);
const TEN_SECONDS: Duration = Duration::from_secs(10);
const TWO_SECONDS: Duration = Duration::from_secs(2);
const STEP_ONE_SECOND: Duration = Duration::from_secs(1);
const SHORT_READER_TIMEOUT: Duration = Duration::from_millis(20);
const SHORT_COMMAND_TIMEOUT: Duration = Duration::from_millis(80);
const SLOW_COMMAND_BOUND: Duration = Duration::from_secs(5);

#[cfg(windows)]
const TEST_CREATE_NO_WINDOW: u32 = 0x0800_0000;

struct FakeLookup {
    platform: MachinePlatform,
    macos_computer: QueryOutcome,
    macos_delay: Duration,
    machine_info: Option<String>,
    hostnamectl: QueryOutcome,
    hostnamectl_delay: Duration,
    system_host: QueryOutcome,
    system_host_delay: Duration,
    wsl: WslInfo,
    start_folder: Option<PathBuf>,
    hostnamectl_calls: AtomicUsize,
    clock: Mutex<Duration>,
    recorded_timeouts: Mutex<Vec<Duration>>,
}

impl FakeLookup {
    fn new(platform: MachinePlatform) -> Self {
        Self {
            platform,
            macos_computer: QueryOutcome::Empty,
            macos_delay: Duration::ZERO,
            machine_info: None,
            hostnamectl: QueryOutcome::Empty,
            hostnamectl_delay: Duration::ZERO,
            system_host: QueryOutcome::Empty,
            system_host_delay: Duration::ZERO,
            wsl: WslInfo::NotWsl,
            start_folder: None,
            hostnamectl_calls: AtomicUsize::new(0),
            clock: Mutex::new(Duration::ZERO),
            recorded_timeouts: Mutex::new(Vec::new()),
        }
    }

    fn elapsed(&self) -> Duration {
        *self.clock.lock().expect("clock lock")
    }

    fn advance(&self, step: Duration) {
        let mut guard = self.clock.lock().expect("clock lock");
        *guard += step;
    }

    fn record_timeout(&self, timeout: Duration) {
        self.recorded_timeouts
            .lock()
            .expect("timeout lock")
            .push(timeout);
    }

    fn recorded_timeouts(&self) -> Vec<Duration> {
        self.recorded_timeouts.lock().expect("timeout lock").clone()
    }

    fn run_timed(
        &self,
        delay: Duration,
        timeout: Duration,
        outcome: &QueryOutcome,
    ) -> QueryOutcome {
        self.record_timeout(timeout);
        if timeout.is_zero() {
            return QueryOutcome::TimedOut;
        }
        self.advance(delay.min(timeout));
        if delay > timeout {
            return QueryOutcome::TimedOut;
        }
        outcome.clone()
    }
}

impl MachineNameLookup for FakeLookup {
    fn platform(&self) -> MachinePlatform {
        self.platform
    }

    fn macos_computer_name(&self, timeout: Duration) -> QueryOutcome {
        self.run_timed(self.macos_delay, timeout, &self.macos_computer)
    }

    fn linux_machine_info(&self) -> Option<String> {
        self.machine_info.clone()
    }

    fn linux_hostnamectl_pretty(&self, timeout: Duration) -> QueryOutcome {
        self.hostnamectl_calls.fetch_add(1, Ordering::SeqCst);
        self.run_timed(self.hostnamectl_delay, timeout, &self.hostnamectl)
    }

    fn system_host_name(&self, timeout: Duration) -> QueryOutcome {
        self.run_timed(self.system_host_delay, timeout, &self.system_host)
    }

    fn wsl_info(&self) -> WslInfo {
        self.wsl.clone()
    }

    fn start_folder(&self) -> Option<PathBuf> {
        self.start_folder.clone()
    }
}

#[cfg(windows)]
fn slow_command() -> (&'static str, &'static [&'static str]) {
    ("ping", &["-n", "30", "127.0.0.1"])
}

#[cfg(not(windows))]
fn slow_command() -> (&'static str, &'static [&'static str]) {
    ("sleep", &["30"])
}

#[test]
fn b49_fake_lookup_times_out_on_zero_limit() {
    let mut lookup = FakeLookup::new(MachinePlatform::MacOs);
    lookup.system_host = QueryOutcome::Value("instant-host".to_string());

    assert_eq!(
        lookup.system_host_name(Duration::ZERO),
        QueryOutcome::TimedOut
    );
    assert_eq!(lookup.elapsed(), Duration::ZERO);
}

#[test]
fn b49_macos_uses_computer_name() {
    let mut lookup = FakeLookup::new(MachinePlatform::MacOs);
    lookup.macos_computer = QueryOutcome::Value("  Studio Mac  \n".to_string());
    lookup.system_host = QueryOutcome::Value("studio.local".to_string());

    assert_eq!(resolve_machine_name(&lookup), "Studio Mac");
    assert_eq!(lookup.recorded_timeouts(), vec![EXTERNAL_QUERY_TIMEOUT]);
}

#[test]
fn b49_macos_falls_back_to_system_host_name_when_computer_name_missing() {
    let mut lookup = FakeLookup::new(MachinePlatform::MacOs);
    lookup.macos_computer = QueryOutcome::Failed;
    lookup.system_host = QueryOutcome::Value("studio-host".to_string());

    assert_eq!(resolve_machine_name(&lookup), "studio-host");
    assert_eq!(
        lookup.recorded_timeouts(),
        vec![EXTERNAL_QUERY_TIMEOUT, HOST_NAME_QUERY_TIMEOUT]
    );
}

#[test]
fn b49_macos_slow_computer_name_query_hits_five_second_limit_and_uses_host_name() {
    let mut lookup = FakeLookup::new(MachinePlatform::MacOs);
    lookup.macos_computer = QueryOutcome::Value("Late Mac".to_string());
    lookup.macos_delay = SIX_SECONDS;
    lookup.system_host = QueryOutcome::Value("mac-fallback".to_string());
    lookup.system_host_delay = STEP_ONE_SECOND;

    assert_eq!(resolve_machine_name(&lookup), "mac-fallback");
    assert_eq!(lookup.elapsed(), SIX_SECONDS);
    assert_eq!(
        lookup.recorded_timeouts(),
        vec![EXTERNAL_QUERY_TIMEOUT, HOST_NAME_QUERY_TIMEOUT]
    );
}

#[test]
fn b49_macos_slow_computer_name_and_slow_host_name_falls_back_to_start_folder() {
    let mut lookup = FakeLookup::new(MachinePlatform::MacOs);
    lookup.macos_computer = QueryOutcome::Value("Late Mac".to_string());
    lookup.macos_delay = SIX_SECONDS;
    lookup.system_host = QueryOutcome::Value("Late Host".to_string());
    lookup.system_host_delay = SIX_SECONDS;
    lookup.start_folder = Some(PathBuf::from("workspaces").join("fallback-mac"));

    assert_eq!(resolve_machine_name(&lookup), "fallback-mac");
    assert_eq!(lookup.elapsed(), TEN_SECONDS);
    assert_eq!(
        lookup.recorded_timeouts(),
        vec![EXTERNAL_QUERY_TIMEOUT, HOST_NAME_QUERY_TIMEOUT]
    );
}

#[test]
fn b49_linux_uses_pretty_host_name_from_machine_info_without_calling_hostnamectl() {
    let mut lookup = FakeLookup::new(MachinePlatform::Linux);
    lookup.machine_info = Some(
        "# Machine details\nICON_NAME=computer-laptop\nPRETTY_HOSTNAME=\"Work Linux Box\"\n"
            .to_string(),
    );
    lookup.hostnamectl = QueryOutcome::Value("From Hostnamectl".to_string());
    lookup.system_host = QueryOutcome::Value("linux-host".to_string());

    assert_eq!(resolve_machine_name(&lookup), "Work Linux Box");
    assert_eq!(lookup.hostnamectl_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn b49_linux_parses_quoted_and_escaped_machine_info_values() {
    assert_eq!(
        parse_machine_info_pretty_hostname("PRETTY_HOSTNAME=\"Lab \\\"Alpha\\\" \\\\ 1\"\n"),
        Some("Lab \"Alpha\" \\ 1".to_string())
    );
    assert_eq!(
        parse_machine_info_pretty_hostname("PRETTY_HOSTNAME='Single \\\\ Literal'\n"),
        Some("Single \\\\ Literal".to_string())
    );
    assert_eq!(
        parse_machine_info_pretty_hostname("PRETTY_HOSTNAME=My\\ Desk\\ Box\n"),
        Some("My Desk Box".to_string())
    );
    assert_eq!(
        parse_machine_info_pretty_hostname("PRETTY_HOSTNAME=First\nPRETTY_HOSTNAME=\"  \"\n"),
        None
    );
    assert_eq!(
        parse_machine_info_pretty_hostname("# PRETTY_HOSTNAME=Ignored\nCHASSIS=desktop\n"),
        None
    );
}

#[test]
fn b49_linux_uses_hostnamectl_when_machine_info_has_no_pretty_name() {
    let mut lookup = FakeLookup::new(MachinePlatform::Linux);
    lookup.machine_info = Some("CHASSIS=laptop\n".to_string());
    lookup.hostnamectl = QueryOutcome::Value("Field Laptop\n".to_string());
    lookup.system_host = QueryOutcome::Value("field-host".to_string());

    assert_eq!(resolve_machine_name(&lookup), "Field Laptop");
    assert_eq!(lookup.hostnamectl_calls.load(Ordering::SeqCst), 1);
    assert_eq!(lookup.recorded_timeouts(), vec![EXTERNAL_QUERY_TIMEOUT]);
}

#[test]
fn b49_linux_slow_hostnamectl_query_hits_five_second_limit_and_uses_host_name() {
    let mut lookup = FakeLookup::new(MachinePlatform::Linux);
    lookup.hostnamectl = QueryOutcome::Value("Too Late".to_string());
    lookup.hostnamectl_delay = SIX_SECONDS;
    lookup.system_host = QueryOutcome::Value("linux-fallback".to_string());
    lookup.system_host_delay = STEP_ONE_SECOND;

    assert_eq!(resolve_machine_name(&lookup), "linux-fallback");
    assert_eq!(lookup.hostnamectl_calls.load(Ordering::SeqCst), 1);
    assert_eq!(lookup.elapsed(), SIX_SECONDS);
    assert_eq!(
        lookup.recorded_timeouts(),
        vec![EXTERNAL_QUERY_TIMEOUT, HOST_NAME_QUERY_TIMEOUT]
    );
}

#[test]
fn b49_linux_slow_hostnamectl_and_slow_host_name_falls_back_to_start_folder() {
    let mut lookup = FakeLookup::new(MachinePlatform::Linux);
    lookup.hostnamectl = QueryOutcome::Value("Too Late".to_string());
    lookup.hostnamectl_delay = SIX_SECONDS;
    lookup.system_host = QueryOutcome::Value("Late Linux Host".to_string());
    lookup.system_host_delay = SIX_SECONDS;
    lookup.start_folder = Some(PathBuf::from("workspaces").join("fallback-linux"));

    assert_eq!(resolve_machine_name(&lookup), "fallback-linux");
    assert_eq!(lookup.elapsed(), TEN_SECONDS);
    assert_eq!(
        lookup.recorded_timeouts(),
        vec![EXTERNAL_QUERY_TIMEOUT, HOST_NAME_QUERY_TIMEOUT]
    );
}

#[test]
fn b49_linux_falls_back_to_system_host_name_when_pretty_lookups_return_no_name() {
    let mut lookup = FakeLookup::new(MachinePlatform::Linux);
    lookup.hostnamectl = QueryOutcome::Empty;
    lookup.system_host = QueryOutcome::Value("dev-node".to_string());

    assert_eq!(resolve_machine_name(&lookup), "dev-node");
}

#[test]
fn b49_windows_uses_system_host_name() {
    let mut lookup = FakeLookup::new(MachinePlatform::Windows);
    lookup.macos_computer = QueryOutcome::Value("Unused Mac".to_string());
    lookup.machine_info = Some("PRETTY_HOSTNAME=Unused Linux\n".to_string());
    lookup.system_host = QueryOutcome::Value("WORKSTATION-01".to_string());

    assert_eq!(resolve_machine_name(&lookup), "WORKSTATION-01");
}

#[test]
fn b49_other_platform_uses_system_host_name() {
    let mut lookup = FakeLookup::new(MachinePlatform::Other);
    lookup.system_host = QueryOutcome::Value("bsd-box".to_string());

    assert_eq!(resolve_machine_name(&lookup), "bsd-box");
}

#[test]
fn b49_wsl_with_distribution_name_adds_marked_host_name() {
    let mut lookup = FakeLookup::new(MachinePlatform::Linux);
    lookup.system_host = QueryOutcome::Value("WORKSTATION".to_string());
    lookup.wsl = WslInfo::Wsl {
        distribution: Some("Ubuntu-24.04".to_string()),
    };

    assert_eq!(
        resolve_machine_name(&lookup),
        "WORKSTATION (WSL: Ubuntu-24.04)"
    );
}

#[test]
fn b49_wsl_without_distribution_name_adds_plain_wsl_mark() {
    let mut lookup = FakeLookup::new(MachinePlatform::Linux);
    lookup.system_host = QueryOutcome::Value("WORKSTATION".to_string());
    lookup.wsl = WslInfo::Wsl { distribution: None };

    assert_eq!(resolve_machine_name(&lookup), "WORKSTATION (WSL)");
}

#[test]
fn b49_wsl_blank_distribution_name_uses_plain_wsl_mark() {
    let mut lookup = FakeLookup::new(MachinePlatform::Linux);
    lookup.system_host = QueryOutcome::Value("WORKSTATION".to_string());
    lookup.wsl = WslInfo::Wsl {
        distribution: Some("   ".to_string()),
    };

    assert_eq!(resolve_machine_name(&lookup), "WORKSTATION (WSL)");
}

#[test]
fn b49_wsl_leaves_mark_off_linux_pretty_host_name() {
    let mut machine_info_lookup = FakeLookup::new(MachinePlatform::Linux);
    machine_info_lookup.machine_info = Some("PRETTY_HOSTNAME=\"Work Linux Box\"\n".to_string());
    machine_info_lookup.system_host = QueryOutcome::Value("WORKSTATION".to_string());
    machine_info_lookup.wsl = WslInfo::Wsl {
        distribution: Some("Ubuntu".to_string()),
    };
    assert_eq!(resolve_machine_name(&machine_info_lookup), "Work Linux Box");

    let mut no_distro_lookup = FakeLookup::new(MachinePlatform::Linux);
    no_distro_lookup.machine_info = Some("PRETTY_HOSTNAME=\"Work Linux Box\"\n".to_string());
    no_distro_lookup.system_host = QueryOutcome::Value("WORKSTATION".to_string());
    no_distro_lookup.wsl = WslInfo::Wsl { distribution: None };
    assert_eq!(resolve_machine_name(&no_distro_lookup), "Work Linux Box");

    let mut hostnamectl_lookup = FakeLookup::new(MachinePlatform::Linux);
    hostnamectl_lookup.hostnamectl = QueryOutcome::Value("Field Laptop\n".to_string());
    hostnamectl_lookup.system_host = QueryOutcome::Value("WORKSTATION".to_string());
    hostnamectl_lookup.wsl = WslInfo::Wsl {
        distribution: Some("Ubuntu".to_string()),
    };
    assert_eq!(resolve_machine_name(&hostnamectl_lookup), "Field Laptop");
}

#[test]
fn b49_wsl_detection_checks_distro_env_interop_env_and_proc_version() {
    assert_eq!(
        detect_wsl(Some("  Debian  "), None, None),
        WslInfo::Wsl {
            distribution: Some("Debian".to_string())
        }
    );
    assert_eq!(
        detect_wsl(Some(""), None, None),
        WslInfo::Wsl { distribution: None }
    );
    assert_eq!(
        detect_wsl(None, Some("/run/WSL/42_interop"), None),
        WslInfo::Wsl { distribution: None }
    );
    assert_eq!(
        detect_wsl(
            None,
            None,
            Some("Linux version 5.15.153.1-microsoft-standard-WSL2")
        ),
        WslInfo::Wsl { distribution: None }
    );
    assert_eq!(
        detect_wsl(None, None, Some("Linux version 6.8.0-generic")),
        WslInfo::NotWsl
    );
}

#[test]
fn b49_falls_back_to_start_folder_name_when_no_host_name_exists() {
    let mut lookup = FakeLookup::new(MachinePlatform::Linux);
    lookup.wsl = WslInfo::Wsl {
        distribution: Some("Ubuntu".to_string()),
    };
    lookup.start_folder = Some(PathBuf::from("workspaces").join("alpha-project"));

    assert_eq!(resolve_machine_name(&lookup), "alpha-project");
}

#[test]
fn b49_falls_back_to_fixed_name_when_no_folder_name_exists() {
    let missing_folder = FakeLookup::new(MachinePlatform::Windows);
    assert_eq!(resolve_machine_name(&missing_folder), DEFAULT_MACHINE_NAME);

    let mut root_folder = FakeLookup::new(MachinePlatform::Linux);
    root_folder.start_folder = Some(PathBuf::from("/"));
    assert_eq!(resolve_machine_name(&root_folder), DEFAULT_MACHINE_NAME);

    let mut empty_folder = FakeLookup::new(MachinePlatform::MacOs);
    empty_folder.start_folder = Some(PathBuf::from(""));
    assert_eq!(resolve_machine_name(&empty_folder), DEFAULT_MACHINE_NAME);

    let mut blank_folder = FakeLookup::new(MachinePlatform::Windows);
    blank_folder.start_folder = Some(PathBuf::from("   "));
    assert_eq!(resolve_machine_name(&blank_folder), DEFAULT_MACHINE_NAME);
}

#[test]
fn b49_wait_with_budget_stops_slow_query_at_five_second_limit_with_fake_clock() {
    let elapsed = Cell::new(Duration::ZERO);
    let slow = wait_with_budget::<&str>(
        EXTERNAL_QUERY_TIMEOUT,
        || elapsed.get(),
        || None,
        |step| elapsed.set(elapsed.get() + step),
    );
    assert_eq!(slow, None);
    assert_eq!(elapsed.get(), FIVE_SECONDS);

    let fast_elapsed = Cell::new(Duration::ZERO);
    let fast = wait_with_budget(
        EXTERNAL_QUERY_TIMEOUT,
        || fast_elapsed.get(),
        || (fast_elapsed.get() >= TWO_SECONDS).then_some("ready"),
        |_| fast_elapsed.set(fast_elapsed.get() + STEP_ONE_SECOND),
    );
    assert_eq!(fast, Some("ready"));
    assert_eq!(fast_elapsed.get(), TWO_SECONDS);
}

#[test]
fn b49_collect_query_stdout_returns_timed_out_on_timeout_and_failed_on_disconnect() {
    let (_zero_sender, zero_receiver) = mpsc::channel::<Vec<u8>>();
    assert_eq!(
        collect_query_stdout(zero_receiver, Duration::ZERO),
        QueryOutcome::TimedOut
    );

    let (_silent_sender, silent_receiver) = mpsc::channel::<Vec<u8>>();
    assert_eq!(
        collect_query_stdout(silent_receiver, SHORT_READER_TIMEOUT),
        QueryOutcome::TimedOut
    );

    let (closed_zero_sender, closed_zero_receiver) = mpsc::channel::<Vec<u8>>();
    drop(closed_zero_sender);
    assert_eq!(
        collect_query_stdout(closed_zero_receiver, Duration::ZERO),
        QueryOutcome::Failed
    );

    let (closed_sender, closed_receiver) = mpsc::channel::<Vec<u8>>();
    drop(closed_sender);
    assert_eq!(
        collect_query_stdout(closed_receiver, SHORT_READER_TIMEOUT),
        QueryOutcome::Failed
    );

    let (ready_sender, ready_receiver) = mpsc::channel::<Vec<u8>>();
    ready_sender
        .send(b"  ready-box \n".to_vec())
        .expect("send ready output");
    assert_eq!(
        collect_query_stdout(ready_receiver, Duration::ZERO),
        QueryOutcome::Value("ready-box".to_string())
    );
}

#[test]
fn b49_run_command_with_timeout_stops_slow_command_and_reaps_child() {
    let (program, args) = slow_command();
    let started = Instant::now();
    let outcome = run_command_with_timeout(program, args, SHORT_COMMAND_TIMEOUT);
    assert_eq!(outcome, QueryOutcome::TimedOut);
    assert!(started.elapsed() < SLOW_COMMAND_BOUND);

    let zero_outcome = run_command_with_timeout(program, args, Duration::ZERO);
    assert_eq!(zero_outcome, QueryOutcome::TimedOut);

    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(TEST_CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().expect("spawn slow command");
    stop_child(&mut child);
    assert!(child.try_wait().expect("check reaped child").is_some());
}
