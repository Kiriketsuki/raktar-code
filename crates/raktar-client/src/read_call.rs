//! Session-owned read route calls without command retry.

use serde_json::Value;
use tokio::sync::{oneshot, watch};

use crate::commands::{ConnectionSignal, confirm_after_change, wait_ready};
use crate::connection::{ClientControl, ConnectionClient};
use crate::error::ClientError;
use crate::failure::FailureReason;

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
    pub(crate) expected_identity: Option<String>,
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
        self.read_route_with_identity(None, path, request_id, name, payload)
            .await
    }

    pub(crate) async fn read_route_with_identity(
        &self,
        expected_identity: Option<String>,
        path: &'static str,
        request_id: &'static str,
        name: &'static str,
        payload: Value,
    ) -> Result<Value, ClientError> {
        if !payload.is_object() {
            return Err(ClientError::input(BAD_PAYLOAD_MESSAGE));
        }
        let op = ReadOperation::Post {
            path,
            request_id,
            name,
            payload,
        };
        self.send_read(expected_identity, op).await
    }

    pub(crate) async fn read_history_route(
        &self,
        thread_id: String,
        cursor: Option<String>,
    ) -> Result<Value, ClientError> {
        self.read_history_route_with_identity(None, thread_id, cursor)
            .await
    }

    pub(crate) async fn read_history_route_with_identity(
        &self,
        expected_identity: Option<String>,
        thread_id: String,
        cursor: Option<String>,
    ) -> Result<Value, ClientError> {
        let op = ReadOperation::GetHistory { thread_id, cursor };
        self.send_read(expected_identity, op).await
    }

    async fn send_read(
        &self,
        expected_identity: Option<String>,
        operation: ReadOperation,
    ) -> Result<Value, ClientError> {
        let (reply, reply_rx) = oneshot::channel();
        let request = ReadRequest {
            expected_identity,
            operation,
            reply,
        };
        self.controls
            .send(ClientControl::Read(request))
            .map_err(|_| ClientError::runtime(READ_STOPPED_MESSAGE))?;
        reply_rx
            .await
            .unwrap_or_else(|_| Err(ClientError::runtime(READ_STOPPED_MESSAGE)))
    }
}

enum ReadOutcome {
    Finished(Result<Value, ClientError>),
    AddressChanged,
    Dropped(ClientError),
}

pub(crate) async fn run_read(
    request: ReadRequest,
    bound_identity: Option<String>,
    mut signals: watch::Receiver<ConnectionSignal>,
    start_address_generation: u64,
) {
    let ReadRequest {
        operation, reply, ..
    } = request;
    let result = execute_read(
        operation,
        bound_identity,
        &mut signals,
        start_address_generation,
    )
    .await;
    let _ = reply.send(result);
}

async fn execute_read(
    operation: ReadOperation,
    bound_identity: Option<String>,
    signals: &mut watch::Receiver<ConnectionSignal>,
    start_addr: u64,
) -> Result<Value, ClientError> {
    let (target, generation, try_addr) =
        wait_ready(signals, bound_identity.as_deref(), start_addr).await?;
    let bound = bound_identity.as_deref().unwrap_or(&target.identity);
    let outcome = {
        let call = call_read_op(&target, operation);
        tokio::pin!(call);
        let dropped = wait_dropped(signals, generation, try_addr);
        tokio::pin!(dropped);
        tokio::select! {
            biased;
            outcome = &mut dropped => outcome,
            result = &mut call => ReadOutcome::Finished(result),
        }
    };
    confirm_after_change(signals, Some(bound), try_addr).await?;
    match outcome {
        ReadOutcome::Finished(result) => result,
        ReadOutcome::AddressChanged => Err(ClientError::transport(
            FailureReason::ConnectionBreak,
            READ_DROPPED_MESSAGE,
        )),
        ReadOutcome::Dropped(error) => Err(error),
    }
}

async fn call_read_op(
    target: &crate::commands::SessionTarget,
    operation: ReadOperation,
) -> Result<Value, ClientError> {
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
}

async fn wait_dropped(
    signals: &mut watch::Receiver<ConnectionSignal>,
    generation: u64,
    try_addr: u64,
) -> ReadOutcome {
    loop {
        let state = signals.borrow_and_update().clone();
        if state.address_generation != try_addr {
            return ReadOutcome::AddressChanged;
        }
        if !state.ready || state.generation != generation {
            let error = state.failure.unwrap_or_else(|| {
                ClientError::transport(FailureReason::ConnectionBreak, READ_DROPPED_MESSAGE)
            });
            return ReadOutcome::Dropped(error);
        }
        if signals.changed().await.is_err() {
            return ReadOutcome::Dropped(ClientError::runtime(READ_STOPPED_MESSAGE));
        }
    }
}
