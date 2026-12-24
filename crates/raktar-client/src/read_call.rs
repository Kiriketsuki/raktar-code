//! Session-owned read route calls without command retry.

use raktar_wire::SessionToken;
use serde_json::Value;
use tokio::sync::{oneshot, watch};

use crate::commands::{ConnectionSignal, wait_ready};
use crate::connection::{ClientControl, ConnectionClient};
use crate::error::ClientError;
use crate::failure::FailureReason;
use crate::http::HttpClient;

const READ_STOPPED_MESSAGE: &str = "the connection stopped before the read finished";
const READ_DROPPED_MESSAGE: &str = "the connection dropped before the read finished";
const BAD_PAYLOAD_MESSAGE: &str = "the read payload must be an object";

pub(crate) enum ReadOperation {
    Post {
        path: &'static str,
        request_id: &'static str,
        name: &'static str,
        payload: Value,
    },
    GetHistory {
        thread_id: String,
        cursor: Option<String>,
    },
}

pub(crate) struct ReadRequest {
    pub(crate) operation: ReadOperation,
    pub(crate) reply: oneshot::Sender<Result<Value, ClientError>>,
}

impl ConnectionClient {
    pub(crate) async fn read_route(
        &self,
        path: &'static str,
        request_id: &'static str,
        name: &'static str,
        payload: Value,
    ) -> Result<Value, ClientError> {
        if !payload.is_object() {
            return Err(ClientError::input(BAD_PAYLOAD_MESSAGE));
        }
        self.send_read(ReadOperation::Post {
            path,
            request_id,
            name,
            payload,
        })
        .await
    }

    pub(crate) async fn read_history_route(
        &self,
        thread_id: String,
        cursor: Option<String>,
    ) -> Result<Value, ClientError> {
        self.send_read(ReadOperation::GetHistory { thread_id, cursor })
            .await
    }

    async fn send_read(&self, operation: ReadOperation) -> Result<Value, ClientError> {
        let (reply, reply_rx) = oneshot::channel();
        self.controls
            .send(ClientControl::Read(ReadRequest { operation, reply }))
            .map_err(|_| ClientError::runtime(READ_STOPPED_MESSAGE))?;
        match reply_rx.await {
            Ok(result) => result,
            Err(_) => Err(ClientError::runtime(READ_STOPPED_MESSAGE)),
        }
    }
}

pub(crate) async fn run_read(
    http: HttpClient,
    request: ReadRequest,
    mut signals: watch::Receiver<ConnectionSignal>,
) {
    let ReadRequest { operation, reply } = request;
    let result = execute_read(&http, operation, &mut signals).await;
    let _ = reply.send(result);
}

async fn execute_read(
    http: &HttpClient,
    operation: ReadOperation,
    signals: &mut watch::Receiver<ConnectionSignal>,
) -> Result<Value, ClientError> {
    let session: SessionToken = wait_ready(signals).await?;
    let generation = signals.borrow().generation;
    let call = async {
        match operation {
            ReadOperation::Post {
                path,
                request_id,
                name,
                payload,
            } => {
                http.call(path, request_id, name, payload, Some(&session))
                    .await
            }
            ReadOperation::GetHistory { thread_id, cursor } => {
                http.get_history_page_raw(&session, &thread_id, cursor.as_deref())
                    .await
            }
        }
    };
    tokio::pin!(call);
    let dropped = wait_dropped(signals, generation);
    tokio::pin!(dropped);
    tokio::select! {
        result = &mut call => result,
        error = &mut dropped => Err(error),
    }
}

async fn wait_dropped(
    signals: &mut watch::Receiver<ConnectionSignal>,
    generation: u64,
) -> ClientError {
    loop {
        let state = signals.borrow_and_update().clone();
        if !state.ready || state.generation != generation {
            return state.failure.unwrap_or_else(|| {
                ClientError::transport(FailureReason::ConnectionBreak, READ_DROPPED_MESSAGE)
            });
        }
        if signals.changed().await.is_err() {
            return ClientError::runtime(READ_STOPPED_MESSAGE);
        }
    }
}
