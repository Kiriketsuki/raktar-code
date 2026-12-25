use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::{
    DEFAULT_MACHINE_NAME, EXTERNAL_QUERY_TIMEOUT, MachineNameLookup, MachinePlatform, QueryOutcome,
    WslInfo, detect_wsl, parse_machine_info_pretty_hostname, resolve_machine_name,
    wait_with_budget,
};

const FIVE_SECONDS: Duration = Duration::from_secs(5);
const SIX_SECONDS: Duration = Duration::from_secs(6);
const TWO_SECONDS: Duration = Duration::from_secs(2);
const STEP_ONE_SECOND: Duration = Duration::from_secs(1);

struct FakeLookup {
    platform: MachinePlatform,
    macos_computer: QueryOutcome,
    macos_delay: Duration,
    machine_info: Option<String>,
    hostnamectl: QueryOutcome,
    hostnamectl_delay: Duration,
    system_host: QueryOutcome,
    wsl: WslInfo,
    start_folder: Option<PathBuf>,
    hostnamectl_calls: AtomicUsize,
    last_timeout: std::sync::Mutex<Option<Duration>>,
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
            wsl: WslInfo::NotWsl,
            start_folder: None,
            hostnamectl_calls: AtomicUsize::new(0),
            last_timeout: std::sync::Mutex::new(None),
        }
    }

    fn record_timeout(&self, timeout: Duration) {
        *self.last_timeout.lock().expect("timeout lock") = Some(timeout);
    }

    fn recorded_timeout(&self) -> Option<Duration> {
        *self.last_timeout.lock().expect("timeout lock")
    }
}

impl MachineNameLookup for FakeLookup {
    fn platform(&self) -> MachinePlatform {
        self.platform
    }

    fn macos_computer_name(&self, timeout: Duration) -> QueryOutcome {
        self.record_timeout(timeout);
        if self.macos_delay > timeout {
            return QueryOutcome::TimedOut;
        }
        self.macos_computer.clone()
    }

    fn linux_machine_info(&self) -> Option<String> {
        self.machine_info.clone()
    }

    fn linux_hostnamectl_pretty(&self, timeout: Duration) -> QueryOutcome {
        self.hostnamectl_calls.fetch_add(1, Ordering::SeqCst);
        self.record_timeout(timeout);
        if self.hostnamectl_delay > timeout {
            return QueryOutcome::TimedOut;
        }
        self.hostnamectl.clone()
    }

    fn system_host_name(&self, _timeout: Duration) -> QueryOutcome {
        self.system_host.clone()
    }

    fn wsl_info(&self) -> WslInfo {
        self.wsl.clone()
    }

    fn start_folder(&self) -> Option<PathBuf> {
        self.start_folder.clone()
    }
}

#[test]
fn b49_macos_uses_computer_name() {
    let mut lookup = FakeLookup::new(MachinePlatform::MacOs);
    lookup.macos_computer = QueryOutcome::Value("  Studio Mac  \n".to_string());
    lookup.system_host = QueryOutcome::Value("studio.local".to_string());

    assert_eq!(resolve_machine_name(&lookup), "Studio Mac");
    assert_eq!(lookup.recorded_timeout(), Some(FIVE_SECONDS));
}

#[test]
fn b49_macos_falls_back_to_system_host_name_when_computer_name_missing() {
    let mut lookup = FakeLookup::new(MachinePlatform::MacOs);
    lookup.macos_computer = QueryOutcome::Failed;
    lookup.system_host = QueryOutcome::Value("studio-host".to_string());

    assert_eq!(resolve_machine_name(&lookup), "studio-host");
    assert_eq!(lookup.recorded_timeout(), Some(FIVE_SECONDS));
}

#[test]
fn b49_macos_slow_computer_name_query_hits_five_second_limit_and_falls_back() {
    let mut lookup = FakeLookup::new(MachinePlatform::MacOs);
    lookup.macos_computer = QueryOutcome::Value("Late Mac".to_string());
    lookup.macos_delay = SIX_SECONDS;
    lookup.system_host = QueryOutcome::Value("mac-fallback".to_string());

    assert_eq!(resolve_machine_name(&lookup), "mac-fallback");
    assert_eq!(lookup.recorded_timeout(), Some(FIVE_SECONDS));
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
    assert_eq!(lookup.recorded_timeout(), Some(FIVE_SECONDS));
}

#[test]
fn b49_linux_slow_hostnamectl_query_hits_five_second_limit_and_falls_back() {
    let mut lookup = FakeLookup::new(MachinePlatform::Linux);
    lookup.hostnamectl = QueryOutcome::Value("Too Late".to_string());
    lookup.hostnamectl_delay = SIX_SECONDS;
    lookup.system_host = QueryOutcome::Value("linux-fallback".to_string());

    assert_eq!(resolve_machine_name(&lookup), "linux-fallback");
    assert_eq!(lookup.hostnamectl_calls.load(Ordering::SeqCst), 1);
    assert_eq!(lookup.recorded_timeout(), Some(FIVE_SECONDS));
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
