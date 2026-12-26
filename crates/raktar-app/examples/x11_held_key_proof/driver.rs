//! State-home seeding, xdotool/xset wrappers, drafts reader, and store queries.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_client::{
    CheckRequestInput, ConnectionState, CreateProjectInput, LocalAgentSettingsUpdate,
    ProviderStatus,
};
use raktar_store::{EventFilter, Store};
use serde_json::Value;

const SEED_WAIT_SECONDS: u64 = 30;
const SEED_POLL_MILLIS: u64 = 50;
const PROJECT_ID: &str = "proj-proof";
const PROJECT_TITLE: &str = "Proof";
const AGENT_NAME: &str = "Fake Agent";
const APPROVAL_PENDING_EVENT: &str = "approval_request.pending";
const APPROVAL_ENDED_EVENT: &str = "approval_request.ended";
const RUN_CREATED_EVENT: &str = "run.created";
const ACTIVITY_ITEM_EVENT: &str = "activity_item.changed";
const DEFAULT_TAB_KEYCODE: u32 = 23;

pub(crate) fn seed_state_home(
    server_bin: &Path,
    fake_agent_bin: &Path,
    state_home: &Path,
    project_dir: &Path,
) -> Result<(), String> {
    let config = LauncherConfig::new(state_home.to_path_buf());
    let launcher = LocalServerLauncher::with_binary(config, server_bin.to_path_buf())
        .map_err(|err| format!("launcher init: {}", err.message()))?;
    let mut shell = LocalConnectionShell::new(launcher);
    shell
        .start(Duration::ZERO)
        .map_err(|err| format!("seed server start: {}", err.message()))?;
    let handle = ShellHandle::spawn(shell, Instant::now())
        .map_err(|err| format!("seed worker spawn: {}", err.message()))?;

    let result = run_seed_commands(&handle, fake_agent_bin, project_dir);
    let stop_result = handle
        .shutdown()
        .map_err(|err| format!("seed worker shutdown: {}", err.message()));
    result?;
    stop_result
}

fn run_seed_commands(
    handle: &ShellHandle,
    fake_agent_bin: &Path,
    project_dir: &Path,
) -> Result<(), String> {
    wait_seed_event(handle, "connected snapshot", |event| {
        matches!(
            event,
            ShellEvent::Snapshot(s)
                if s.view.state == ConnectionState::Connected && s.view.identity.is_some()
        )
    })?;
    seed_provider(handle, fake_agent_bin)?;
    seed_project(handle, project_dir)
}

fn seed_provider(handle: &ShellHandle, fake_agent_bin: &Path) -> Result<(), String> {
    let settings = LocalAgentSettingsUpdate {
        enabled: true,
        display_name: Some(AGENT_NAME.to_string()),
        executable: fake_agent_bin.to_string_lossy().to_string(),
        arguments: vec![
            "--turn-script".to_string(),
            "full".to_string(),
            "--models".to_string(),
            "model-a=Alpha".to_string(),
        ],
        environment_variables: Vec::new(),
    };
    handle
        .for_identity(handle.live_connection().1)
        .start_local_agent_settings_update("seed-settings".to_string(), settings)
        .map_err(|err| format!("send settings: {}", err.message()))?;
    wait_seed_event(handle, "settings saved", |event| {
        matches!(
            event,
            ShellEvent::LocalAgentSettingsUpdate {
                command_id,
                result: Ok(_),
            } if command_id == "seed-settings"
        )
    })?;
    handle
        .for_identity(handle.live_connection().1)
        .request_check(
            "seed-check".to_string(),
            CheckRequestInput { provider_id: None },
        )
        .map_err(|err| format!("send check: {}", err.message()))?;
    wait_seed_event(handle, "provider check", |event| match event {
        ShellEvent::CheckRequest {
            command_id,
            result: Ok(reply),
        } if command_id == "seed-check" => reply
            .provider_records
            .iter()
            .any(|record| record.status == ProviderStatus::Ready),
        _ => false,
    })
}

fn seed_project(handle: &ShellHandle, project_dir: &Path) -> Result<(), String> {
    let project = CreateProjectInput {
        project_id: PROJECT_ID.to_string(),
        title: PROJECT_TITLE.to_string(),
        workspace_root: project_dir.to_string_lossy().to_string(),
        create_folder: false,
    };
    handle
        .for_identity(handle.live_connection().1)
        .start_project_create("seed-project".to_string(), project)
        .map_err(|err| format!("send project create: {}", err.message()))?;
    wait_seed_event(handle, "project created", |event| {
        matches!(
            event,
            ShellEvent::ProjectCreate {
                command_id,
                result: Ok(_),
            } if command_id == "seed-project"
        )
    })
}

fn wait_seed_event<F>(handle: &ShellHandle, label: &str, mut predicate: F) -> Result<(), String>
where
    F: FnMut(&ShellEvent) -> bool,
{
    let deadline = Instant::now() + Duration::from_secs(SEED_WAIT_SECONDS);
    while Instant::now() < deadline {
        for event in handle.drain_events() {
            if let ShellEvent::Error(err) = &event {
                return Err(format!("seed error during {label}: {}", err.message()));
            }
            if predicate(&event) {
                return Ok(());
            }
        }
        thread::sleep(Duration::from_millis(SEED_POLL_MILLIS));
    }
    Err(format!("timed out waiting for {label}"))
}

pub(crate) struct X11Driver {
    display: String,
}

impl X11Driver {
    pub(crate) fn new(display: String) -> Self {
        Self { display }
    }

    pub(crate) fn enable_auto_repeat(&self) -> Result<(), String> {
        self.run_cmd("xset", &["r", "on"]).map(|_| ())
    }

    pub(crate) fn query_xset(&self) -> Result<String, String> {
        self.run_cmd("xset", &["q"])
    }

    pub(crate) fn tab_keycode(&self) -> Result<u32, String> {
        let output = self.run_cmd("xmodmap", &["-pke"])?;
        for line in output.lines() {
            let mut parts = line.split_whitespace();
            if parts.next() != Some("keycode") {
                continue;
            }
            let Some(code_text) = parts.next() else {
                continue;
            };
            if parts.next() != Some("=") {
                continue;
            }
            if parts.any(|sym| sym == "Tab") {
                return code_text
                    .parse::<u32>()
                    .map_err(|err| format!("parse Tab keycode {code_text:?}: {err}"));
            }
        }
        Ok(DEFAULT_TAB_KEYCODE)
    }

    pub(crate) fn set_key_repeat(&self, keycode: u32, enabled: bool) -> Result<(), String> {
        let flag = if enabled { "r" } else { "-r" };
        let code = keycode.to_string();
        self.run_cmd("xset", &[flag, &code]).map(|_| ())
    }

    pub(crate) fn find_window_for_pid(&self, pid: u32) -> Result<Option<String>, String> {
        let output = Command::new("xdotool")
            .env("DISPLAY", &self.display)
            .args(["search", "--onlyvisible", "--pid", &pid.to_string()])
            .output()
            .map_err(|err| format!("run xdotool search: {err}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        Ok(stdout
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(str::to_string))
    }

    pub(crate) fn activate_window(&self, win_id: &str) -> Result<(), String> {
        self.run_cmd("xdotool", &["windowactivate", "--sync", win_id])
            .map(|_| ())
    }

    pub(crate) fn key(&self, name: &str) -> Result<(), String> {
        self.run_cmd("xdotool", &["key", name]).map(|_| ())
    }

    pub(crate) fn keydown(&self, name: &str) -> Result<(), String> {
        self.run_cmd("xdotool", &["keydown", name]).map(|_| ())
    }

    pub(crate) fn keyup(&self, name: &str) -> Result<(), String> {
        self.run_cmd("xdotool", &["keyup", name]).map(|_| ())
    }

    pub(crate) fn type_text(&self, text: &str) -> Result<(), String> {
        self.run_cmd("xdotool", &["type", "--delay", "20", text])
            .map(|_| ())
    }

    fn run_cmd(&self, program: &str, args: &[&str]) -> Result<String, String> {
        let output = Command::new(program)
            .env("DISPLAY", &self.display)
            .args(args)
            .output()
            .map_err(|err| format!("spawn {program}: {err}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("{program} {:?} failed: {stderr}", args));
        }
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct DraftEntry {
    pub text: String,
    pub permission_mode: Option<String>,
}

pub(crate) fn read_latest_draft(state_home: &Path) -> Result<Option<DraftEntry>, String> {
    let path = state_home.join("drafts.json");
    let content = match fs::read_to_string(&path) {
        Ok(content) => content,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("read drafts.json: {err}")),
    };
    let parsed: Value =
        serde_json::from_str(&content).map_err(|err| format!("parse drafts.json: {err}"))?;
    let Some(map) = parsed.as_object() else {
        return Ok(None);
    };
    let mut best: Option<(i64, DraftEntry)> = None;
    for value in map.values() {
        let created = value
            .get("created_at_ms")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let text = value
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let permission_mode = value
            .get("permission_mode")
            .and_then(Value::as_str)
            .map(str::to_string);
        if best.as_ref().is_none_or(|(prev, _)| created >= *prev) {
            best = Some((
                created,
                DraftEntry {
                    text,
                    permission_mode,
                },
            ));
        }
    }
    Ok(best.map(|(_, entry)| entry))
}

pub(crate) struct StoreCounts {
    db_path: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct StoreSnapshot {
    pub approvals_pending: usize,
    pub approvals_ended: usize,
    pub runs_created: usize,
    pub user_messages: usize,
    pub ended_payloads: Vec<String>,
}

impl StoreCounts {
    pub(crate) fn new(db_path: PathBuf) -> Self {
        Self { db_path }
    }

    pub(crate) fn snapshot(&self) -> Result<StoreSnapshot, String> {
        let store = Store::open(&self.db_path)
            .map_err(|err| format!("open state db: {}", err.message()))?;
        let pending = count_event(&store, APPROVAL_PENDING_EVENT)?;
        let ended_events = store
            .read_events(&EventFilter {
                event_type: Some(APPROVAL_ENDED_EVENT.to_string()),
                ..EventFilter::default()
            })
            .map_err(|err| format!("read ended approvals: {}", err.message()))?;
        let runs = count_event(&store, RUN_CREATED_EVENT)?;
        let activity = store
            .read_events(&EventFilter {
                event_type: Some(ACTIVITY_ITEM_EVENT.to_string()),
                ..EventFilter::default()
            })
            .map_err(|err| format!("read activity items: {}", err.message()))?;
        let user_messages = activity
            .iter()
            .filter(|event| event.payload.contains("\"user\""))
            .count();
        let ended_payloads: Vec<String> = ended_events
            .into_iter()
            .map(|event| summarize_ended_payload(&event.payload))
            .collect();
        Ok(StoreSnapshot {
            approvals_pending: pending,
            approvals_ended: ended_payloads.len(),
            runs_created: runs,
            user_messages,
            ended_payloads,
        })
    }
}

fn count_event(store: &Store, event_type: &str) -> Result<usize, String> {
    let events = store
        .read_events(&EventFilter {
            event_type: Some(event_type.to_string()),
            ..EventFilter::default()
        })
        .map_err(|err| format!("read {event_type}: {}", err.message()))?;
    Ok(events.len())
}

fn summarize_ended_payload(payload: &str) -> String {
    if payload.contains("approve") {
        "approve".to_string()
    } else if payload.contains("decline") {
        "decline".to_string()
    } else if payload.contains("cancelled") {
        "cancelled".to_string()
    } else {
        "other".to_string()
    }
}
