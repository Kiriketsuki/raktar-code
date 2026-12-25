use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use raktar_store::{
    ActionRecord, CommandRecord, CommitRequest, CommitResult, ErrorKind as StoreErrorKind,
    EventFilter, ReadModelRow, ReadModelRowSnapshot, ReadModelRowsSnapshot,
    ReadModelThreadRowsSnapshot, ReadModelThreadSnapshot, Store, StoreError, StoredEdit,
    StoredEvent,
};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::logging::COMPONENT;
#[cfg(feature = "test-support")]
use crate::store_task_counters::{StoreTaskCounters, commit_write_bytes};
#[cfg(feature = "test-support")]
use crate::store_task_faults::{StoreTaskFaults, StoreTestAction, handle_test_action};

const STORE_REQUEST_CAPACITY: usize = 16;
const EVENT_STORE_COMMIT_FAILED: &str = "store_commit_failed";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreTaskError {
    Unavailable,
    Store(StoreError),
}

impl StoreTaskError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Unavailable => "store-unavailable",
            Self::Store(error) => error.kind().as_str(),
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Unavailable => "store task is unavailable",
            Self::Store(error) => error.message(),
        }
    }
}

#[derive(Clone)]
pub struct StoreHandle {
    requests: mpsc::Sender<StoreRequest>,
    settings_file_rejected: Arc<AtomicBool>,
    schema_version: i64,
    state_home: PathBuf,
    #[cfg(feature = "test-support")]
    counters: StoreTaskCounters,
    #[cfg(feature = "test-support")]
    faults: StoreTaskFaults,
}

enum StoreRequest {
    Commit {
        request: CommitRequest,
        reply: oneshot::Sender<Result<CommitResult, StoreError>>,
    },
    CommitWithEdits {
        request: CommitRequest,
        edits: Vec<StoredEdit>,
        reply: oneshot::Sender<Result<CommitResult, StoreError>>,
    },
    SaveAction {
        action: ActionRecord,
        reply: oneshot::Sender<Result<(), StoreError>>,
    },
    UpdateCommandReplyText {
        command_id: String,
        reply_text: String,
        reply: oneshot::Sender<Result<(), StoreError>>,
    },
    ReadEvents {
        filter: EventFilter,
        reply: oneshot::Sender<Result<Vec<StoredEvent>, StoreError>>,
    },
    LatestSequence {
        reply: oneshot::Sender<Result<i64, StoreError>>,
    },
    ReadModelRow {
        kind: String,
        key: String,
        reply: oneshot::Sender<Result<Option<String>, StoreError>>,
    },
    ReadModelRows {
        kind: String,
        reply: oneshot::Sender<Result<Vec<ReadModelRow>, StoreError>>,
    },
    ReadModelRowsSnapshot {
        kinds: Vec<String>,
        reply: oneshot::Sender<Result<ReadModelRowsSnapshot, StoreError>>,
    },
    ReadModelRowSnapshot {
        kind: String,
        key: String,
        reply: oneshot::Sender<Result<ReadModelRowSnapshot, StoreError>>,
    },
    ReadModelThreadSnapshot {
        kind: String,
        key: String,
        thread_id: String,
        part_kinds: Vec<(String, Option<u32>)>,
        reply: oneshot::Sender<Result<ReadModelThreadSnapshot, StoreError>>,
    },
    ReadModelThreadRowsSnapshot {
        kind: String,
        thread_id: String,
        below_place: Option<i64>,
        limit: u32,
        reply: oneshot::Sender<Result<ReadModelThreadRowsSnapshot, StoreError>>,
    },
    CommandRecord {
        command_id: String,
        reply: oneshot::Sender<Result<Option<CommandRecord>, StoreError>>,
    },
    CommandRecords {
        reply: oneshot::Sender<Result<Vec<CommandRecord>, StoreError>>,
    },
    ScrubWithPending {
        marker: String,
        reply: oneshot::Sender<Result<(), StoreError>>,
    },
    FinishPendingScrub {
        marker: String,
        reply: oneshot::Sender<Result<bool, StoreError>>,
    },
    #[cfg(feature = "test-support")]
    TestAction(StoreTestAction),
    Shutdown,
}

impl StoreHandle {
    pub(crate) fn spawn(store: Store, settings_file_rejected: bool) -> (Self, JoinHandle<()>) {
        let schema_version = store.schema_version();
        let state_home = store.state_home().to_path_buf();
        let (requests, inbox) = mpsc::channel(STORE_REQUEST_CAPACITY);
        let join = tokio::spawn(run_store_task(store, inbox));
        (
            Self {
                requests,
                settings_file_rejected: Arc::new(AtomicBool::new(settings_file_rejected)),
                schema_version,
                state_home,
                #[cfg(feature = "test-support")]
                counters: StoreTaskCounters::default(),
                #[cfg(feature = "test-support")]
                faults: StoreTaskFaults::default(),
            },
            join,
        )
    }

    pub fn settings_file_rejected(&self) -> bool {
        self.settings_file_rejected.load(Ordering::Acquire)
    }

    pub(crate) fn mark_settings_file_accepted(&self) {
        self.settings_file_rejected.store(false, Ordering::Release);
    }

    pub fn schema_version(&self) -> i64 {
        self.schema_version
    }

    pub fn state_home(&self) -> &Path {
        &self.state_home
    }

    #[cfg(feature = "test-support")]
    pub fn thread_row_read_count(&self) -> usize {
        self.counters.thread_row_read_count()
    }

    #[cfg(feature = "test-support")]
    pub fn thread_rows_query_count(&self) -> usize {
        self.counters.thread_rows_query_count()
    }

    #[cfg(feature = "test-support")]
    pub fn snapshot_activity_row_read_count(&self) -> usize {
        self.counters.snapshot_activity_row_read_count()
    }

    #[cfg(feature = "test-support")]
    pub fn point_row_read_count(&self) -> usize {
        self.counters.point_row_read_count()
    }

    #[cfg(feature = "test-support")]
    pub fn reset_thread_row_read_count(&self) {
        self.counters.reset_thread_row_read_count();
    }

    #[cfg(feature = "test-support")]
    pub fn commit_write_count(&self) -> usize {
        self.counters.commit_write_count()
    }

    #[cfg(feature = "test-support")]
    pub fn commit_write_bytes(&self) -> usize {
        self.counters.commit_write_bytes()
    }

    #[cfg(feature = "test-support")]
    pub fn reset_commit_write_stats(&self) {
        self.counters.reset_commit_write_stats();
    }

    #[cfg(feature = "test-support")]
    pub fn fail_next_commits_for_command(&self, command_name: &str, count: usize) {
        self.faults
            .fail_next_commits_for_command(command_name, count);
    }

    #[cfg(feature = "test-support")]
    pub fn fail_next_reads_for_kind(&self, kind: &str, count: usize) {
        self.faults.fail_next_reads_for_kind(kind, count);
    }

    #[cfg(feature = "test-support")]
    pub fn commit_failure_count(&self, command_name: &str) -> usize {
        self.faults.commit_failure_count(command_name)
    }

    #[cfg(feature = "test-support")]
    pub fn read_failure_count(&self, kind: &str) -> usize {
        self.faults.read_failure_count(kind)
    }

    #[cfg(feature = "test-support")]
    pub(crate) async fn send_test_action(
        &self,
        action: StoreTestAction,
    ) -> Result<(), StoreTaskError> {
        self.requests
            .send(StoreRequest::TestAction(action))
            .await
            .map_err(|_| StoreTaskError::Unavailable)
    }

    pub async fn commit(&self, request: CommitRequest) -> Result<CommitResult, StoreTaskError> {
        #[cfg(feature = "test-support")]
        if self.faults.take_commit_fault(&request.command_name) {
            return Err(StoreTaskError::Unavailable);
        }
        #[cfg(feature = "test-support")]
        let write_bytes = commit_write_bytes(&request);
        let (reply, reply_rx) = oneshot::channel();
        self.requests
            .send(StoreRequest::Commit { request, reply })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        let result = match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        };
        #[cfg(feature = "test-support")]
        self.counters.record_commit_write(&result, write_bytes);
        result
    }

    pub async fn commit_with_edits(
        &self,
        request: CommitRequest,
        edits: Vec<StoredEdit>,
    ) -> Result<CommitResult, StoreTaskError> {
        #[cfg(feature = "test-support")]
        let write_bytes = commit_write_bytes(&request);
        let (reply, reply_rx) = oneshot::channel();
        self.requests
            .send(StoreRequest::CommitWithEdits {
                request,
                edits,
                reply,
            })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        let result = match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        };
        #[cfg(feature = "test-support")]
        self.counters.record_commit_write(&result, write_bytes);
        result
    }

    pub async fn save_action(&self, action: ActionRecord) -> Result<(), StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        self.requests
            .send(StoreRequest::SaveAction { action, reply })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        }
    }

    pub async fn update_command_reply_text(
        &self,
        command_id: &str,
        reply_text: &str,
    ) -> Result<(), StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        self.requests
            .send(StoreRequest::UpdateCommandReplyText {
                command_id: command_id.to_string(),
                reply_text: reply_text.to_string(),
                reply,
            })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        }
    }

    pub async fn read_events(
        &self,
        filter: EventFilter,
    ) -> Result<Vec<StoredEvent>, StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        self.requests
            .send(StoreRequest::ReadEvents { filter, reply })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        }
    }

    pub async fn latest_sequence(&self) -> Result<i64, StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        self.requests
            .send(StoreRequest::LatestSequence { reply })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        }
    }

    pub async fn read_model_row(
        &self,
        kind: &str,
        key: &str,
    ) -> Result<Option<String>, StoreTaskError> {
        #[cfg(feature = "test-support")]
        if self.faults.take_read_fault(kind) {
            return Err(StoreTaskError::Unavailable);
        }
        #[cfg(feature = "test-support")]
        self.counters.record_point_row_read();
        let (reply, reply_rx) = oneshot::channel();
        self.requests
            .send(StoreRequest::ReadModelRow {
                kind: kind.to_string(),
                key: key.to_string(),
                reply,
            })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        }
    }

    pub async fn read_model_rows(&self, kind: &str) -> Result<Vec<ReadModelRow>, StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        self.requests
            .send(StoreRequest::ReadModelRows {
                kind: kind.to_string(),
                reply,
            })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        }
    }

    pub async fn read_model_rows_snapshot(
        &self,
        kinds: &[&str],
    ) -> Result<ReadModelRowsSnapshot, StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        let kinds = kinds.iter().map(|kind| (*kind).to_string()).collect();
        self.requests
            .send(StoreRequest::ReadModelRowsSnapshot { kinds, reply })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        }
    }

    pub async fn read_command_record(
        &self,
        command_id: &str,
    ) -> Result<Option<CommandRecord>, StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        self.requests
            .send(StoreRequest::CommandRecord {
                command_id: command_id.to_string(),
                reply,
            })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        }
    }

    pub async fn read_command_records(&self) -> Result<Vec<CommandRecord>, StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        self.requests
            .send(StoreRequest::CommandRecords { reply })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        }
    }

    pub async fn scrub_with_pending(&self, marker: &str) -> Result<(), StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        self.requests
            .send(StoreRequest::ScrubWithPending {
                marker: marker.to_string(),
                reply,
            })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        }
    }

    pub async fn finish_pending_scrub(&self, marker: &str) -> Result<bool, StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        self.requests
            .send(StoreRequest::FinishPendingScrub {
                marker: marker.to_string(),
                reply,
            })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        }
    }

    pub async fn read_model_row_snapshot(
        &self,
        kind: &str,
        key: &str,
    ) -> Result<ReadModelRowSnapshot, StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        self.requests
            .send(StoreRequest::ReadModelRowSnapshot {
                kind: kind.to_string(),
                key: key.to_string(),
                reply,
            })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        }
    }

    pub async fn read_model_thread_snapshot(
        &self,
        kind: &str,
        key: &str,
        thread_id: &str,
        part_kinds: &[(&str, Option<u32>)],
    ) -> Result<ReadModelThreadSnapshot, StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        let part_kinds = part_kinds
            .iter()
            .map(|(kind, limit)| ((*kind).to_string(), *limit))
            .collect();
        self.requests
            .send(StoreRequest::ReadModelThreadSnapshot {
                kind: kind.to_string(),
                key: key.to_string(),
                thread_id: thread_id.to_string(),
                part_kinds,
                reply,
            })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        match reply_rx.await {
            Ok(result) => {
                #[cfg(feature = "test-support")]
                if let Ok(snapshot) = &result {
                    let count = snapshot
                        .parts
                        .iter()
                        .filter(|row| row.kind == raktar_core::ACTIVITY_ITEM_RECORD_KIND)
                        .count();
                    self.counters.record_snapshot_activity_rows(count);
                }
                result.map_err(StoreTaskError::Store)
            }
            Err(_) => Err(StoreTaskError::Unavailable),
        }
    }

    pub async fn read_model_thread_rows_snapshot(
        &self,
        kind: &str,
        thread_id: &str,
        below_place: Option<i64>,
        limit: u32,
    ) -> Result<ReadModelThreadRowsSnapshot, StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        self.requests
            .send(StoreRequest::ReadModelThreadRowsSnapshot {
                kind: kind.to_string(),
                thread_id: thread_id.to_string(),
                below_place,
                limit,
                reply,
            })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        match reply_rx.await {
            Ok(result) => {
                #[cfg(feature = "test-support")]
                if let Ok(snapshot) = &result {
                    self.counters.record_thread_rows(snapshot.rows.len());
                }
                result.map_err(StoreTaskError::Store)
            }
            Err(_) => Err(StoreTaskError::Unavailable),
        }
    }

    pub async fn shutdown(&self) {
        if self.requests.send(StoreRequest::Shutdown).await.is_err() {
            tracing::debug!(
                component = COMPONENT,
                event = "store_shutdown_unavailable",
                message = "store task already stopped"
            );
        }
    }
}

async fn run_store_task(mut store: Store, mut inbox: mpsc::Receiver<StoreRequest>) {
    while let Some(request) = inbox.recv().await {
        if !handle_store_request(&mut store, request) {
            return;
        }
    }
}

fn handle_store_request(store: &mut Store, request: StoreRequest) -> bool {
    match request {
        StoreRequest::Shutdown => return shutdown_store(store),
        #[cfg(feature = "test-support")]
        StoreRequest::TestAction(action) => handle_test_action(store, action),
        StoreRequest::ReadEvents { .. }
        | StoreRequest::LatestSequence { .. }
        | StoreRequest::ReadModelRow { .. }
        | StoreRequest::ReadModelRows { .. }
        | StoreRequest::ReadModelRowsSnapshot { .. }
        | StoreRequest::ReadModelRowSnapshot { .. }
        | StoreRequest::ReadModelThreadSnapshot { .. }
        | StoreRequest::ReadModelThreadRowsSnapshot { .. }
        | StoreRequest::CommandRecord { .. } => handle_read_request(store, request),
        _ => handle_state_request(store, request),
    }
    true
}

fn handle_state_request(store: &mut Store, request: StoreRequest) {
    match request {
        StoreRequest::Commit { request, reply } => {
            send_commit_reply(reply, store.commit(request), "commit");
        }
        StoreRequest::CommitWithEdits {
            request,
            edits,
            reply,
        } => {
            send_commit_reply(
                reply,
                store.commit_with_stored_edits(request, &edits),
                "commit with edits",
            );
        }
        StoreRequest::SaveAction { action, reply } => {
            send_store_reply(reply, store.save_action(&action), "save action");
        }
        StoreRequest::UpdateCommandReplyText {
            command_id,
            reply_text,
            reply,
        } => {
            send_store_reply(
                reply,
                store.update_command_reply_text(&command_id, &reply_text),
                "update command reply",
            );
        }
        StoreRequest::CommandRecords { reply } => {
            send_store_reply(reply, store.command_records(), "command records");
        }
        StoreRequest::ScrubWithPending { marker, reply } => {
            send_store_reply(
                reply,
                scrub_with_pending(store, &marker),
                "scrub free space",
            );
        }
        StoreRequest::FinishPendingScrub { marker, reply } => {
            send_store_reply(
                reply,
                store.finish_pending_scrub(&marker),
                "finish pending scrub",
            );
        }
        StoreRequest::ReadEvents { .. }
        | StoreRequest::LatestSequence { .. }
        | StoreRequest::ReadModelRow { .. }
        | StoreRequest::ReadModelRows { .. }
        | StoreRequest::ReadModelRowsSnapshot { .. }
        | StoreRequest::ReadModelRowSnapshot { .. }
        | StoreRequest::ReadModelThreadSnapshot { .. }
        | StoreRequest::ReadModelThreadRowsSnapshot { .. }
        | StoreRequest::CommandRecord { .. }
        | StoreRequest::Shutdown => {}
        #[cfg(feature = "test-support")]
        StoreRequest::TestAction(_) => {}
    }
}

fn handle_read_request(store: &mut Store, request: StoreRequest) {
    match request {
        StoreRequest::ReadEvents { filter, reply } => {
            send_store_reply(reply, store.read_events(&filter), "event read");
        }
        StoreRequest::LatestSequence { reply } => {
            send_store_reply(reply, store.latest_sequence(), "latest sequence");
        }
        StoreRequest::ReadModelRow { kind, key, reply } => {
            send_store_reply(reply, store.read_model_row(&kind, &key), "read model row");
        }
        StoreRequest::ReadModelRows { kind, reply } => {
            send_store_reply(reply, store.read_model_rows(&kind), "read model rows");
        }
        StoreRequest::CommandRecord { command_id, reply } => {
            send_store_reply(reply, store.command_record(&command_id), "command record");
        }
        other => handle_snapshot_read_request(store, other),
    }
}

fn handle_snapshot_read_request(store: &mut Store, request: StoreRequest) {
    match request {
        StoreRequest::ReadModelRowsSnapshot { kinds, reply } => {
            let kind_refs: Vec<&str> = kinds.iter().map(String::as_str).collect();
            send_store_reply(
                reply,
                store.read_model_rows_snapshot(&kind_refs),
                "read model rows snapshot",
            );
        }
        StoreRequest::ReadModelRowSnapshot { kind, key, reply } => {
            send_store_reply(
                reply,
                store.read_model_row_snapshot(&kind, &key),
                "read model row snapshot",
            );
        }
        other => handle_thread_read_request(store, other),
    }
}

fn handle_thread_read_request(store: &mut Store, request: StoreRequest) {
    match request {
        StoreRequest::ReadModelThreadSnapshot {
            kind,
            key,
            thread_id,
            part_kinds,
            reply,
        } => {
            let part_kinds: Vec<(&str, Option<u32>)> = part_kinds
                .iter()
                .map(|(kind, limit)| (kind.as_str(), *limit))
                .collect();
            send_store_reply(
                reply,
                store.read_model_thread_snapshot(&kind, &key, &thread_id, &part_kinds),
                "read model thread snapshot",
            );
        }
        StoreRequest::ReadModelThreadRowsSnapshot {
            kind,
            thread_id,
            below_place,
            limit,
            reply,
        } => {
            send_store_reply(
                reply,
                store.read_model_thread_rows_snapshot(&kind, &thread_id, below_place, limit),
                "read model thread rows snapshot",
            );
        }
        _ => {}
    }
}

fn shutdown_store(store: &mut Store) -> bool {
    if let Err(error) = store.checkpoint_for_shutdown() {
        tracing::warn!(
            component = COMPONENT,
            event = "store_shutdown_checkpoint_failed",
            error_tag = error.kind().as_str(),
            message = "store could not truncate the write-ahead journal at shutdown"
        );
    }
    false
}

fn send_commit_reply(
    reply: oneshot::Sender<Result<CommitResult, StoreError>>,
    result: Result<CommitResult, StoreError>,
    operation: &'static str,
) {
    if let Err(error) = &result
        && error.kind() != StoreErrorKind::Conflict
    {
        tracing::error!(
            component = COMPONENT,
            event = EVENT_STORE_COMMIT_FAILED,
            operation = operation,
            error_tag = error.kind().as_str(),
            message = error.message()
        );
    }
    send_store_reply(reply, result, operation);
}

fn send_store_reply<T>(
    reply: oneshot::Sender<Result<T, StoreError>>,
    result: Result<T, StoreError>,
    operation: &'static str,
) {
    if reply.send(result).is_err() {
        tracing::debug!(
            component = COMPONENT,
            event = "store_reply_dropped",
            operation = operation,
            message = "store reply receiver dropped"
        );
    }
}

fn scrub_with_pending(store: &mut Store, marker: &str) -> Result<(), StoreError> {
    match store.scrub_free_space() {
        Ok(()) => {
            if store.data_migration_done(marker)? {
                store.set_data_migration_done(marker, false)?;
            }
            Ok(())
        }
        Err(error) => {
            if let Err(marker_error) = store.set_data_migration_done(marker, true) {
                tracing::warn!(
                    component = COMPONENT,
                    event = "free_space_scrub_marker_failed",
                    error_tag = marker_error.kind().as_str(),
                    message = marker_error.message()
                );
            }
            Err(error)
        }
    }
}
