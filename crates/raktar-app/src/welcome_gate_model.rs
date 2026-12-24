//! Pure state machine of the welcome gate of spec 07 B16 to B26, B51, B52 and E13 to E15.

use std::time::Duration;

use raktar_client::{CatalogPhase, ProviderRecord, ProviderStatus, SignInStatus};
use serde_json::Value;

use crate::project_path::{PathPlatform, normalize_for_compare};
use crate::providers_form_rows::record_is_checking;
use crate::welcome_gate_texts;

pub const CONNECTION_RECOVERY_DELAY: Duration = Duration::from_secs(4);
pub const AGENT_TEXT_MAX_CHARS: usize = 120;
const ELLIPSIS: &str = "...";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalSettingsState {
    Reading,
    Ready,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WelcomeAgentSettings {
    pub display_name: Option<String>,
    pub enabled: bool,
}

impl Default for WelcomeAgentSettings {
    fn default() -> Self {
        Self {
            display_name: None,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WelcomeProject {
    pub project_id: String,
    pub workspace_root: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WelcomeThread {
    pub thread_id: String,
    pub project_id: String,
    pub has_user_message: bool,
    pub has_run_or_active_work: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WelcomeStartupReport {
    pub start_folder: String,
    pub startup_project: Option<String>,
    pub startup_project_created: Option<bool>,
    pub startup_thread: Option<String>,
    pub startup_thread_created: Option<bool>,
}

impl WelcomeStartupReport {
    pub fn from_value(value: &Value) -> Option<Self> {
        let start_folder = value.get("start_folder")?.as_str()?.to_string();
        Some(Self {
            start_folder,
            startup_project: optional_text(value, "startup_project")?,
            startup_project_created: optional_bool(value, "startup_project_created")?,
            startup_thread: optional_text(value, "startup_thread")?,
            startup_thread_created: optional_bool(value, "startup_thread_created")?,
        })
    }
}

fn optional_text(value: &Value, name: &str) -> Option<Option<String>> {
    match value.get(name) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        Some(_) => None,
    }
}

fn optional_bool(value: &Value, name: &str) -> Option<Option<bool>> {
    match value.get(name) {
        None | Some(Value::Null) => Some(None),
        Some(Value::Bool(flag)) => Some(Some(*flag)),
        Some(_) => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WelcomeAgentStatus {
    Checking,
    Ready,
    Warning,
    Error,
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WelcomeGateParts {
    pub agent_name: String,
    pub agent_status: WelcomeAgentStatus,
    pub message: Option<String>,
    pub version: Option<String>,
    pub sign_in_status: SignInStatus,
    pub checking_note_visible: bool,
    pub open_providers_visible: bool,
    pub start_without_agent_visible: bool,
    pub primary_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WelcomeOutput {
    Pending,
    Gate(WelcomeGateParts),
    RecoveryRetry { retry_enabled: bool },
    RecoveryReload,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WelcomeEvent {
    LocalSettings(LocalSettingsState),
    Catalog {
        connection: u64,
        phase: CatalogPhase,
        projects: Vec<WelcomeProject>,
        threads: Vec<WelcomeThread>,
    },
    EnvironmentLive {
        connection: u64,
        live: bool,
    },
    StartupReport {
        connection: u64,
        report: Option<WelcomeStartupReport>,
    },
    Agent {
        settings: WelcomeAgentSettings,
        record: Option<ProviderRecord>,
    },
    RouteHome(bool),
    SettingsScreenOpen(bool),
    Retry,
    Reload,
    Start,
    StartWithoutAgent,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct WelcomeConnectionFacts {
    connection: u64,
    catalog_live: bool,
    projects: Vec<WelcomeProject>,
    threads: Vec<WelcomeThread>,
    environment_live: bool,
    startup_report: Option<WelcomeStartupReport>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WelcomeGateModel {
    local_settings: LocalSettingsState,
    retrying_local_settings: bool,
    facts: WelcomeConnectionFacts,
    agent_settings: WelcomeAgentSettings,
    provider_record: Option<ProviderRecord>,
    route_home: bool,
    settings_open: bool,
    finished: bool,
    settings_ready_at: Option<Duration>,
}

impl Default for WelcomeGateModel {
    fn default() -> Self {
        Self {
            local_settings: LocalSettingsState::Reading,
            retrying_local_settings: false,
            facts: WelcomeConnectionFacts::default(),
            agent_settings: WelcomeAgentSettings::default(),
            provider_record: None,
            route_home: true,
            settings_open: false,
            finished: false,
            settings_ready_at: None,
        }
    }
}

impl WelcomeGateModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn apply(mut self, event: WelcomeEvent, now: Duration) -> Self {
        match event {
            WelcomeEvent::LocalSettings(state) => self = self.with_local_settings(state, now),
            WelcomeEvent::Catalog {
                connection,
                phase,
                projects,
                threads,
            } => self = self.with_catalog(connection, phase, projects, threads),
            WelcomeEvent::EnvironmentLive { connection, live } => {
                if connection == self.facts.connection {
                    self.facts.environment_live |= live;
                }
            }
            WelcomeEvent::StartupReport { connection, report } => {
                if connection == self.facts.connection {
                    self.facts.startup_report = report;
                }
            }
            WelcomeEvent::Agent { settings, record } => {
                self.agent_settings = settings;
                self.provider_record = record;
            }
            WelcomeEvent::RouteHome(home) => self.route_home = home,
            WelcomeEvent::SettingsScreenOpen(open) => self.settings_open = open,
            WelcomeEvent::Retry => self = self.retry(now),
            WelcomeEvent::Reload => self = self.reload(now),
            WelcomeEvent::Start => self = self.start(now),
            WelcomeEvent::StartWithoutAgent => self = self.start_without_agent(),
        }
        self
    }

    pub fn apply_in_place(&mut self, event: WelcomeEvent, now: Duration) {
        let next = std::mem::take(self).apply(event, now);
        *self = next;
    }

    fn with_local_settings(mut self, state: LocalSettingsState, now: Duration) -> Self {
        if state != LocalSettingsState::Reading {
            self.retrying_local_settings = false;
        }
        if state == LocalSettingsState::Ready {
            if self.local_settings != LocalSettingsState::Ready {
                self.settings_ready_at = Some(now);
            }
        } else {
            self.settings_ready_at = None;
        }
        self.local_settings = state;
        self
    }

    fn with_catalog(
        mut self,
        connection: u64,
        phase: CatalogPhase,
        projects: Vec<WelcomeProject>,
        threads: Vec<WelcomeThread>,
    ) -> Self {
        if connection != self.facts.connection {
            return self;
        }
        self.facts.projects = projects;
        self.facts.threads = threads;
        if phase == CatalogPhase::Live {
            self.facts.catalog_live = true;
        }
        self
    }

    fn retry(mut self, now: Duration) -> Self {
        let enabled = matches!(
            self.output(now),
            WelcomeOutput::RecoveryRetry {
                retry_enabled: true
            }
        );
        if enabled {
            self.begin_local_read(true);
        }
        self
    }

    fn reload(mut self, now: Duration) -> Self {
        if matches!(self.output(now), WelcomeOutput::RecoveryReload) {
            self.facts = WelcomeConnectionFacts {
                connection: self.facts.connection.saturating_add(1),
                ..WelcomeConnectionFacts::default()
            };
            self.begin_local_read(false);
        }
        self
    }

    fn begin_local_read(&mut self, retrying: bool) {
        self.local_settings = LocalSettingsState::Reading;
        self.retrying_local_settings = retrying;
        self.settings_ready_at = None;
    }

    fn start(mut self, now: Duration) -> Self {
        if let WelcomeOutput::Gate(parts) = self.output(now)
            && parts.primary_enabled
        {
            self.finished = true;
        }
        self
    }

    fn start_without_agent(mut self) -> Self {
        if !self.finished && self.route_home && !self.provider_ready() {
            self.finished = true;
        }
        self
    }

    pub fn decide(&mut self, now: Duration) -> WelcomeOutput {
        if self.finished {
            return WelcomeOutput::Skipped;
        }
        let output = self.output(now);
        if matches!(output, WelcomeOutput::Skipped)
            && self.route_home
            && !self.settings_open
            && self.local_settings == LocalSettingsState::Ready
            && self.facts_complete()
            && !self.workspace_needs_setup()
        {
            self.finished = true;
        }
        output
    }

    pub const fn needs_fact_sync(&self) -> bool {
        !self.finished
    }

    pub const fn connection(&self) -> u64 {
        self.facts.connection
    }

    pub const fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn output(&self, now: Duration) -> WelcomeOutput {
        if !self.route_home || self.finished || self.settings_open {
            return WelcomeOutput::Skipped;
        }
        match self.local_settings {
            LocalSettingsState::Reading => {
                if self.retrying_local_settings {
                    return WelcomeOutput::RecoveryRetry {
                        retry_enabled: false,
                    };
                }
                return WelcomeOutput::Pending;
            }
            LocalSettingsState::Failed => {
                return WelcomeOutput::RecoveryRetry {
                    retry_enabled: !self.retrying_local_settings,
                };
            }
            LocalSettingsState::Ready => {}
        }
        if !self.facts_complete() {
            if self.connection_deadline_passed(now) {
                return WelcomeOutput::RecoveryReload;
            }
            return WelcomeOutput::Pending;
        }
        if self.workspace_needs_setup() {
            WelcomeOutput::Gate(self.gate_parts())
        } else {
            WelcomeOutput::Skipped
        }
    }

    pub const fn local_settings_state(&self) -> LocalSettingsState {
        self.local_settings
    }

    fn facts_complete(&self) -> bool {
        self.facts.catalog_live
            && self.facts.environment_live
            && self.facts.startup_report.is_some()
    }

    fn connection_deadline_passed(&self, now: Duration) -> bool {
        self.settings_ready_at
            .is_some_and(|ready_at| now.saturating_sub(ready_at) >= CONNECTION_RECOVERY_DELAY)
    }

    fn provider_ready(&self) -> bool {
        self.provider_record
            .as_ref()
            .is_some_and(|record| record.status == ProviderStatus::Ready)
    }

    fn gate_parts(&self) -> WelcomeGateParts {
        let record = self.provider_record.as_ref();
        let checking = record.is_none_or(record_is_checking);
        let agent_status = if checking {
            WelcomeAgentStatus::Checking
        } else {
            match record.map(|record| record.status) {
                Some(ProviderStatus::Ready) => WelcomeAgentStatus::Ready,
                Some(ProviderStatus::Warning) => WelcomeAgentStatus::Warning,
                Some(ProviderStatus::Error) => WelcomeAgentStatus::Error,
                Some(ProviderStatus::Disabled) => WelcomeAgentStatus::Disabled,
                None => WelcomeAgentStatus::Checking,
            }
        };
        let ready = agent_status == WelcomeAgentStatus::Ready;
        let message = record
            .and_then(|record| record.message.as_deref())
            .and_then(cut_agent_text);
        let version = record
            .and_then(|record| record.version.as_deref())
            .and_then(cut_agent_text);
        let sign_in_status = record
            .map(|record| record.sign_in_status)
            .unwrap_or(SignInStatus::Unknown);
        WelcomeGateParts {
            agent_name: agent_name(&self.agent_settings),
            agent_status,
            message,
            version,
            sign_in_status,
            checking_note_visible: checking,
            open_providers_visible: self.agent_settings.enabled && !ready,
            start_without_agent_visible: !ready,
            primary_enabled: ready,
        }
    }

    fn workspace_needs_setup(&self) -> bool {
        let Some(report) = self.facts.startup_report.as_ref() else {
            return false;
        };
        let startup_project = self.valid_startup_project(report);
        let projects_ok = self
            .facts
            .projects
            .iter()
            .all(|project| startup_project.is_some_and(|id| id == project.project_id.as_str()));
        if !projects_ok {
            return false;
        }
        let startup_thread = self.valid_startup_thread(report, startup_project);
        self.facts
            .threads
            .iter()
            .all(|thread| startup_thread.is_some_and(|id| id == thread.thread_id.as_str()))
    }

    fn valid_startup_project<'a>(&'a self, report: &'a WelcomeStartupReport) -> Option<&'a str> {
        if report.startup_project_created != Some(true) {
            return None;
        }
        let startup_project = report.startup_project.as_deref()?;
        let project = self
            .facts
            .projects
            .iter()
            .find(|project| project.project_id == startup_project)?;
        if roots_match(&project.workspace_root, &report.start_folder) {
            Some(startup_project)
        } else {
            None
        }
    }

    fn valid_startup_thread<'a>(
        &'a self,
        report: &'a WelcomeStartupReport,
        startup_project: Option<&str>,
    ) -> Option<&'a str> {
        if report.startup_thread_created != Some(true) {
            return None;
        }
        let startup_thread = report.startup_thread.as_deref()?;
        let startup_project = startup_project?;
        let thread = self
            .facts
            .threads
            .iter()
            .find(|thread| thread.thread_id == startup_thread)?;
        let unused = !thread.has_user_message && !thread.has_run_or_active_work;
        if unused && thread.project_id == startup_project {
            Some(startup_thread)
        } else {
            None
        }
    }
}

fn roots_match(left: &str, right: &str) -> bool {
    let platform = PathPlatform::current();
    let left_normalized = normalize_for_compare(left, platform, None, None);
    let right_normalized = normalize_for_compare(right, platform, None, None);
    left_normalized.is_some() && left_normalized == right_normalized
}

fn agent_name(settings: &WelcomeAgentSettings) -> String {
    match settings.display_name.as_deref().map(str::trim) {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => welcome_gate_texts::DEFAULT_AGENT_NAME.to_string(),
    }
}

fn cut_agent_text(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    if text.chars().count() <= AGENT_TEXT_MAX_CHARS {
        return Some(text.to_string());
    }
    let mut cut: String = text.chars().take(AGENT_TEXT_MAX_CHARS).collect();
    cut.push_str(ELLIPSIS);
    Some(cut)
}

#[cfg(test)]
#[path = "welcome_gate_model_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "welcome_gate_connection_tests.rs"]
mod connection_tests;
