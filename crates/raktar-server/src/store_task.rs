use raktar_store::{
    ActionRecord, CommitRequest, CommitResult, EventFilter, Store, StoreError, StoredEvent,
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
    Shutdown,
}

impl StoreHandle {
    pub(crate) fn spawn(store: Store) -> (Self, JoinHandle<()>) {
        let (requests, inbox) = mpsc::channel(STORE_REQUEST_CAPACITY);
        let join = tokio::spawn(run_store_task(store, inbox));
        (Self { requests }, join)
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
