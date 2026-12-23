use raktar_store::{
    ActionRecord, ActionStatus, CommandStatus, CommitRequest, EventFilter, NewEvent,
    ReadModelChange, Store, StoredEvent, TargetKind,
};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

pub(crate) struct TempFolder {
    pub(crate) path: PathBuf,
}

impl TempFolder {
    pub(crate) fn new(name: &str) -> Self {
        let unique = format!(
            "raktar-store-test-{name}-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        fs::create_dir_all(&path).expect("create temp folder");
        Self { path }
    }
    pub(crate) fn db_path(&self) -> PathBuf {
        self.path.join("state.db")
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub(crate) fn ev(id: &str, stream: &str, pos: i64, kind: &str, payload: &str) -> NewEvent {
    NewEvent {
        event_id: id.into(),
        stream: stream.into(),
        stream_position: pos,
        event_type: kind.into(),
        occurred_at: 1_000 + pos,
        run_id: None,
        turn_step_id: None,
        payload: payload.into(),
        schema_version: 7,
    }
}

pub(crate) fn cmd(command_id: &str, target_kind: TargetKind, target: &str) -> CommitRequest {
    CommitRequest {
        command_id: command_id.into(),
        target_kind,
        target: target.into(),
        target_stream: target.into(),
        command_name: "test.command".into(),
        accepted_at: 42,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: Some(format!("reply-{command_id}")),
        events: Vec::new(),
        read_model_changes: Vec::new(),
        queued_actions: Vec::new(),
    }
}

pub(crate) fn rejected(
    command_id: &str,
    target_kind: TargetKind,
    target: &str,
    error: &str,
) -> CommitRequest {
    let mut request = cmd(command_id, target_kind, target);
    request.status = CommandStatus::Rejected;
    request.error = Some(error.into());
    request.reply_text = None;
    request
}

pub(crate) fn put(kind: &str, key: &str, text: &str) -> ReadModelChange {
    ReadModelChange::Put {
        kind: kind.into(),
        key: key.into(),
        record_text: text.into(),
        thread_id: None,
        place: None,
    }
}

pub(crate) fn delete(kind: &str, key: &str) -> ReadModelChange {
    ReadModelChange::Delete {
        kind: kind.into(),
        key: key.into(),
    }
}

pub(crate) fn queued_action(
    action_id: &str,
    command_id: &str,
    thread_id: &str,
    kind: &str,
) -> ActionRecord {
    ActionRecord {
        action_id: action_id.into(),
        command_id: command_id.into(),
        thread_id: thread_id.into(),
        kind: kind.into(),
        request_body: "rkm1 1 {}".into(),
        status: ActionStatus::Pending,
        attempt_count: 0,
        available_at: 1_000,
        owner: None,
        created_at: 1_000,
        updated_at: 1_000,
        completed_at: None,
        last_error: None,
    }
}

pub(crate) fn seqs(store: &Store, filter: &EventFilter) -> Vec<i64> {
    event_seqs(&store.read_events(filter).expect("read events"))
}

pub(crate) fn event_seqs(events: &[StoredEvent]) -> Vec<i64> {
    events.iter().map(|item| item.seq).collect()
}

pub(crate) fn ef(
    start: i64,
    end: Option<i64>,
    stream: Option<&str>,
    event_type: Option<&str>,
    command_id: Option<&str>,
    limit: Option<u32>,
) -> EventFilter {
    EventFilter {
        start,
        end,
        stream: stream.map(str::to_string),
        event_type: event_type.map(str::to_string),
        command_id: command_id.map(str::to_string),
        limit,
    }
}

pub(crate) fn base_commit(store: &mut Store, command_id: &str, target: &str, id: &str) {
    let mut request = cmd(command_id, TargetKind::Thread, target);
    request.events = vec![ev(id, target, 1, "created", "base")];
    store.commit(request).expect("base commit");
}
