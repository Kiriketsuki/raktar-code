use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use raktar_store::{
    ActionRecord, CommitRequest, CommitResult, EventFilter, ReadModelRow, ReadModelRowSnapshot,
    Store, StoreError, StoredEvent,
};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::logging::COMPONENT;

const STORE_REQUEST_CAPACITY: usize = 16;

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
}

enum StoreRequest {
    Commit {
        request: CommitRequest,
        reply: oneshot::Sender<Result<CommitResult, StoreError>>,
    },
    SaveAction {
        action: ActionRecord,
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
    ReadModelRowSnapshot {
        kind: String,
        key: String,
        reply: oneshot::Sender<Result<ReadModelRowSnapshot, StoreError>>,
    },
    Shutdown,
}

impl StoreHandle {
    pub(crate) fn spawn(store: Store, settings_file_rejected: bool) -> (Self, JoinHandle<()>) {
        let schema_version = store.schema_version();
        let (requests, inbox) = mpsc::channel(STORE_REQUEST_CAPACITY);
        let join = tokio::spawn(run_store_task(store, inbox));
        (
            Self {
                requests,
                settings_file_rejected: Arc::new(AtomicBool::new(settings_file_rejected)),
                schema_version,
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

    pub async fn commit(&self, request: CommitRequest) -> Result<CommitResult, StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        self.requests
            .send(StoreRequest::Commit { request, reply })
            .await
            .map_err(|_| StoreTaskError::Unavailable)?;
        match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        }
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
        match request {
            StoreRequest::Commit { request, reply } => {
                send_store_reply(reply, store.commit(request), "commit");
            }
            StoreRequest::SaveAction { action, reply } => {
                send_store_reply(reply, store.save_action(&action), "save action");
            }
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
            StoreRequest::ReadModelRowSnapshot { kind, key, reply } => {
                send_store_reply(
                    reply,
                    store.read_model_row_snapshot(&kind, &key),
                    "read model row snapshot",
                );
            }
            StoreRequest::Shutdown => return,
        }
    }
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
