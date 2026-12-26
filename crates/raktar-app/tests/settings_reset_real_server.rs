//! Real-server desktop test for the rejected settings file notice and reset flow.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, AppContext, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::preferences::DevicePreferences;
use raktar_app::server_binary::find_server_binary;
use raktar_app::settings_reset_host::SettingsResetCall;
use raktar_app::settings_reset_model::ResetDialogState;
use raktar_app::settings_reset_texts::{
    RESET_SUCCESS_NOTICE, SETTINGS_REJECTED_NOTICE_ID, SETTINGS_RESET_SUCCESS_NOTICE_ID,
};
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::LocalAgentSettingsUpdate;
use raktar_store::{CommandStatus, CommitRequest, ReadModelChange, Store, TargetKind};

const WAIT_LIMIT: Duration = Duration::from_secs(45);
const POLL_STEP: Duration = Duration::from_millis(25);
const STATE_DB_FILE: &str = "state.db";
const ENVIRONMENT_SETTING_KIND: &str = "environment_setting";
const DISPLAY_NAME_KEY: &str = "display_name";
const CORRUPT_DISPLAY_NAME_RECORD: &str = "not-a-valid-settings-record";
const NOTICE_ACTION_SELECTOR: &str = "notice-action-0";
const DIALOG_SELECTOR: &str = "shared-dialog";
const DIALOG_CONFIRM_SELECTOR: &str = "dialog-confirm";
const SAVE_AFTER_RESET_CMD: &str = "cmd-save-after-reset";
const SAVED_AGENT_NAME: &str = "Agent after reset";

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-settings-reset-real-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Clone)]
struct SharedShell {
    inner: Arc<Mutex<Option<ShellHandle>>>,
}

impl SharedShell {
    fn new(handle: ShellHandle) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Some(handle))),
        }
    }

    fn with<R>(&self, action: impl FnOnce(&ShellHandle) -> R) -> R {
        let guard = self.inner.lock().expect("shell lock");
        let handle = guard.as_ref().expect("shell still running");
        action(handle)
    }

    fn shutdown(&self) {
        let handle = self.inner.lock().expect("shell lock").take();
        if let Some(handle) = handle {
            handle.shutdown().expect("shutdown shell");
        }
    }
}

impl SettingsResetCall for SharedShell {
    fn start_server_settings_reset(&self, command_id: String) {
        self.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .start_server_settings_reset(command_id)
                .expect("start server settings reset");
        });
    }
}

struct ShellGuard {
    shell: SharedShell,
}

impl Drop for ShellGuard {
    fn drop(&mut self) {
        self.shell.shutdown();
    }
}

fn seed_rejected_settings_file(state_home: &Path) {
    let mut store = Store::open(state_home.join(STATE_DB_FILE)).expect("open store");
    store
        .commit(CommitRequest {
            command_id: "cmd-seed-bad-settings".to_string(),
            target_kind: TargetKind::Project,
            target: "environment".to_string(),
            target_stream: "environment:seed".to_string(),
            command_name: "seed-bad-settings".to_string(),
            accepted_at: 1,
            status: CommandStatus::Accepted,
            error: None,
            reply_text: None,
            events: Vec::new(),
            read_model_changes: vec![ReadModelChange::Put {
                kind: ENVIRONMENT_SETTING_KIND.to_string(),
                key: DISPLAY_NAME_KEY.to_string(),
                record_text: CORRUPT_DISPLAY_NAME_RECORD.to_string(),
                thread_id: None,
                place: None,
            }],
            queued_actions: Vec::new(),
        })
        .expect("commit bad settings row");
}

fn with_main_view<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut gpui::Context<MainWindow>) -> R,
) -> R {
    visual
        .update_window(window, |root, _window, cx| {
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main view");
            view.update(cx, change)
        })
        .expect("update main window")
}

fn open_test_window(
    cx: &mut TestAppContext,
    state_home: &Path,
    shell: SharedShell,
) -> (AnyWindowHandle, VisualTestContext) {
    let store = FileStateStore::new(state_home);
    let placement = initial_placement(None, None, None, &[]);
    cx.update(|app| {
        app.set_global(DevicePreferences::defaults());
        app.set_global(Theme::light());
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    with_main_view(&mut visual, window, |view, cx| {
        view.set_settings_reset_call(Arc::new(shell));
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (window, visual)
}

fn pump_until(
    shell: &SharedShell,
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
    mut done: impl FnMut(&MainWindow, &gpui::App) -> bool,
) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        let events = shell.with(ShellHandle::drain_events);
        let now = started.elapsed();
        let ready = with_main_view(visual, window, |view, cx| {
            for event in events {
                let _ = view.apply_shell_event(event, now, cx);
            }
            view.poll_at(now, cx);
            done(view, cx)
        });
        support::draw(visual);
        if ready {
            return;
        }
        assert!(Instant::now() < deadline, "real server condition timed out");
        thread::sleep(POLL_STEP);
    }
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

fn save_local_agent_after_reset(shell: &SharedShell) {
    let input = LocalAgentSettingsUpdate {
        enabled: true,
        display_name: Some(SAVED_AGENT_NAME.to_string()),
        executable: String::new(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    };
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .start_local_agent_settings_update(SAVE_AFTER_RESET_CMD.to_string(), input)
            .expect("start local agent settings update");
    });
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        for event in shell.with(ShellHandle::drain_events) {
            if let ShellEvent::LocalAgentSettingsUpdate { command_id, result } = event
                && command_id == SAVE_AFTER_RESET_CMD
            {
                let reply = result.expect("save works after reset with no server restart");
                assert_eq!(
                    reply.settings.display_name.as_deref(),
                    Some(SAVED_AGENT_NAME)
                );
                return;
            }
        }
        assert!(Instant::now() < deadline, "save after reset timed out");
        thread::sleep(POLL_STEP);
    }
}

fn start_real_shell(state_home: &Path) -> (SharedShell, ShellGuard, Instant) {
    let binary = find_server_binary().expect("find server binary");
    let launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(state_home.to_path_buf()), binary)
            .expect("create launcher");
    let mut local_shell = LocalConnectionShell::new(launcher);
    let started = Instant::now();
    local_shell.start(Duration::ZERO).expect("start shell");
    let handle = ShellHandle::spawn(local_shell, started).expect("spawn shell worker");
    let shell = SharedShell::new(handle);
    let guard = ShellGuard {
        shell: shell.clone(),
    };
    (shell, guard, started)
}

fn is_reset_cleared(view: &MainWindow, cx: &gpui::App) -> bool {
    let ids = view.notice_ids(cx);
    let cleared_notice = !ids.iter().any(|id| id == SETTINGS_REJECTED_NOTICE_ID);
    let has_success = ids.iter().any(|id| id == SETTINGS_RESET_SUCCESS_NOTICE_ID);
    let cleared_stream = view
        .server_settings()
        .is_some_and(|settings| settings.get("problem").is_none());
    view.settings_reset_dialog_state() == ResetDialogState::Closed
        && !view.settings_reset_problem_active()
        && cleared_notice
        && has_success
        && cleared_stream
}

#[gpui::test]
fn a45_a49_b164_b175_b181_b184_b185_b186_b187_real_server_rejected_settings_reset_flow(
    cx: &mut TestAppContext,
) {
    let home = TempHome::new("flow");
    seed_rejected_settings_file(home.path());
    let (shell, _guard, started) = start_real_shell(home.path());
    let (window, mut visual) = open_test_window(cx, home.path(), shell.clone());

    pump_until(&shell, &mut visual, window, started, |view, cx| {
        view.settings_reset_problem_active()
            && view
                .notice_ids(cx)
                .iter()
                .any(|id| id == SETTINGS_REJECTED_NOTICE_ID)
    });
    let notice_texts = with_main_view(&mut visual, window, |view, cx| view.notice_texts(cx));
    assert!(
        notice_texts
            .iter()
            .any(|text| text.contains("rejected") && text.contains("default settings"))
    );
    assert!(visual.debug_bounds(NOTICE_ACTION_SELECTOR).is_some());

    click(&mut visual, NOTICE_ACTION_SELECTOR);
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_some());
    click(&mut visual, DIALOG_CONFIRM_SELECTOR);

    pump_until(&shell, &mut visual, window, started, is_reset_cleared);
    let texts = with_main_view(&mut visual, window, |view, cx| view.notice_texts(cx));
    assert!(texts.iter().any(|text| text == RESET_SUCCESS_NOTICE));
    with_main_view(&mut visual, window, |view, _cx| {
        let settings = view.server_settings().expect("live server settings");
        assert_eq!(settings["display_name"], "");
        assert!(settings.get("problem").is_none());
    });
    save_local_agent_after_reset(&shell);
}
