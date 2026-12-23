//! Prepare a state home with one project and one thread for the window run pictures.

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use raktar_store::{ReadModelChange, Store};

const USAGE: &str = "usage: prepare_state_home <state_home> <workspace_root>";
const STATE_DB_FILE: &str = "state.db";
const MIGRATION_MARKER: &str = "prepare-home-rows";
const PROJECT_KIND: &str = "project";
const THREAD_KIND: &str = "thread";
const PROJECT_ID: &str = "project-harbor";
const PROJECT_TITLE: &str = "Harbor Notes";
const THREAD_ID: &str = "thread-release-plan";
const THREAD_TITLE: &str = "Release plan";
const PROJECT_TIME: &str = "2027-01-02T10:00:00Z";
const THREAD_TIME: &str = "2027-01-02T10:05:00Z";
const STATUS_IDLE: &str = "idle";
const PROVIDER_ID: &str = "local-acp";
const MODEL_ID: &str = "default";
const PERMISSION_MODE: &str = "unrestricted";
const WORK_STYLE: &str = "normal_work";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (Some(home), Some(workspace_root)) = (args.next(), args.next()) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if args.next().is_some() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    match prepare(&home, &workspace_root) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(1)
        }
    }
}

fn prepare(home: &str, workspace_root: &str) -> Result<(), String> {
    fs::create_dir_all(home).map_err(|error| format!("create state home: {error}"))?;
    let database = Path::new(home).join(STATE_DB_FILE);
    let mut store = Store::open(&database).map_err(|error| format!("open store: {error}"))?;
    let changes = vec![
        ReadModelChange::Put {
            kind: PROJECT_KIND.to_string(),
            key: PROJECT_ID.to_string(),
            record_text: project_record(workspace_root),
            thread_id: None,
            place: None,
        },
        ReadModelChange::Put {
            kind: THREAD_KIND.to_string(),
            key: THREAD_ID.to_string(),
            record_text: thread_record(),
            thread_id: None,
            place: None,
        },
    ];
    store
        .apply_data_migration(MIGRATION_MARKER, &[], &changes)
        .map_err(|error| format!("write prepared rows: {error}"))
}

fn project_record(workspace_root: &str) -> String {
    let fields = [
        ("project_id", PROJECT_ID),
        ("title", PROJECT_TITLE),
        ("workspace_root", workspace_root),
        ("created_at", PROJECT_TIME),
        ("updated_at", PROJECT_TIME),
    ];
    record_text(&fields)
}

fn thread_record() -> String {
    let text_fields = [
        ("thread_id", THREAD_ID),
        ("project_id", PROJECT_ID),
        ("title", THREAD_TITLE),
        ("status", STATUS_IDLE),
        ("provider", PROVIDER_ID),
        ("model", MODEL_ID),
        ("permission_mode", PERMISSION_MODE),
        ("work_style", WORK_STYLE),
    ];
    let mut fields: Vec<String> = text_fields
        .iter()
        .map(|(name, value)| format!("\"{}\":\"{}\"", name, escape(value)))
        .collect();
    fields.push("\"retired\":false".to_string());
    fields.push(format!("\"created_at\":\"{}\"", escape(THREAD_TIME)));
    fields.push(format!("\"updated_at\":\"{}\"", escape(THREAD_TIME)));
    format!("rkm1 1 {{{}}}", fields.join(","))
}

fn record_text(fields: &[(&str, &str)]) -> String {
    let encoded: Vec<String> = fields
        .iter()
        .map(|(name, value)| format!("\"{}\":\"{}\"", name, escape(value)))
        .collect();
    format!("rkm1 1 {{{}}}", encoded.join(","))
}

fn escape(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other if other.is_control() => out.push_str(&format!("\\u{{{:x}}}", u32::from(other))),
            other => out.push(other),
        }
    }
    out
}
