//! Session-owned read route calls without command retry.

use serde_json::Value;
use tokio::sync::{oneshot, watch};

use crate::commands::{ConnectionSignal, wait_ready};
use crate::connection::{ClientControl, ConnectionClient};
use crate::error::ClientError;
use crate::failure::FailureReason;

const READ_STOPPED_MESSAGE: &str = "the connection stopped before the read finished";
const READ_DROPPED_MESSAGE: &str = "the connection dropped before the read finished";
const READ_ADDRESS_CHANGED_MESSAGE: &str =
    "the local server address changed before the read finished";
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
    request: ReadRequest,
    mut signals: watch::Receiver<ConnectionSignal>,
    start_address_generation: u64,
) {
    let ReadRequest { operation, reply } = request;
    let result = execute_read(operation, &mut signals, start_address_generation).await;
    let _ = reply.send(result);
}

async fn execute_read(
    operation: ReadOperation,
    signals: &mut watch::Receiver<ConnectionSignal>,
    start_address_generation: u64,
) -> Result<Value, ClientError> {
    let (target, generation) = wait_ready(signals, start_address_generation).await?;
    let call = async {
        match operation {
            ReadOperation::Post {
                path,
                request_id,
                name,
                payload,
            } => {
                target
                    .http
                    .call(path, request_id, name, payload, Some(&target.session))
                    .await
            }
            ReadOperation::GetHistory { thread_id, cursor } => {
                target
                    .http
                    .get_history_page_raw(&target.session, &thread_id, cursor.as_deref())
                    .await
            }
        }
    };
    let outcome = {
        tokio::pin!(call);
        let dropped = wait_dropped(signals, generation, start_address_generation);
        tokio::pin!(dropped);
        tokio::select! {
            result = &mut call => result,
            error = &mut dropped => Err(error),
        }
    };
    match outcome {
        Err(_) if signals.borrow().address_generation != start_address_generation => {
            Err(ClientError::runtime(READ_ADDRESS_CHANGED_MESSAGE))
        }
        other => other,
    }
}

async fn wait_dropped(
    signals: &mut watch::Receiver<ConnectionSignal>,
    generation: u64,
    start_address_generation: u64,
) -> ClientError {
    loop {
        let state = signals.borrow_and_update().clone();
        if state.address_generation != start_address_generation {
            return ClientError::runtime(READ_ADDRESS_CHANGED_MESSAGE);
        }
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
