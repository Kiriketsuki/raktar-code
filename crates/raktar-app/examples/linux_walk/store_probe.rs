//! Read-only state.db, preference file, log and clipboard checks for linux_walk.

use std::fs;
use std::path::Path;

use raktar_app::preferences::{ClockFormat, DevicePreferences};
use raktar_store::Store;
use serde_json::Value;

use crate::rkm_parse::parse_rkm_record;

const STATE_DB_FILE: &str = "state.db";
const KIND_PROJECT: &str = "project";
const KIND_THREAD: &str = "thread";
const KIND_RUN: &str = "run";
const KIND_APPROVAL: &str = "approval_request";
const KIND_ACTIVITY: &str = "activity_item";
const KIND_AGENT_SETTINGS: &str = "local_agent_settings";
const KIND_PROVIDER_RECORD: &str = "provider_record";
const ANSWER_SNIPPET: &str = "This answer shows";
const ANSWER_LINK: &str = "https://example.com";
const WAIT_SNIPPET: &str = "Waiting for the stop.";
const DISALLOWED_SCHEMES: [&str; 4] = ["file:", "mailto:", "javascript:", "data:"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectFact {
    pub workspace_root: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadFact {
    pub permission_mode: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunFact {
    pub status: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalFact {
    pub state: String,
    pub decision: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageFact {
    pub role: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentSettingsFact {
    pub enabled: bool,
    pub executable: String,
    pub arguments: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderRecordFact {
    pub status: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoreSnapshot {
    pub projects: Vec<ProjectFact>,
    pub threads: Vec<ThreadFact>,
    pub runs: Vec<RunFact>,
    pub approvals: Vec<ApprovalFact>,
    pub messages: Vec<MessageFact>,
    pub agent_settings: Vec<AgentSettingsFact>,
    pub provider_records: Vec<ProviderRecordFact>,
}

pub fn parse_rkm_row(kind: &str, key: &str, record_text: &str) -> Result<Value, String> {
    parse_rkm_record(record_text).map_err(|err| format!("broken rkm1 row {kind}/{key}: {err}"))
}

/// Read the current read-model snapshot from state.db inside state_home.
pub fn read_store_snapshot(state_home: &Path) -> Result<StoreSnapshot, String> {
    let db_path = state_home.join(STATE_DB_FILE);
    if !db_path.is_file() {
        return Err(format!("missing {}", db_path.display()));
    }
    let store = Store::open(&db_path).map_err(|err| format!("open state.db: {err}"))?;
    let mut snap = StoreSnapshot::default();
    for row in store
        .read_model_rows(KIND_PROJECT)
        .map_err(|err| format!("read projects: {err}"))?
    {
        let val = parse_rkm_row(&row.kind, &row.key, &row.record_text)?;
        snap.projects.push(parse_project(&val));
    }
    for row in store
        .read_model_rows(KIND_THREAD)
        .map_err(|err| format!("read threads: {err}"))?
    {
        let val = parse_rkm_row(&row.kind, &row.key, &row.record_text)?;
        snap.threads.push(parse_thread(&val));
    }
    load_runs_and_items(&store, &mut snap)?;
    load_provider_state(&store, &mut snap)?;
    Ok(snap)
}

fn load_runs_and_items(store: &Store, snap: &mut StoreSnapshot) -> Result<(), String> {
    for row in store
        .read_model_rows(KIND_RUN)
        .map_err(|err| format!("read runs: {err}"))?
    {
        let val = parse_rkm_row(&row.kind, &row.key, &row.record_text)?;
        snap.runs.push(parse_run(&val));
    }
    for row in store
        .read_model_rows(KIND_APPROVAL)
        .map_err(|err| format!("read approvals: {err}"))?
    {
        let val = parse_rkm_row(&row.kind, &row.key, &row.record_text)?;
        snap.approvals.push(parse_approval(&val));
    }
    for row in store
        .read_model_rows(KIND_ACTIVITY)
        .map_err(|err| format!("read activity items: {err}"))?
    {
        let val = parse_rkm_row(&row.kind, &row.key, &row.record_text)?;
        if let Some(msg) = parse_message(&val) {
            snap.messages.push(msg);
        }
    }
    Ok(())
}

fn load_provider_state(store: &Store, snap: &mut StoreSnapshot) -> Result<(), String> {
    for row in store
        .read_model_rows(KIND_AGENT_SETTINGS)
        .map_err(|err| format!("read agent settings: {err}"))?
    {
        let val = parse_rkm_row(&row.kind, &row.key, &row.record_text)?;
        snap.agent_settings.push(parse_agent_settings(&val));
    }
    for row in store
        .read_model_rows(KIND_PROVIDER_RECORD)
        .map_err(|err| format!("read provider records: {err}"))?
    {
        let val = parse_rkm_row(&row.kind, &row.key, &row.record_text)?;
        snap.provider_records.push(parse_provider_record(&val));
    }
    Ok(())
}

fn str_field(val: &Value, key: &str) -> String {
    val.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn opt_str_field(val: &Value, key: &str) -> Option<String> {
    match val.get(key) {
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Object(obj)) if obj.get("tag").and_then(Value::as_str) == Some("some") => obj
            .get("value")
            .and_then(Value::as_str)
            .map(ToString::to_string),
        _ => None,
    }
}

fn parse_project(val: &Value) -> ProjectFact {
    ProjectFact {
        workspace_root: str_field(val, "workspace_root"),
    }
}

fn parse_thread(val: &Value) -> ThreadFact {
    ThreadFact {
        permission_mode: str_field(val, "permission_mode"),
    }
}

fn parse_run(val: &Value) -> RunFact {
    RunFact {
        status: str_field(val, "status"),
    }
}

fn parse_approval(val: &Value) -> ApprovalFact {
    ApprovalFact {
        state: str_field(val, "state"),
        decision: opt_str_field(val, "approval_decision"),
    }
}

fn parse_message(val: &Value) -> Option<MessageFact> {
    if str_field(val, "type") != "message" {
        return None;
    }
    let body = val.get("body")?;
    Some(MessageFact {
        role: str_field(body, "role"),
        text: str_field(body, "text"),
    })
}

fn parse_agent_settings(val: &Value) -> AgentSettingsFact {
    let arguments = val
        .get("arguments")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default();
    AgentSettingsFact {
        enabled: val.get("enabled").and_then(Value::as_bool).unwrap_or(false),
        executable: str_field(val, "executable"),
        arguments,
    }
}

fn parse_provider_record(val: &Value) -> ProviderRecordFact {
    let status = val
        .get("status")
        .and_then(|entry| match entry {
            Value::String(s) => Some(s.clone()),
            Value::Object(obj) => obj
                .get("tag")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            _ => None,
        })
        .unwrap_or_default();
    ProviderRecordFact { status }
}

pub fn check_agent_ready(
    snap: &StoreSnapshot,
    expected_exec: &str,
    expected_arg: &str,
) -> Result<(), String> {
    let settings = snap
        .agent_settings
        .first()
        .ok_or_else(|| "no local_agent_settings row yet".to_string())?;
    if !settings.enabled {
        return Err("local agent is not enabled".to_string());
    }
    if settings.executable != expected_exec {
        return Err(format!(
            "executable '{}' != expected '{expected_exec}'",
            settings.executable
        ));
    }
    if !expected_arg.is_empty() && !settings.arguments.iter().any(|arg| arg == expected_arg) {
        return Err(format!(
            "arguments {:?} missing '{expected_arg}'",
            settings.arguments
        ));
    }
    let ready = snap
        .provider_records
        .iter()
        .any(|rec| rec.status.eq_ignore_ascii_case("ready"));
    if !ready {
        return Err(format!(
            "provider not ready yet: {:?}",
            snap.provider_records
        ));
    }
    Ok(())
}

pub fn check_project_added(snap: &StoreSnapshot, expected_root: &str) -> Result<(), String> {
    let found = snap
        .projects
        .iter()
        .any(|proj| proj.workspace_root == expected_root);
    if !found {
        return Err(format!(
            "project with workspace_root '{expected_root}' not found in {:?}",
            snap.projects
        ));
    }
    Ok(())
}

pub fn check_answer_completed(snap: &StoreSnapshot) -> Result<(), String> {
    if snap.threads.is_empty() {
        return Err("no thread created yet".to_string());
    }
    let completed = snap.runs.iter().any(|run| run.status == "completed");
    if !completed {
        return Err(format!("no completed run yet: {:?}", snap.runs));
    }
    let has_answer = snap.messages.iter().any(|msg| {
        msg.role == "assistant"
            && msg.text.contains(ANSWER_SNIPPET)
            && msg.text.contains(ANSWER_LINK)
    });
    if !has_answer {
        return Err("assistant answer text with web link not found yet".to_string());
    }
    Ok(())
}

pub fn check_permission_mode(snap: &StoreSnapshot, expected_mode: &str) -> Result<(), String> {
    let matched = snap
        .threads
        .iter()
        .any(|thread| thread.permission_mode == expected_mode);
    if !matched {
        return Err(format!(
            "no thread has permission_mode '{expected_mode}': {:?}",
            snap.threads
        ));
    }
    Ok(())
}

pub fn check_pending_approval(snap: &StoreSnapshot, min_count: usize) -> Result<(), String> {
    if snap.approvals.len() < min_count {
        return Err(format!(
            "approval count {} < expected {min_count}",
            snap.approvals.len()
        ));
    }
    let pending = snap.approvals.iter().any(|req| req.state == "pending");
    if !pending {
        return Err(format!("no pending approval request: {:?}", snap.approvals));
    }
    Ok(())
}

pub fn check_approval_resolved(
    snap: &StoreSnapshot,
    expected_decision: &str,
    expected_reply: &str,
    min_completed_runs: usize,
) -> Result<(), String> {
    let resolved = snap
        .approvals
        .iter()
        .any(|req| req.state == "resolved" && req.decision.as_deref() == Some(expected_decision));
    if !resolved {
        return Err(format!(
            "no resolved approval with decision '{expected_decision}': {:?}",
            snap.approvals
        ));
    }
    let completed_runs = snap
        .runs
        .iter()
        .filter(|run| run.status == "completed")
        .count();
    if completed_runs < min_completed_runs {
        return Err(format!(
            "completed runs {completed_runs} < expected {min_completed_runs}"
        ));
    }
    let has_reply = snap
        .messages
        .iter()
        .any(|msg| msg.role == "assistant" && msg.text.contains(expected_reply));
    if !has_reply {
        return Err(format!("assistant reply '{expected_reply}' not found yet"));
    }
    Ok(())
}

pub fn check_run_waiting(snap: &StoreSnapshot, min_runs: usize) -> Result<(), String> {
    if snap.runs.len() < min_runs {
        return Err(format!("run count {} < {min_runs}", snap.runs.len()));
    }
    let active = snap
        .runs
        .iter()
        .any(|run| run.status == "running" || run.status == "starting");
    let has_wait_text = snap
        .messages
        .iter()
        .any(|msg| msg.role == "assistant" && msg.text.contains(WAIT_SNIPPET));
    if !active || !has_wait_text {
        return Err(format!(
            "wait run not active yet (active={active}, wait_text={has_wait_text}, runs={:?})",
            snap.runs
        ));
    }
    Ok(())
}

pub fn check_run_stopped(snap: &StoreSnapshot, min_runs: usize) -> Result<(), String> {
    if snap.runs.len() < min_runs {
        return Err(format!("run count {} < {min_runs}", snap.runs.len()));
    }
    let stopped = snap
        .runs
        .iter()
        .any(|run| run.status == "interrupted" || run.status == "cancelled");
    if !stopped {
        return Err(format!(
            "no interrupted or cancelled run yet: {:?}",
            snap.runs
        ));
    }
    Ok(())
}

pub fn check_device_preferences_json(raw: &str, expected_clock: ClockFormat) -> Result<(), String> {
    let prefs: DevicePreferences =
        serde_json::from_str(raw).map_err(|err| format!("invalid preferences JSON: {err}"))?;
    if prefs.clock_format != expected_clock {
        return Err(format!(
            "clock_format was {:?}, expected {:?}",
            prefs.clock_format, expected_clock
        ));
    }
    Ok(())
}

pub fn check_url_opener_capture(raw: &str, expected_url: &str) -> Result<(), String> {
    let lines: Vec<&str> = raw
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        return Err("url opener capture file is empty".to_string());
    }
    for line in &lines {
        let lower = line.to_ascii_lowercase();
        for bad in DISALLOWED_SCHEMES {
            if lower.starts_with(bad) {
                return Err(format!("disallowed scheme escaped to opener: {line}"));
            }
        }
        if !lower.starts_with("http:") && !lower.starts_with("https:") {
            return Err(format!("non-web address escaped to opener: {line}"));
        }
    }
    if !lines.contains(&expected_url) {
        return Err(format!(
            "expected url '{expected_url}' not in opener capture: {lines:?}"
        ));
    }
    Ok(())
}

pub fn check_clipboard_contains(actual: &str, expected: &str) -> Result<(), String> {
    if expected.is_empty() {
        return Err("expected clipboard substring must not be empty".to_string());
    }
    if !actual.contains(expected) {
        return Err(format!(
            "clipboard length {} did not contain expected substring",
            actual.len()
        ));
    }
    Ok(())
}

pub fn check_draft_text_json(raw: &str, expected: &str) -> Result<(), String> {
    let val: Value = serde_json::from_str(raw).map_err(|e| format!("parse drafts.json: {e}"))?;
    let map = val
        .get("data")
        .and_then(Value::as_object)
        .or_else(|| val.as_object())
        .ok_or_else(|| "drafts.json root is not an object".to_string())?;
    let found = map
        .values()
        .any(|entry| entry.get("text").and_then(Value::as_str) == Some(expected));
    if found {
        Ok(())
    } else {
        Err(format!("draft text '{expected}' not found in drafts.json"))
    }
}

pub fn read_text_file(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|err| format!("read {}: {err}", path.display()))
}

pub fn format_snapshot_summary(snap: &StoreSnapshot) -> String {
    format!(
        "projects={} threads={} runs={} approvals={} messages={} providers={:?}",
        snap.projects.len(),
        snap.threads.len(),
        snap.runs.len(),
        snap.approvals.len(),
        snap.messages.len(),
        snap.provider_records
    )
}
