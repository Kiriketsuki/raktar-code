//! Shared helpers for real-server upgrade data tests.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::EnvironmentParts;
use raktar_app::error_window::ErrorDialog;
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::local_state::LOCAL_STATE_WRITE_FAILED_NOTICE_ID;
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::preferences::AppearanceMode;
use raktar_app::route_view::Route;
use raktar_app::server_binary::find_server_binary;
use raktar_app::settings_reset_texts::SETTINGS_REJECTED_NOTICE_ID;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::{FileStateStore, LocalStateStore, TEMP_FILE_SUFFIX};
use raktar_app::theme::Theme;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{CatalogPhase, ConnectionState};
use raktar_store::test_support::{
    PreStartDbSummary, durable_state_snapshot, execute_sql_fixture, inspect_pre_start_db,
};

use crate::support::{self, composer};

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const STATE_DB_FILE: &str = "state.db";
const STATE_SQL_FILE: &str = "state.sql";
const ENV_IDENTITY_FILE: &str = "environment-identity";
const SENSITIVE_VALUES_DIR: &str = "sensitive-values";
const WORKSPACE_DIR: &str = "workspace";
const WORKSPACE_PLACEHOLDER: &str = "__RAKTAR_FIXTURE_WORKSPACE__";
const SERVER_FIXTURES_REL: &str = "../raktar-server/tests/fixtures";
const APP_FIXTURES_REL: &str = "tests/fixtures";
const JSON_EXTENSION: &str = "json";

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

pub struct TempHome {
    path: PathBuf,
}

impl TempHome {
    pub fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let dir = format!("raktar-app-upgrade-{name}-{}-{id}", std::process::id());
        let path = std::env::temp_dir().join(dir);
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        // Best-effort cleanup so a locked temp file does not hide test results.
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
        action(guard.as_ref().expect("shell still running"))
    }

    fn shutdown(&self) {
        if let Some(handle) = self.inner.lock().expect("shell lock").take() {
            handle.shutdown().expect("shutdown shell");
        }
    }
}

struct ShellGuard(SharedShell);

impl Drop for ShellGuard {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskSnapshot {
    pub durable_db: String,
    pub environment_identity: Vec<u8>,
    pub sensitive_values: BTreeMap<String, Vec<u8>>,
    pub json_files: BTreeMap<String, Vec<u8>>,
}

impl DiskSnapshot {
    pub fn capture(home: &Path) -> Self {
        let durable_db = durable_state_snapshot(&home.join(STATE_DB_FILE)).expect("db snapshot");
        let environment_identity =
            fs::read(home.join(ENV_IDENTITY_FILE)).expect("read environment identity");
        let sensitive_root = home.join(SENSITIVE_VALUES_DIR);
        let mut sensitive_values = BTreeMap::new();
        if sensitive_root.is_dir() {
            collect_relative_files(&sensitive_root, &sensitive_root, &mut sensitive_values);
        }
        let json_files = collect_json_files(home);
        Self {
            durable_db,
            environment_identity,
            sensitive_values,
            json_files,
        }
    }
}

pub fn assert_snapshots_equal(before: &DiskSnapshot, after: &DiskSnapshot) {
    assert_eq!(after.durable_db, before.durable_db, "durable db changed");
    assert_eq!(
        after.environment_identity, before.environment_identity,
        "environment identity changed"
    );
    assert_eq!(
        after.sensitive_values, before.sensitive_values,
        "sensitive values changed"
    );
    assert_eq!(after.json_files, before.json_files, "json files changed");
}

pub fn assert_pre_start_files(
    home: &Path,
    expected_identity: &str,
    expected_json_files: &[&str],
    expect_sensitive_values: bool,
) -> PreStartDbSummary {
    let raw_identity = fs::read_to_string(home.join(ENV_IDENTITY_FILE))
        .expect("read pre-start environment identity");
    assert_eq!(raw_identity.trim(), expected_identity);
    let present_json = collect_json_files(home);
    for file_name in expected_json_files {
        assert!(
            present_json.contains_key(*file_name),
            "missing pre-start app file {file_name}"
        );
    }
    let sensitive_root = home.join(SENSITIVE_VALUES_DIR);
    let mut sensitive = BTreeMap::new();
    if sensitive_root.is_dir() {
        collect_relative_files(&sensitive_root, &sensitive_root, &mut sensitive);
    }
    assert_eq!(
        !sensitive.is_empty(),
        expect_sensitive_values,
        "unexpected pre-start sensitive values presence"
    );
    inspect_pre_start_db(&home.join(STATE_DB_FILE)).expect("inspect pre-start database")
}

pub fn assert_pre_start_event(summary: &PreStartDbSummary, event_type: &str, needle: &str) {
    assert!(
        summary
            .event_rows
            .iter()
            .any(|(kind, payload)| kind == event_type && payload.contains(needle)),
        "missing pre-start event {event_type} containing {needle:?}"
    );
}

pub fn assert_pre_start_read_model(
    summary: &PreStartDbSummary,
    kind: &str,
    key: &str,
    needle: &str,
) {
    assert!(
        summary
            .read_model_rows
            .iter()
            .any(|(row_kind, row_key, text)| {
                row_kind == kind && row_key == key && text.contains(needle)
            }),
        "missing pre-start read model ({kind}, {key}) containing {needle:?}"
    );
}

pub fn seed_fixture(home: &Path, name: &str, with_workspace: bool) {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let server_dir = manifest_dir.join(SERVER_FIXTURES_REL).join(name);
    let app_dir = manifest_dir.join(APP_FIXTURES_REL).join(name);
    let sql = prepare_state_sql(home, &server_dir.join(STATE_SQL_FILE), with_workspace);
    execute_sql_fixture(&home.join(STATE_DB_FILE), &sql).expect("load state sql fixture");
    fs::copy(
        server_dir.join(ENV_IDENTITY_FILE),
        home.join(ENV_IDENTITY_FILE),
    )
    .expect("copy environment identity");
    let sensitive_src = server_dir.join(SENSITIVE_VALUES_DIR);
    if sensitive_src.is_dir() {
        copy_dir_all(&sensitive_src, &home.join(SENSITIVE_VALUES_DIR));
    }
    copy_json_files(&app_dir, home);
}

fn prepare_state_sql(home: &Path, sql_path: &Path, with_workspace: bool) -> String {
    let raw = fs::read_to_string(sql_path).expect("read state sql fixture");
    if !with_workspace {
        return raw;
    }
    let workspace = home.join(WORKSPACE_DIR);
    fs::create_dir_all(&workspace).expect("create fixture workspace");
    let escaped = json_escape(&workspace.to_string_lossy());
    raw.replace(WORKSPACE_PLACEHOLDER, &escaped)
}

fn json_escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\'', "''")
}

fn copy_dir_all(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create destination directory");
    for entry in fs::read_dir(src).expect("read source directory") {
        let entry = entry.expect("directory entry");
        let file_type = entry.file_type().expect("entry file type");
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_all(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("copy fixture file");
        }
    }
}

fn copy_json_files(src: &Path, dst: &Path) {
    for entry in fs::read_dir(src).expect("read app fixture directory") {
        let entry = entry.expect("app fixture entry");
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some(JSON_EXTENSION) {
            fs::copy(&path, dst.join(entry.file_name())).expect("copy app json fixture");
        }
    }
}

fn collect_relative_files(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
    for entry in fs::read_dir(dir).expect("read dir for snapshot") {
        let entry = entry.expect("snapshot dir entry");
        let path = entry.path();
        let file_type = entry.file_type().expect("snapshot entry type");
        if file_type.is_dir() {
            collect_relative_files(root, &path, out);
        } else {
            let rel = path
                .strip_prefix(root)
                .expect("relative path")
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(rel, fs::read(&path).expect("read snapshot file"));
        }
    }
}

fn collect_json_files(home: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(home).expect("read home for json snapshot") {
        let entry = entry.expect("home entry");
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some(JSON_EXTENSION) {
            let name = entry.file_name().to_string_lossy().into_owned();
            files.insert(name, fs::read(&path).expect("read json file"));
        }
    }
    files
}

fn has_tmp_files(home: &Path) -> bool {
    fs::read_dir(home)
        .expect("read home for temp files")
        .any(|entry| {
            entry
                .expect("home temp entry")
                .file_name()
                .to_string_lossy()
                .ends_with(TEMP_FILE_SUFFIX)
        })
}

fn wait_event(
    shell: &SharedShell,
    buffer: &mut Vec<ShellEvent>,
    mut done: impl FnMut(&ShellEvent) -> bool,
) -> ShellEvent {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        shell.with(|handle| buffer.extend(handle.drain_events()));
        if let Some(event) = buffer.iter().find(|event| done(event)) {
            return event.clone();
        }
        assert!(Instant::now() < deadline, "real server event timed out");
        thread::sleep(POLL_STEP);
    }
}

fn spawn_connected_shell(state_home: &Path) -> (SharedShell, ShellGuard, Vec<ShellEvent>, String) {
    let binary = find_server_binary().expect("find server binary");
    let config = LauncherConfig::new(state_home.to_path_buf());
    let launcher = LocalServerLauncher::with_binary(config, binary).expect("create launcher");
    let mut local_shell = LocalConnectionShell::new(launcher);
    local_shell.start(Duration::ZERO).expect("start shell");
    let handle = ShellHandle::spawn(local_shell, Instant::now()).expect("spawn shell worker");
    let shell = SharedShell::new(handle);
    let guard = ShellGuard(shell.clone());
    let mut events = Vec::new();
    let ShellEvent::Snapshot(snapshot) = wait_event(
        &shell,
        &mut events,
        |event| matches!(event, ShellEvent::Snapshot(s) if s.view.state == ConnectionState::Connected),
    ) else {
        unreachable!("connected snapshot");
    };
    let environment_id = snapshot
        .view
        .identity
        .clone()
        .expect("environment identity");
    (shell, guard, events, environment_id)
}

fn open_fresh_window(
    cx: &mut TestAppContext,
    state_home: &Path,
) -> (AnyWindowHandle, VisualTestContext) {
    let store = FileStateStore::new(state_home);
    let preferences = store.load_preferences();
    let saved_placement = store.load_window_placement();
    let placement = initial_placement(None, None, saved_placement, &[]);
    let theme = match preferences.appearance_mode {
        AppearanceMode::Dark => Theme::dark(),
        AppearanceMode::Light | AppearanceMode::System => Theme::light(),
    };
    let before = cx.windows().len();
    cx.update(|app| {
        app.set_global(preferences);
        app.set_global(theme);
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[before];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    support::draw(&mut visual);
    (window, visual)
}

pub struct LiveSession {
    _guard: ShellGuard,
    shell: SharedShell,
    pub window: AnyWindowHandle,
    pub visual: VisualTestContext,
    started: Instant,
    pub environment_id: String,
    catalog_live: bool,
    environment_parts: Option<Arc<EnvironmentParts>>,
    loaded_thread_id: Option<String>,
}

impl LiveSession {
    pub fn start(cx: &mut TestAppContext, state_home: &Path) -> Self {
        let (shell, guard, initial_events, environment_id) = spawn_connected_shell(state_home);
        let (window, visual) = open_fresh_window(cx, state_home);
        let mut session = Self {
            _guard: guard,
            shell,
            window,
            visual,
            started: Instant::now(),
            environment_id,
            catalog_live: false,
            environment_parts: None,
            loaded_thread_id: None,
        };
        session.apply_events(initial_events);
        session
    }

    pub fn server_display_name(&self) -> Option<&str> {
        self.environment_parts
            .as_ref()
            .and_then(|parts| parts.server_settings["display_name"].as_str())
    }

    fn record_event(&mut self, event: &ShellEvent) {
        match event {
            ShellEvent::Catalog { data, .. } if data.phase == CatalogPhase::Live => {
                self.catalog_live = true;
            }
            ShellEvent::Environment(EnvironmentViewData::Live(parts)) => {
                self.environment_parts = Some(Arc::clone(parts));
            }
            ShellEvent::Thread(Some(data))
                if data.has_projection
                    && data.environment_id.as_deref() == Some(self.environment_id.as_str()) =>
            {
                self.loaded_thread_id = Some(data.thread_id.clone());
            }
            _ => {}
        }
    }

    fn apply_events(&mut self, events: Vec<ShellEvent>) {
        let now = self.started.elapsed();
        for event in &events {
            self.record_event(event);
        }
        composer::with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            let mut changed = false;
            for event in events {
                changed |= view.apply_shell_event(event, now, cx);
            }
            view.poll_at(now, cx);
            if changed {
                cx.notify();
            }
        });
        support::draw(&mut self.visual);
    }

    pub fn pump_once(&mut self) {
        let events = self.shell.with(ShellHandle::drain_events);
        self.apply_events(events);
    }

    pub fn wait_until(&mut self, label: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            self.pump_once();
            self.assert_no_error_dialog();
            if done(self) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {label}");
            thread::sleep(POLL_STEP);
        }
    }

    pub fn wait_live_catalog_and_environment(&mut self) {
        self.wait_until("live catalog and environment", |session| {
            session.catalog_live && session.environment_parts.is_some()
        });
    }

    pub fn subscribe_thread(&self, thread_id: &str) {
        self.shell.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .set_thread(Some(thread_id.to_string()))
                .expect("subscribe thread");
        });
    }

    pub fn wait_thread_loaded(&mut self, thread_id: &str) {
        self.wait_until("thread projection loaded", |session| {
            session.loaded_thread_id.as_deref() == Some(thread_id)
        });
    }

    pub fn open_route_and_draw(&mut self, route: Route) {
        composer::with_main_view(&mut self.visual, self.window, |view, window, cx| {
            view.open_route(route, window, cx);
        });
        support::activate(&mut self.visual);
        support::draw(&mut self.visual);
    }

    pub fn flush_state_writes(&mut self, home: &Path, expected_drafts: Option<usize>) {
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            composer::with_main_view(&mut self.visual, self.window, |view, _window, cx| {
                view.poll_state_writes_due(cx);
            });
            support::draw(&mut self.visual);
            let drafts_ok = match expected_drafts {
                Some(count) => FileStateStore::new(home).load_state().drafts.len() == count,
                None => true,
            };
            if drafts_ok && !has_tmp_files(home) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for local state write flush"
            );
            thread::sleep(POLL_STEP);
        }
    }

    pub fn assert_no_rejected_or_write_notices(&mut self) {
        composer::with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            assert!(
                !view.settings_reset_problem_active(),
                "unexpected settings reset problem"
            );
            let ids = view.notice_ids(cx);
            assert!(
                !ids.iter().any(|id| id == SETTINGS_REJECTED_NOTICE_ID),
                "unexpected settings rejected notice: {ids:?}"
            );
            assert!(
                !ids.iter()
                    .any(|id| id == LOCAL_STATE_WRITE_FAILED_NOTICE_ID),
                "unexpected local state write failed notice: {ids:?}"
            );
        });
    }

    pub fn assert_no_error_dialog(&mut self) {
        self.visual.update(|_window, app| {
            for handle in app.windows() {
                assert!(
                    handle.downcast::<ErrorDialog>().is_none(),
                    "unexpected error dialog window"
                );
            }
        });
    }

    pub fn shutdown(self) {
        self.shell.shutdown();
    }
}
