use raktar_store::{ActionRecord, CommitRequest, CommitResult, Store, StoreError};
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
    Actions {
        reply: oneshot::Sender<Result<Vec<ActionRecord>, StoreError>>,
    },
    SaveAction {
        action: ActionRecord,
        reply: oneshot::Sender<Result<(), StoreError>>,
    },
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

    pub async fn actions(&self) -> Result<Vec<ActionRecord>, StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        self.requests
            .send(StoreRequest::Actions { reply })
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
}

async fn run_store_task(mut store: Store, mut inbox: mpsc::Receiver<StoreRequest>) {
    while let Some(request) = inbox.recv().await {
        match request {
            StoreRequest::Commit { request, reply } => {
                let result = store.commit(request);
                if reply.send(result).is_err() {
                    // The command task may drop its reply channel before the commit returns.
                    tracing::debug!(
                        component = COMPONENT,
                        event = "store_reply_dropped",
                        message = "commit reply receiver dropped"
                    );
                }
            }
            StoreRequest::Actions { reply } => {
                let result = store.actions();
                if reply.send(result).is_err() {
                    tracing::debug!(
                        component = COMPONENT,
                        event = "store_reply_dropped",
                        message = "actions reply receiver dropped"
                    );
                }
            }
            StoreRequest::SaveAction { action, reply } => {
                let result = store.save_action(&action);
                if reply.send(result).is_err() {
                    tracing::debug!(
                        component = COMPONENT,
                        event = "store_reply_dropped",
                        message = "save action reply receiver dropped"
                    );
                }
            }
        }
    }
}
