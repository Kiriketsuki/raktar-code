//! Windows event hook backend for watching new or shown console windows.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, EnumWindows, GetClassNameW,
    GetMessageW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, MSG, OBJID_WINDOW,
    PM_NOREMOVE, PeekMessageW, PostThreadMessageW, TranslateMessage, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_QUIT,
};
use windows_sys::core::BOOL;

use crate::model::{ConsoleMeta, ConsoleSighting, WatcherTracker, is_console_class};

const CLASS_NAME_BUFFER_LEN: usize = 128;
const WINDOW_TITLE_BUFFER_LEN: usize = 256;
const CHILD_ID_SELF: i32 = 0;
const STOP_POLL_MS: u64 = 10;
const SELF_TEST_DRAIN_MS: u64 = 250;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
const ENUM_CONTINUE: BOOL = 1;

struct HookState {
    tracker: WatcherTracker,
    log_file: Option<File>,
}

thread_local! {
    static HOOK_STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

pub fn list_visible_console_handles() -> BTreeSet<u64> {
    let mut handles = BTreeSet::new();
    let ptr = (&mut handles as *mut BTreeSet<u64>) as LPARAM;
    // SAFETY: EnumWindows invokes enum_visible_console_proc synchronously on this thread
    // before returning, so the mutable reference to handles stays valid and exclusive.
    #[allow(unsafe_code)]
    unsafe {
        let _ = EnumWindows(Some(enum_visible_console_proc), ptr);
    }
    handles
}

pub fn run_watch(ready_file: &Path, stop_file: &Path, log_file: &Path) -> Result<(), String> {
    let log = create_log_file(log_file)?;
    let baseline = list_visible_console_handles();
    let baseline_count = baseline.len();
    let hook_tid = current_thread_id();
    ensure_message_queue();
    let state = HookState {
        tracker: WatcherTracker::new(baseline),
        log_file: Some(log),
    };
    let hook = install_hook(state)?;
    let stop_done = Arc::new(AtomicBool::new(false));
    let watcher = spawn_stop_watcher(stop_file.to_path_buf(), hook_tid, Arc::clone(&stop_done));
    write_ready_file(ready_file, baseline_count)?;
    pump_messages();
    stop_done.store(true, Ordering::Release);
    uninstall_hook(hook);
    let _ = take_hook_state();
    let _ = watcher.join();
    Ok(())
}

pub fn flash_console(hold_ms: u64) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|err| format!("could not resolve current executable path: {err}"))?;
    let status = Command::new(exe)
        .arg("flash-child")
        .arg(hold_ms.to_string())
        .creation_flags(CREATE_NEW_CONSOLE)
        .status()
        .map_err(|err| format!("could not launch flash-child console: {err}"))?;
    if !status.success() {
        return Err(format!("flash-child exited with status {status}"));
    }
    Ok(())
}

pub fn run_self_test(hold_ms: u64) -> Result<Vec<ConsoleSighting>, String> {
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<u32, String>>();
    let hook_thread = thread::spawn(move || run_in_memory_hook(ready_tx));
    let hook_tid = ready_rx
        .recv()
        .map_err(|_| "hook thread stopped before reporting ready".to_string())??;
    let flash_result = flash_console(hold_ms);
    thread::sleep(Duration::from_millis(SELF_TEST_DRAIN_MS));
    post_quit(hook_tid);
    let sightings = hook_thread
        .join()
        .map_err(|_| "hook thread panicked during self-test".to_string())??;
    flash_result?;
    Ok(sightings)
}

fn run_in_memory_hook(
    ready_tx: std::sync::mpsc::Sender<Result<u32, String>>,
) -> Result<Vec<ConsoleSighting>, String> {
    let baseline = list_visible_console_handles();
    let hook_tid = current_thread_id();
    ensure_message_queue();
    let state = HookState {
        tracker: WatcherTracker::new(baseline),
        log_file: None,
    };
    let hook = match install_hook(state) {
        Ok(hook) => hook,
        Err(err) => {
            let _ = ready_tx.send(Err(err.clone()));
            return Err(err);
        }
    };
    if ready_tx.send(Ok(hook_tid)).is_err() {
        uninstall_hook(hook);
        let _ = take_hook_state();
        return Err("self-test coordinator dropped before ready".to_string());
    }
    pump_messages();
    uninstall_hook(hook);
    let sightings = take_hook_state()
        .map(|s| s.tracker.sightings().to_vec())
        .unwrap_or_default();
    Ok(sightings)
}

fn create_log_file(path: &Path) -> Result<File, String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("could not create log directory {}: {err}", parent.display()))?;
    }
    OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)
        .map_err(|err| format!("could not open log file {}: {err}", path.display()))
}

fn write_ready_file(path: &Path, baseline_count: usize) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|err| {
            format!(
                "could not create ready directory {}: {err}",
                parent.display()
            )
        })?;
    }
    let body = format!("pid={}\nbaseline={baseline_count}\n", std::process::id());
    std::fs::write(path, body)
        .map_err(|err| format!("could not write ready file {}: {err}", path.display()))
}

fn spawn_stop_watcher(
    stop_file: PathBuf,
    hook_tid: u32,
    stop_done: Arc<AtomicBool>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        while !stop_done.load(Ordering::Acquire) {
            if stop_file.exists() {
                post_quit(hook_tid);
                return;
            }
            thread::sleep(Duration::from_millis(STOP_POLL_MS));
        }
    })
}

#[allow(unsafe_code)]
fn current_thread_id() -> u32 {
    // SAFETY: GetCurrentThreadId takes no arguments and has no preconditions.
    unsafe { GetCurrentThreadId() }
}

#[allow(unsafe_code)]
fn ensure_message_queue() {
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    // SAFETY: Calling PeekMessageW with a null HWND creates the thread message queue
    // before another thread posts WM_QUIT.
    unsafe {
        let _ = PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
    }
}

#[allow(unsafe_code)]
fn install_hook(state: HookState) -> Result<HWINEVENTHOOK, String> {
    HOOK_STATE.with(|slot| {
        *slot.borrow_mut() = Some(state);
    });
    // SAFETY: WINEVENT_OUTOFCONTEXT requires a null module handle and runs win_event_proc
    // on this thread during message dispatch.
    let hook = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_CREATE,
            EVENT_OBJECT_SHOW,
            std::ptr::null_mut(),
            Some(win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    if hook.is_null() {
        let _ = take_hook_state();
        return Err("SetWinEventHook returned null".to_string());
    }
    Ok(hook)
}

#[allow(unsafe_code)]
fn uninstall_hook(hook: HWINEVENTHOOK) {
    // SAFETY: hook is a non-null handle returned by SetWinEventHook on this thread.
    unsafe {
        let _ = UnhookWinEvent(hook);
    }
}

#[allow(unsafe_code)]
fn pump_messages() {
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    // SAFETY: GetMessageW pumps messages for this thread until WM_QUIT returns 0 or error -1.
    unsafe {
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
}

#[allow(unsafe_code)]
fn post_quit(thread_id: u32) {
    // SAFETY: PostThreadMessageW posts WM_QUIT to the hook thread message queue.
    unsafe {
        let _ = PostThreadMessageW(thread_id, WM_QUIT, 0, 0);
    }
}

fn take_hook_state() -> Option<HookState> {
    HOOK_STATE.with(|slot| slot.borrow_mut().take())
}

#[allow(unsafe_code)]
unsafe extern "system" fn enum_visible_console_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if hwnd.is_null() || lparam == 0 {
        return ENUM_CONTINUE;
    }
    // SAFETY: IsWindowVisible takes a window handle by value.
    let visible = unsafe { IsWindowVisible(hwnd) } != 0;
    if !visible {
        return ENUM_CONTINUE;
    }
    if let Some(meta) = read_window_meta(hwnd)
        && is_console_class(&meta.class_name)
    {
        // SAFETY: lparam points to the BTreeSet<u64> owned by list_visible_console_handles.
        let handles = unsafe { &mut *(lparam as *mut BTreeSet<u64>) };
        handles.insert(hwnd as usize as u64);
    }
    ENUM_CONTINUE
}

#[allow(unsafe_code)]
unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    if hwnd.is_null() || id_object != OBJID_WINDOW || id_child != CHILD_ID_SELF {
        return;
    }
    if event != EVENT_OBJECT_CREATE && event != EVENT_OBJECT_SHOW {
        return;
    }
    let hwnd_value = hwnd as usize as u64;
    let live_meta = read_window_meta(hwnd);
    // SAFETY: IsWindowVisible takes a window handle by value.
    let is_visible = unsafe { IsWindowVisible(hwnd) } != 0;
    HOOK_STATE.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let Some(state) = borrow.as_mut() else {
            return;
        };
        let sighting = if event == EVENT_OBJECT_CREATE {
            live_meta.and_then(|meta| state.tracker.on_create(hwnd_value, is_visible, meta))
        } else {
            state.tracker.on_show(hwnd_value, live_meta)
        };
        if let Some(sighting) = sighting
            && let Some(file) = state.log_file.as_mut()
        {
            let _ = writeln!(file, "{}", sighting.format_line());
            let _ = file.flush();
        }
    });
}

#[allow(unsafe_code)]
fn read_window_meta(hwnd: HWND) -> Option<ConsoleMeta> {
    let mut class_buf = [0u16; CLASS_NAME_BUFFER_LEN];
    // SAFETY: class_buf has valid writable storage for its full length.
    let class_len = unsafe { GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32) };
    if class_len <= 0 {
        return None;
    }
    let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);
    let mut pid: u32 = 0;
    // SAFETY: pid is a valid writable u32 pointer for GetWindowThreadProcessId.
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, &mut pid);
    }
    let mut title_buf = [0u16; WINDOW_TITLE_BUFFER_LEN];
    // SAFETY: title_buf has valid writable storage for its full length.
    let title_len = unsafe { GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32) };
    let title = if title_len > 0 {
        String::from_utf16_lossy(&title_buf[..title_len as usize])
    } else {
        String::new()
    };
    Some(ConsoleMeta {
        pid,
        class_name,
        title,
    })
}
