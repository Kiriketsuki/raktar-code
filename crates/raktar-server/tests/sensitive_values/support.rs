use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::common::http::{issue_pass, start_session};
use crate::common::rig::token_for_seconds;
use crate::common::ws::{Handshake, WebSocketClient, WsRead, connect};
use crate::common::{TempHome, WAIT_TIMEOUT, contains_bytes};
use crate::ready_check_support::{AdvanceClock, ReadyRig, base_config, follow_up};
use raktar_core::{
    LOCAL_AGENT_SETTINGS_KIND, LOCAL_AGENT_SETTINGS_SAVED_EVENT, LOCAL_PROVIDER_ID,
    encode_local_agent_settings_record,
};
use raktar_messages::{
    Event, LocalAgentEnvironmentVariable, LocalAgentSettings, LocalAgentSettingsSaved, ToValue,
    VALUE_VERSION, Value, to_text, write,
};
use raktar_server::command_task::{CommandSystem, SettingsSaveOutcome};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_ready::ReadyCheckHandle;
use raktar_server::state_home;
use raktar_store::{
    CommandStatus, CommitRequest, EventFilter, NewEvent, ReadModelChange, Store, TargetKind,
};
use serde_json::json;
use tracing_subscriber::fmt::MakeWriter;

use super::{
    BASE_SECONDS, FRAME_TIMEOUT, HELPER_TEST, REPORT_ENV, SUBSCRIPTION_ID, TARGET_ENV,
    TARGET_NAME_ENV,
};

pub(crate) fn digest_hex(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn current_exe_path() -> String {
    std::env::current_exe()
        .expect("current exe")
        .to_string_lossy()
        .into_owned()
}

pub(crate) fn helper_settings(report: &Path) -> LocalAgentSettings {
    LocalAgentSettings {
        enabled: true,
        display_name: None,
        executable: current_exe_path(),
        arguments: vec![
            "--ignored".to_string(),
            "--exact".to_string(),
            HELPER_TEST.to_string(),
        ],
        environment: vec![LocalAgentEnvironmentVariable {
            name: REPORT_ENV.to_string(),
            value: report.to_string_lossy().into_owned(),
            sensitive: false,
            redacted: false,
        }],
    }
}

pub(crate) fn settings_with_secret(
    report: &Path,
    secret: &str,
    redacted: bool,
) -> LocalAgentSettings {
    let mut settings = helper_settings(report);
    settings.environment.push(LocalAgentEnvironmentVariable {
        name: TARGET_ENV.to_string(),
        value: secret.to_string(),
        sensitive: true,
        redacted,
    });
    settings
}

pub(crate) fn settings_with_named_secret(
    report: &Path,
    target_name: &str,
    secret: &str,
) -> LocalAgentSettings {
    let mut settings = helper_settings(report);
    settings.environment.push(LocalAgentEnvironmentVariable {
        name: TARGET_NAME_ENV.to_string(),
        value: target_name.to_string(),
        sensitive: false,
        redacted: false,
    });
    settings.environment.push(LocalAgentEnvironmentVariable {
        name: target_name.to_string(),
        value: secret.to_string(),
        sensitive: true,
        redacted: false,
    });
    settings
}

static CAPTURED_LOGS: Mutex<String> = Mutex::new(String::new());

#[derive(Clone, Copy)]
struct CaptureWriter;

impl<'a> MakeWriter<'a> for CaptureWriter {
    type Writer = CaptureWriter;

    fn make_writer(&'a self) -> Self::Writer {
        CaptureWriter
    }
}

impl io::Write for CaptureWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(buffer);
        match CAPTURED_LOGS.lock() {
            Ok(mut logs) => logs.push_str(&text),
            Err(poisoned) => poisoned.into_inner().push_str(&text),
        }
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) async fn lock_log_capture() -> tokio::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await
}

pub(crate) fn install_log_capture() {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        let subscriber = tracing_subscriber::fmt()
            .json()
            .flatten_event(true)
            .with_current_span(false)
            .with_span_list(false)
            .with_target(false)
            .with_ansi(false)
            .with_writer(CaptureWriter)
            .finish();
        let _ = tracing::subscriber::set_global_default(subscriber);
    });
}

pub(crate) fn clear_logs() {
    match CAPTURED_LOGS.lock() {
        Ok(mut logs) => logs.clear(),
        Err(poisoned) => poisoned.into_inner().clear(),
    }
}

pub(crate) fn log_event_count(event: &str) -> usize {
    match CAPTURED_LOGS.lock() {
        Ok(logs) => logs.matches(event).count(),
        Err(poisoned) => poisoned.into_inner().matches(event).count(),
    }
}

pub(crate) fn plain_settings(executable: &str, arguments: &[&str]) -> LocalAgentSettings {
    LocalAgentSettings {
        enabled: true,
        display_name: None,
        executable: executable.to_string(),
        arguments: arguments.iter().map(|arg| (*arg).to_string()).collect(),
        environment: Vec::new(),
    }
}

fn local_reply_text(settings: &LocalAgentSettings) -> String {
    let value = Value::Variant {
        tag: "local_agent_settings_saved".to_string(),
        value: Box::new(settings.to_value()),
    };
    write(&value, VALUE_VERSION).expect("encode reply")
}

pub(crate) async fn save_settings(
    rig: &ReadyRig,
    command_id: &str,
    settings: LocalAgentSettings,
) -> SettingsSaveOutcome {
    tokio::time::timeout(
        WAIT_TIMEOUT,
        rig.system
            .handle()
            .save_local_agent_settings(command_id, settings),
    )
    .await
    .expect("save timeout")
    .expect("save outcome")
}

pub(crate) fn wait_report_digest(report: &Path, expected: &str) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        if fs::read_to_string(report).ok().as_deref() == Some(expected) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for agent digest {expected}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(crate) fn wait_check_finished(handle: &ReadyCheckHandle) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    while handle.status().last_check_finished_ms.is_none() {
        assert!(Instant::now() < deadline, "timed out waiting for check");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn collect_files(path: &Path, files: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let entry_path = entry.path();
        if entry_path.is_dir() {
            collect_files(&entry_path, files);
        } else if entry_path.is_file() {
            files.push(entry_path);
        }
    }
}

pub(crate) fn files_containing(home: &Path, needle: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect_files(home, &mut files);
    let bytes = needle.as_bytes();
    files
        .into_iter()
        .filter(|path| fs::read(path).is_ok_and(|data| contains_bytes(&data, bytes)))
        .collect()
}

pub(crate) fn stored_events(store: &Store) -> Vec<(i64, String)> {
    store
        .read_events(&EventFilter::default())
        .expect("events")
        .into_iter()
        .map(|event| (event.seq, event.payload))
        .collect()
}

pub(crate) fn stored_replies(store: &Store) -> Vec<(String, Option<String>)> {
    store
        .command_records()
        .expect("command records")
        .into_iter()
        .map(|record| (record.command_id, record.reply_text))
        .collect()
}

pub(crate) fn stored_settings_row(store: &Store) -> Option<String> {
    store
        .read_model_rows(LOCAL_AGENT_SETTINGS_KIND)
        .expect("settings rows")
        .into_iter()
        .find(|row| row.key == LOCAL_PROVIDER_ID)
        .map(|row| row.record_text)
}

fn seed_event(
    command_id: &str,
    seq_position: u64,
    settings: &LocalAgentSettings,
    unreadable_old: Option<&str>,
) -> NewEvent {
    let payload = match unreadable_old {
        Some(old) => Value::Text(format!("unreadable-old-{old}")),
        None => LocalAgentSettingsSaved {
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            settings: settings.clone(),
        }
        .to_value(),
    };
    let event = Event {
        event_sequence: 0,
        event_id: format!("evt-{command_id}"),
        command_id: Some(command_id.to_string()),
        stream: "environment:seed".to_string(),
        stream_position: seq_position,
        event_type: LOCAL_AGENT_SETTINGS_SAVED_EVENT.to_string(),
        occurred_at: "2027-01-01T00:00:00Z".to_string(),
        run_id: None,
        turn_step_id: None,
        payload,
    };
    NewEvent {
        event_id: event.event_id.clone(),
        stream: event.stream.clone(),
        stream_position: i64::try_from(event.stream_position).expect("position"),
        event_type: event.event_type.clone(),
        occurred_at: 1,
        run_id: None,
        turn_step_id: None,
        payload: to_text(&event).expect("encode event"),
        schema_version: i64::try_from(VALUE_VERSION).expect("version"),
    }
}

pub(crate) fn seed_old_store(
    home: &TempHome,
    old_value: &str,
    current_value: &str,
    report: &Path,
    unreadable_old: bool,
) {
    let old_settings = settings_with_secret(report, old_value, false);
    let current_settings = settings_with_secret(report, current_value, false);
    let mut store = Store::open(state_home::database_path(&home.path)).expect("store");
    for (index, (command_id, settings, position)) in [
        ("cmd-old", &old_settings, 1_u64),
        ("cmd-new", &current_settings, 2_u64),
    ]
    .into_iter()
    .enumerate()
    {
        let request = CommitRequest {
            command_id: command_id.to_string(),
            target_kind: TargetKind::Project,
            target: "environment".to_string(),
            target_stream: "environment:seed".to_string(),
            command_name: raktar_wire::LOCAL_AGENT_SETTINGS_UPDATE.to_string(),
            accepted_at: 1,
            status: CommandStatus::Accepted,
            error: None,
            reply_text: Some(local_reply_text(settings)),
            events: vec![seed_event(
                command_id,
                position,
                settings,
                (unreadable_old && index == 0).then_some(old_value),
            )],
            read_model_changes: vec![ReadModelChange::Put {
                kind: LOCAL_AGENT_SETTINGS_KIND.to_string(),
                key: LOCAL_PROVIDER_ID.to_string(),
                record_text: encode_local_agent_settings_record(settings).expect("encode settings"),
                thread_id: None,
                place: None,
            }],
            queued_actions: Vec::new(),
        };
        store.commit(request).expect("seed commit");
    }
}

pub(crate) fn ready_rig_on_home(home: TempHome, clock: Arc<AdvanceClock>) -> ReadyRig {
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system = CommandSystem::start_with_follow_up(store, identity, follow_up(clock.clone()))
        .expect("command system");
    let handle = system.start_ready_check(base_config(clock.clone()));
    ReadyRig {
        home,
        system,
        clock,
        handle,
    }
}

pub(crate) fn session_token(port: u16) -> String {
    let response = start_session(port, &token_for_seconds(BASE_SECONDS));
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

pub(crate) fn open_socket(port: u16, session: &str) -> WebSocketClient {
    let response = issue_pass(port, session);
    assert_eq!(response.status, 200);
    let pass = response.json()["payload"]["pass"]
        .as_str()
        .expect("pass")
        .to_string();
    match connect(port, &format!("/v1/socket?pass={pass}")) {
        Handshake::Open(client) => client,
        Handshake::Rejected(response) => panic!("socket rejected: {:?}", response.json()),
    }
}

pub(crate) fn subscribe_environment(client: &mut WebSocketClient) {
    client.send_envelope(
        raktar_wire::EnvelopeKind::Subscribe,
        Some(SUBSCRIPTION_ID),
        "environment",
        json!({}),
    );
}

pub(crate) fn expect_frame(client: &mut WebSocketClient) -> raktar_wire::Envelope {
    match client.recv(FRAME_TIMEOUT) {
        WsRead::Frame(envelope) => envelope,
        WsRead::Closed => panic!("socket closed"),
        WsRead::Timeout => panic!("frame timeout"),
    }
}
