//! App instance lock, second-start message path and request poll of spec 08 B57, B58 and A31.

use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::{App, WindowHandle};
use serde::Deserialize;

use crate::main_window::{self, MainWindow};
use crate::second_start_rule::{
    ActivationToken, FIRST_APP_SHOW_POLL_INTERVAL, MAX_ACTIVATION_TOKEN_READ_BYTES, OwnerDetails,
    SECOND_START_POLL_INTERVAL, SECOND_START_WAIT, StartDecision, StartObservation, decide_start,
    owned_home_error_message,
};
use crate::supervision::{RefusalKind, SupervisionEffect};

pub const APP_LOCK_FILE: &str = "app-instance.lock";
pub const APP_PID_FILE: &str = "app-instance.pid";
pub const SHOW_REQUEST_FILE: &str = "second-start.request";
pub const SHOW_ACK_FILE: &str = "second-start.ack";
const SERVER_LOCK_FILE: &str = "state-home.lock";
const OWNER_RECORD_FILE: &str = "owner-runtime.json";
#[cfg(target_os = "linux")]
const XDG_ACTIVATION_TOKEN_ENV_VAR: &str = "XDG_ACTIVATION_TOKEN";
#[cfg(unix)]
const UNIX_DATA_FOLDER_MODE: u32 = 0o700;
#[cfg(unix)]
const UNIX_HANDSHAKE_FILE_MODE: u32 = 0o600;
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
    token: Option<ActivationToken>,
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
        self.poll_show_request_with_token().is_some()
    }

    /// Service one show request and take any validated activation token from the request file.
    pub fn poll_show_request_with_token(&mut self) -> Option<Option<ActivationToken>> {
        if self.ack_guard.is_some() {
            if !request_is_locked(&self.state_home) {
                self.ack_guard = None;
            }
            return None;
        }
        if !request_is_locked(&self.state_home) {
            return None;
        }
        let ack = lock_ack_file(&self.state_home)?;
        self.ack_guard = Some(ack);
        Some(take_request_token(&self.state_home))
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
    if !can_show {
        return;
    }
    let Some(token) = guard.poll_show_request_with_token() else {
        return;
    };
    crate::app_log_writer::log_event(
        "second_start_show",
        &[("token", if token.is_some() { "present" } else { "absent" })],
    );
    if handles.is_empty() {
        main_window::open_main_window(cx);
        state.opening_main_window = true;
    } else {
        activate_main_windows(cx, &handles, token);
    }
}

fn main_window_handles(cx: &App) -> Vec<WindowHandle<MainWindow>> {
    cx.windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<MainWindow>())
        .collect()
}

fn activate_main_windows(
    cx: &mut App,
    handles: &[WindowHandle<MainWindow>],
    token: Option<ActivationToken>,
) {
    let mut token_used = false;
    for handle in handles {
        let _ = handle.update(cx, |_view, window, cx| {
            let activated = if !token_used {
                token
                    .as_ref()
                    .is_some_and(|tok| try_activate_wayland_window(window, cx, tok))
            } else {
                false
            };
            if activated {
                token_used = true;
            } else {
                window.activate_window();
            }
        });
    }
    cx.activate(true);
}

#[cfg(target_os = "linux")]
fn try_activate_wayland_window(window: &gpui::Window, cx: &App, token: &ActivationToken) -> bool {
    if crate::window_frame::window_system_for_app(cx)
        != Some(crate::window_frame_rule::WindowSystem::Wayland)
    {
        return false;
    }
    let Ok(window_handle) = raw_window_handle::HasWindowHandle::window_handle(window) else {
        crate::app_log_writer::log_event(
            "second_start_wayland_activate",
            &[("result", "no_window_handle")],
        );
        return false;
    };
    let Ok(display_handle) = raw_window_handle::HasDisplayHandle::display_handle(window) else {
        crate::app_log_writer::log_event(
            "second_start_wayland_activate",
            &[("result", "no_display_handle")],
        );
        return false;
    };
    match raktar_wayland::activate_window(window_handle, display_handle, token.as_str()) {
        Ok(()) => {
            crate::app_log_writer::log_event("second_start_wayland_activate", &[("result", "ok")]);
            true
        }
        Err(error) => {
            crate::app_log_writer::log_event(
                "second_start_wayland_activate",
                &[("result", wayland_error_tag(error))],
            );
            false
        }
    }
}

#[cfg(target_os = "linux")]
fn wayland_error_tag(error: raktar_wayland::ActivateError) -> &'static str {
    match error {
        raktar_wayland::ActivateError::InvalidToken => "invalid_token",
        raktar_wayland::ActivateError::NotWayland => "not_wayland",
        raktar_wayland::ActivateError::InvalidSurface => "invalid_surface",
        raktar_wayland::ActivateError::UnsupportedProtocol => "unsupported_protocol",
        raktar_wayland::ActivateError::TimedOut => "timed_out",
        raktar_wayland::ActivateError::ProtocolFailure => "protocol_failure",
        raktar_wayland::ActivateError::IoFailure => "io_failure",
    }
}

#[cfg(not(target_os = "linux"))]
fn try_activate_wayland_window(
    _window: &gpui::Window,
    _cx: &App,
    _token: &ActivationToken,
) -> bool {
    false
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
    let request_path = state_home.join(SHOW_REQUEST_FILE);
    ensure_file(&request_path)?;
    if let Ok(mut file) = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&request_path)
    {
        let _ = clear_open_file(&mut file);
    }
    ensure_file(&state_home.join(SHOW_ACK_FILE))
}

fn ensure_file(path: &Path) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(UNIX_HANDSHAKE_FILE_MODE);
    }
    match options.open(path) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            tighten_file_permissions(path);
            Ok(())
        }
        Err(error) => Err(error),
    }
}

fn tighten_file_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(UNIX_HANDSHAKE_FILE_MODE));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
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
        token: read_env_activation_token(),
        guard: None,
    };
    loop {
        let show_answered = show.guard.is_some() && show_request_answered(state_home);
        let deadline_passed = Instant::now() >= deadline;
        match try_acquire_existing_app_lock(state_home) {
            Ok(Some(file)) => {
                release_show_guard(&mut show.guard);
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
                        release_show_guard(&mut show.guard);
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
                release_show_guard(&mut show.guard);
                return StartOutcome::Failed(String::from(DATA_FOLDER_FAILED_MESSAGE));
            }
        }
    }
}

fn release_show_guard(guard: &mut Option<File>) {
    if let Some(mut file) = guard.take() {
        let _ = clear_open_file(&mut file);
    }
}

fn read_env_activation_token() -> Option<ActivationToken> {
    #[cfg(target_os = "linux")]
    {
        let raw = std::env::var(XDG_ACTIVATION_TOKEN_ENV_VAR).ok()?;
        ActivationToken::parse(&raw)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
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
    let token = show.token.as_ref();
    with_foreground_first(
        &mut show.foreground_passed,
        &mut show.guard,
        || pass_foreground_for_first(state_home),
        || lock_show_request_with_token(state_home, token),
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

fn lock_show_request_with_token(
    state_home: &Path,
    token: Option<&ActivationToken>,
) -> Option<File> {
    let path = state_home.join(SHOW_REQUEST_FILE);
    tighten_file_permissions(&path);
    let mut file = OpenOptions::new().read(true).write(true).open(&path).ok()?;
    if let Some(token) = token {
        let _ = write_token_to_file(&mut file, token);
    }
    match file.try_lock() {
        Ok(()) => Some(file),
        Err(_) => None,
    }
}

/// Write one validated activation token into an open request file before locking it.
fn write_token_to_file(file: &mut File, token: &ActivationToken) -> io::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    file.set_len(0)?;
    file.write_all(token.as_str().as_bytes())?;
    file.flush()
}

/// Read one bounded activation token from the request file and clear the file right away.
fn take_request_token(state_home: &Path) -> Option<ActivationToken> {
    let path = state_home.join(SHOW_REQUEST_FILE);
    let mut file = OpenOptions::new().read(true).write(true).open(&path).ok()?;
    let mut bytes = Vec::new();
    let read_ok = file
        .by_ref()
        .take(MAX_ACTIVATION_TOKEN_READ_BYTES as u64)
        .read_to_end(&mut bytes)
        .is_ok();
    let _ = clear_open_file(&mut file);
    if !read_ok {
        return None;
    }
    ActivationToken::from_bytes(&bytes)
}

fn clear_open_file(file: &mut File) -> io::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    file.set_len(0)?;
    file.flush()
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
#[path = "second_start_tests.rs"]
mod tests;
