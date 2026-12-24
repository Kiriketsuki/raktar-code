//! App instance lock, second-start message path and request poll of spec 08 B57, B58 and A31.

use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::{App, WindowHandle};
use serde::Deserialize;

use crate::main_window::{self, MainWindow};
use crate::second_start_rule::{
    FIRST_APP_SHOW_POLL_INTERVAL, OwnerDetails, SECOND_START_POLL_INTERVAL, SECOND_START_WAIT,
    StartDecision, StartObservation, decide_start, owned_home_error_message,
};
use crate::supervision::{RefusalKind, SupervisionEffect};

pub const APP_LOCK_FILE: &str = "app-instance.lock";
pub const APP_PID_FILE: &str = "app-instance.pid";
pub const SHOW_REQUEST_FILE: &str = "second-start.request";
pub const SHOW_ACK_FILE: &str = "second-start.ack";
const SERVER_LOCK_FILE: &str = "state-home.lock";
const OWNER_RECORD_FILE: &str = "owner-runtime.json";
#[cfg(unix)]
const UNIX_DATA_FOLDER_MODE: u32 = 0o700;
const DATA_FOLDER_FAILED_MESSAGE: &str = "the app data folder could not be used";

#[derive(Debug, Deserialize)]
struct OwnerRecord {
    process_id: u32,
    port: u16,
}

pub enum StartOutcome {
    First(StartGuard),
    Second,
    TimedOut(String),
    Failed(String),
}

pub struct StartGuard {
    state_home: PathBuf,
    _app_lock: File,
    ack_guard: Option<File>,
}

struct PollState {
    had_main_window: bool,
    opening_main_window: bool,
}

struct ShowRequestState {
    foreground_passed: bool,
    guard: Option<File>,
}

/// Decide whether this process starts the app, answers as a second start or shows an error.
pub fn check_start(state_home: &Path) -> StartOutcome {
    let deadline = Instant::now() + SECOND_START_WAIT;
    if ensure_data_folder(state_home).is_err() {
        return StartOutcome::Failed(String::from(DATA_FOLDER_FAILED_MESSAGE));
    }
    match acquire_app_lock(state_home) {
        Ok(Some(file)) => start_first(state_home, file, deadline),
        Ok(None) => wait_as_second(state_home, deadline),
        Err(_) => StartOutcome::Failed(String::from(DATA_FOLDER_FAILED_MESSAGE)),
    }
}

/// Poll the show request on the GPUI timer and bring the main window to the front.
pub fn start_poll(cx: &mut App, guard: StartGuard) {
    let task = cx.spawn(async move |cx| {
        let mut guard = guard;
        let mut state = PollState {
            had_main_window: false,
            opening_main_window: false,
        };
        loop {
            cx.background_executor()
                .timer(first_app_poll_interval())
                .await;
            cx.update(|cx| poll_second_start(cx, &mut state, &mut guard));
        }
    });
    task.detach();
}

/// The interval of the running app timer that serves second starts.
fn first_app_poll_interval() -> Duration {
    FIRST_APP_SHOW_POLL_INTERVAL
}

/// The interval of the short second start waits for locks and answers.
fn start_wait_poll_interval() -> Duration {
    SECOND_START_POLL_INTERVAL
}

/// Pass the Windows foreground right to the running app before the show request.
pub fn pass_foreground_right(first_app_pid: u32) -> Result<(), String> {
    #[cfg(windows)]
    {
        raktar_win32::allow_foreground(first_app_pid).map_err(str::to_string)
    }
    #[cfg(not(windows))]
    {
        let _ = first_app_pid;
        Ok(())
    }
}

/// Fatal refusal message with owner process and port only while the server lock is held.
pub fn fatal_effect_message(effects: &[SupervisionEffect]) -> Option<String> {
    let owned = effects.iter().any(|effect| {
        matches!(
            effect,
            SupervisionEffect::ReportStartupRefusal(RefusalKind::OwnedStateHome)
        )
    });
    if owned {
        let message = match crate::storage::app_data_dir() {
            Ok(state_home) => error_message_for_state_home(&state_home),
            Err(_) => owned_home_error_message(None, false),
        };
        return Some(message);
    }
    crate::boot_view::fatal_effect_message(effects).map(str::to_string)
}

impl StartGuard {
    /// Service one show request. True means the first app must show and activate its window.
    pub fn poll_show_request(&mut self) -> bool {
        if self.ack_guard.is_some() {
            if !request_is_locked(&self.state_home) {
                self.ack_guard = None;
            }
            return false;
        }
        if !request_is_locked(&self.state_home) {
            return false;
        }
        self.ack_guard = lock_ack_file(&self.state_home);
        self.ack_guard.is_some()
    }
}

fn poll_second_start(cx: &mut App, state: &mut PollState, guard: &mut StartGuard) {
    let handles = main_window_handles(cx);
    if !handles.is_empty() {
        state.had_main_window = true;
        state.opening_main_window = false;
    }
    let fatal = crate::app_lifecycle::fatal_shown(cx);
    if fatal {
        return;
    }
    let can_show = !handles.is_empty() || (state.had_main_window && !state.opening_main_window);
    if !can_show || !guard.poll_show_request() {
        return;
    }
    if handles.is_empty() {
        main_window::open_main_window(cx);
        state.opening_main_window = true;
    } else {
        activate_main_windows(cx, &handles);
    }
}

fn main_window_handles(cx: &App) -> Vec<WindowHandle<MainWindow>> {
    cx.windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<MainWindow>())
        .collect()
}

fn activate_main_windows(cx: &mut App, handles: &[WindowHandle<MainWindow>]) {
    for handle in handles {
        let _ = handle.update(cx, |_view, window, _cx| window.activate_window());
    }
    cx.activate(true);
}

fn ensure_data_folder(state_home: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(UNIX_DATA_FOLDER_MODE);
    }
    match builder.create(state_home) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists && state_home.is_dir() => Ok(()),
        Err(error) => Err(error),
    }
}

fn acquire_app_lock(state_home: &Path) -> io::Result<Option<File>> {
    let path = state_home.join(APP_LOCK_FILE);
    let file = match OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            OpenOptions::new().read(true).write(true).open(&path)?
        }
        Err(error) => return Err(error),
    };
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

fn start_first(state_home: &Path, file: File, deadline: Instant) -> StartOutcome {
    let file = match prepare_first_lock(state_home, file) {
        Ok(file) => file,
        Err(()) => return StartOutcome::Failed(String::from(DATA_FOLDER_FAILED_MESSAGE)),
    };
    wait_for_server_lock(state_home, file, deadline)
}

fn prepare_first_lock(state_home: &Path, file: File) -> Result<File, ()> {
    if write_pid_file(state_home).is_err() || ensure_handshake_files(state_home).is_err() {
        return Err(());
    }
    Ok(file)
}

fn write_pid_file(state_home: &Path) -> io::Result<()> {
    fs::write(
        state_home.join(APP_PID_FILE),
        std::process::id().to_string(),
    )
}

fn ensure_handshake_files(state_home: &Path) -> io::Result<()> {
    ensure_file(&state_home.join(SHOW_REQUEST_FILE))?;
    ensure_file(&state_home.join(SHOW_ACK_FILE))
}

fn ensure_file(path: &Path) -> io::Result<()> {
    match OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

fn wait_for_server_lock(state_home: &Path, app_lock: File, deadline: Instant) -> StartOutcome {
    loop {
        let decision = decide_start(StartObservation {
            app_lock_held: false,
            show_answered: false,
            server_lock_held: server_lock_held(state_home),
            deadline_passed: Instant::now() >= deadline,
        });
        match decision {
            StartDecision::StartFirst => {
                return StartOutcome::First(StartGuard {
                    state_home: state_home.to_path_buf(),
                    _app_lock: app_lock,
                    ack_guard: None,
                });
            }
            StartDecision::ShowError => {
                drop(app_lock);
                return StartOutcome::TimedOut(error_message_for_state_home(state_home));
            }
            StartDecision::Wait => std::thread::sleep(start_wait_poll_interval()),
            StartDecision::ExitSecond => {
                drop(app_lock);
                return StartOutcome::Second;
            }
        }
    }
}

fn wait_as_second(state_home: &Path, deadline: Instant) -> StartOutcome {
    let mut show = ShowRequestState {
        foreground_passed: false,
        guard: None,
    };
    loop {
        let show_answered = show.guard.is_some() && show_request_answered(state_home);
        let deadline_passed = Instant::now() >= deadline;
        match try_acquire_existing_app_lock(state_home) {
            Ok(Some(file)) => {
                drop(show.guard.take());
                return start_first(state_home, file, deadline);
            }
            Ok(None) => {
                let decision = decide_start(StartObservation {
                    app_lock_held: true,
                    show_answered,
                    server_lock_held: server_lock_held(state_home),
                    deadline_passed,
                });
                match decision {
                    StartDecision::ExitSecond => {
                        drop(show.guard.take());
                        return StartOutcome::Second;
                    }
                    StartDecision::ShowError => {
                        drop(show.guard.take());
                        return StartOutcome::TimedOut(error_message_for_state_home(state_home));
                    }
                    StartDecision::Wait => {
                        request_show(state_home, &mut show);
                        std::thread::sleep(start_wait_poll_interval());
                    }
                    StartDecision::StartFirst => {}
                }
            }
            Err(_) => {
                return StartOutcome::Failed(String::from(DATA_FOLDER_FAILED_MESSAGE));
            }
        }
    }
}

fn try_acquire_existing_app_lock(state_home: &Path) -> io::Result<Option<File>> {
    let path = state_home.join(APP_LOCK_FILE);
    let file = OpenOptions::new().read(true).write(true).open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// Pass the foreground right before the request lock, and retry the pass until it works.
fn request_show(state_home: &Path, show: &mut ShowRequestState) {
    with_foreground_first(
        &mut show.foreground_passed,
        &mut show.guard,
        || pass_foreground_for_first(state_home),
        || lock_show_request(state_home),
    );
}

/// Run the show steps so a test can record the order: foreground right, then request lock.
fn with_foreground_first<T>(
    foreground_passed: &mut bool,
    request_guard: &mut Option<T>,
    pass_foreground: impl FnOnce() -> Result<(), String>,
    lock_request: impl FnOnce() -> Option<T>,
) {
    if request_guard.is_some() {
        return;
    }
    if !*foreground_passed {
        match pass_foreground() {
            Ok(()) => *foreground_passed = true,
            // A failed pass does not stop the show request. The first app still raises
            // its window, and the second start must give the signal.
            Err(_foreground_error) => {}
        }
    }
    *request_guard = lock_request();
}

fn pass_foreground_for_first(state_home: &Path) -> Result<(), String> {
    let text =
        fs::read_to_string(state_home.join(APP_PID_FILE)).map_err(|error| error.to_string())?;
    let pid = text
        .trim()
        .parse::<u32>()
        .map_err(|error| error.to_string())?;
    pass_foreground_right(pid)
}

fn lock_show_request(state_home: &Path) -> Option<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(state_home.join(SHOW_REQUEST_FILE))
        .ok()?;
    match file.try_lock() {
        Ok(()) => Some(file),
        Err(_) => None,
    }
}

fn show_request_answered(state_home: &Path) -> bool {
    let Ok(file) = OpenOptions::new()
        .read(true)
        .write(true)
        .open(state_home.join(SHOW_ACK_FILE))
    else {
        return false;
    };
    match file.try_lock() {
        Ok(()) => false,
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(_)) => false,
    }
}

fn request_is_locked(state_home: &Path) -> bool {
    let Ok(file) = OpenOptions::new()
        .read(true)
        .write(true)
        .open(state_home.join(SHOW_REQUEST_FILE))
    else {
        return false;
    };
    matches!(file.try_lock(), Err(TryLockError::WouldBlock))
}

fn lock_ack_file(state_home: &Path) -> Option<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(state_home.join(SHOW_ACK_FILE))
        .ok()?;
    match file.try_lock() {
        Ok(()) => Some(file),
        Err(_) => None,
    }
}

fn server_lock_held(state_home: &Path) -> bool {
    let Ok(file) = OpenOptions::new()
        .read(true)
        .write(true)
        .open(state_home.join(SERVER_LOCK_FILE))
    else {
        return false;
    };
    match file.try_lock() {
        Ok(()) => false,
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(_)) => false,
    }
}

fn error_message_for_state_home(state_home: &Path) -> String {
    let server_live = server_lock_held(state_home);
    let owner = if server_live {
        read_owner_details(state_home)
    } else {
        None
    };
    owned_home_error_message(owner.as_ref(), server_live)
}

fn read_owner_details(state_home: &Path) -> Option<OwnerDetails> {
    let text = fs::read_to_string(state_home.join(OWNER_RECORD_FILE)).ok()?;
    let record: OwnerRecord = serde_json::from_str(&text).ok()?;
    Some(OwnerDetails {
        process_id: record.process_id,
        port: record.port,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        FIRST_APP_SHOW_POLL_INTERVAL, SECOND_START_POLL_INTERVAL, first_app_poll_interval,
        start_wait_poll_interval, with_foreground_first,
    };
    use std::cell::RefCell;
    use std::time::Duration;

    #[test]
    fn b57_first_app_timer_uses_the_slow_value_and_start_waits_use_the_fast_value() {
        assert_eq!(first_app_poll_interval(), FIRST_APP_SHOW_POLL_INTERVAL);
        assert_eq!(start_wait_poll_interval(), SECOND_START_POLL_INTERVAL);
        assert_eq!(first_app_poll_interval(), Duration::from_millis(250));
        assert_eq!(start_wait_poll_interval(), Duration::from_millis(50));
        assert!(first_app_poll_interval() > start_wait_poll_interval());
    }

    #[test]
    fn b57_second_start_passes_the_foreground_right_before_the_request_lock() {
        let calls = RefCell::new(Vec::new());
        let mut foreground_passed = false;
        let mut request_guard: Option<u8> = None;
        with_foreground_first(
            &mut foreground_passed,
            &mut request_guard,
            || {
                calls.borrow_mut().push("pass");
                Ok(())
            },
            || {
                calls.borrow_mut().push("lock");
                Some(1)
            },
        );
        assert_eq!(*calls.borrow(), vec!["pass", "lock"]);
        assert_eq!(request_guard, Some(1));
    }

    #[test]
    fn b57_second_start_passes_the_foreground_right_one_time() {
        let calls = RefCell::new(Vec::new());
        let mut foreground_passed = false;
        let mut request_guard: Option<u8> = None;
        with_foreground_first(
            &mut foreground_passed,
            &mut request_guard,
            || {
                calls.borrow_mut().push("pass");
                Ok(())
            },
            || {
                calls.borrow_mut().push("lock");
                None
            },
        );
        with_foreground_first(
            &mut foreground_passed,
            &mut request_guard,
            || {
                calls.borrow_mut().push("pass-again");
                Ok(())
            },
            || {
                calls.borrow_mut().push("lock");
                Some(2)
            },
        );
        assert_eq!(*calls.borrow(), vec!["pass", "lock", "lock"]);
        assert_eq!(request_guard, Some(2));
    }

    #[test]
    fn b57_failed_foreground_pass_does_not_stop_the_show_request() {
        let calls = RefCell::new(Vec::new());
        let mut foreground_passed = false;
        let mut request_guard: Option<u8> = None;
        with_foreground_first(
            &mut foreground_passed,
            &mut request_guard,
            || {
                calls.borrow_mut().push("pass");
                Err(String::from("no right"))
            },
            || {
                calls.borrow_mut().push("lock");
                Some(3)
            },
        );
        assert!(!foreground_passed);
        assert_eq!(request_guard, Some(3));
        with_foreground_first(
            &mut foreground_passed,
            &mut request_guard,
            || {
                calls.borrow_mut().push("pass-again");
                Ok(())
            },
            || {
                calls.borrow_mut().push("lock-again");
                Some(4)
            },
        );
        assert_eq!(*calls.borrow(), vec!["pass", "lock"]);
        assert_eq!(request_guard, Some(3));
    }

    #[test]
    fn b57_retries_the_foreground_pass_until_it_succeeds_before_the_lock() {
        let calls = RefCell::new(Vec::new());
        let mut foreground_passed = false;
        let mut request_guard: Option<u8> = None;
        with_foreground_first(
            &mut foreground_passed,
            &mut request_guard,
            || {
                calls.borrow_mut().push("pass");
                Err(String::from("no pid"))
            },
            || {
                calls.borrow_mut().push("lock");
                None
            },
        );
        assert!(!foreground_passed);
        assert_eq!(request_guard, None);
        with_foreground_first(
            &mut foreground_passed,
            &mut request_guard,
            || {
                calls.borrow_mut().push("pass");
                Ok(())
            },
            || {
                calls.borrow_mut().push("lock");
                Some(5)
            },
        );
        assert!(foreground_passed);
        assert_eq!(request_guard, Some(5));
        assert_eq!(*calls.borrow(), vec!["pass", "lock", "pass", "lock"]);
    }
}
