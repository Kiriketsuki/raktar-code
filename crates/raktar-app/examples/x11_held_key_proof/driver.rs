//! State-home seeding, xdotool/xset wrappers, proof log parser, and store queries.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_client::{
    CheckRequestInput, CreateProjectInput, LocalAgentSettingsUpdate, ProviderStatus,
};
use raktar_store::{EventFilter, Store};

const SEED_WAIT_SECONDS: u64 = 30;
const SEED_POLL_MILLIS: u64 = 50;
const PROJECT_ID: &str = "proj-proof";
const PROJECT_TITLE: &str = "Proof";
const AGENT_NAME: &str = "Fake Agent";
const APPROVAL_PENDING_EVENT: &str = "approval_request.pending";
const APPROVAL_ENDED_EVENT: &str = "approval_request.ended";
const RUN_CREATED_EVENT: &str = "run.created";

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
    wait_seed_event(handle, "initial catalog", |event| {
        matches!(event, ShellEvent::Catalog { .. })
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

#[derive(Debug, Clone)]
pub(crate) struct TraceLine {
    pub raw: String,
    pub frame: u64,
    pub event: String,
    pub fields: BTreeMap<String, String>,
}

pub(crate) struct ProofTrace {
    path: PathBuf,
    lines: Vec<TraceLine>,
    tags: BTreeMap<String, u64>,
    current_focus: Option<u64>,
}

impl ProofTrace {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            lines: Vec::new(),
            tags: BTreeMap::new(),
            current_focus: None,
        }
    }

    pub(crate) fn refresh(&mut self) -> Result<(), String> {
        let Ok(content) = fs::read_to_string(&self.path) else {
            return Ok(());
        };
        let all: Vec<&str> = content.lines().collect();
        if all.len() <= self.lines.len() {
            return Ok(());
        }
        for raw in all.into_iter().skip(self.lines.len()) {
            let parsed = parse_trace_line(raw);
            if parsed.event == "focus_tag"
                && let (Some(tag), Some(focus)) = (
                    parsed.fields.get("tag"),
                    parsed
                        .fields
                        .get("focus")
                        .and_then(|v| v.parse::<u64>().ok()),
                )
            {
                self.tags.insert(tag.clone(), focus);
            }
            if let Some(focus) = parsed
                .fields
                .get("focus")
                .and_then(|v| v.parse::<u64>().ok())
                && matches!(
                    parsed.event.as_str(),
                    "focus_change" | "key_down" | "key_up"
                )
            {
                self.current_focus = Some(focus);
            }
            self.lines.push(parsed);
        }
        Ok(())
    }

    pub(crate) fn offset(&self) -> usize {
        self.lines.len()
    }

    pub(crate) fn lines_since(&self, start: usize) -> &[TraceLine] {
        self.lines.get(start..).unwrap_or(&[])
    }

    pub(crate) fn tag_focus(&self, tag: &str) -> Option<u64> {
        self.tags.get(tag).copied()
    }

    pub(crate) fn current_focus(&self) -> Option<u64> {
        self.current_focus
    }
}

fn parse_trace_line(raw: &str) -> TraceLine {
    let mut fields = BTreeMap::new();
    for token in raw.split_whitespace() {
        if let Some((key, value)) = token.split_once('=') {
            fields.insert(key.to_string(), value.to_string());
        }
    }
    let frame = fields
        .get("frame")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let event = fields.get("event").cloned().unwrap_or_default();
    TraceLine {
        raw: raw.to_string(),
        frame,
        event,
        fields,
    }
}

pub(crate) struct StoreCounts {
    db_path: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct StoreSnapshot {
    pub approvals_pending: usize,
    pub approvals_ended: usize,
    pub runs_created: usize,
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
        let ended_payloads: Vec<String> = ended_events
            .into_iter()
            .map(|event| summarize_ended_payload(&event.payload))
            .collect();
        Ok(StoreSnapshot {
            approvals_pending: pending,
            approvals_ended: ended_payloads.len(),
            runs_created: runs,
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
