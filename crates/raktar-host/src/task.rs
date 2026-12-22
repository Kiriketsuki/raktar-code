use std::collections::HashMap;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::error::{HostError, HostErrorTag};
use crate::messages::{HostCall, HostEvent, HostReply, ProcessId, StartProcess};
use crate::process::{ControlMessage, ExitResult, InputMessage, ProcessEntry, spawn_process};

pub const DEFAULT_WAIT_TIMEOUT_MS: u64 = 30_000;
pub const DEFAULT_OUTPUT_CHUNK_BYTES: usize = 8 * 1024;
pub const DEFAULT_CALL_CAPACITY: usize = 32;
pub const DEFAULT_EVENT_CAPACITY: usize = 64;
pub const DEFAULT_INPUT_CAPACITY: usize = 16;

const FIRST_PROCESS_ID: u64 = 1;
const PROCESS_ID_STEP: u64 = 1;
const MIN_CAPACITY: usize = 1;
const MIN_BUFFER_BYTES: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostConfig {
    pub wait_timeout_ms: u64,
    pub output_chunk_bytes: usize,
    pub call_capacity: usize,
    pub event_capacity: usize,
    pub input_capacity: usize,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            wait_timeout_ms: DEFAULT_WAIT_TIMEOUT_MS,
            output_chunk_bytes: DEFAULT_OUTPUT_CHUNK_BYTES,
            call_capacity: DEFAULT_CALL_CAPACITY,
            event_capacity: DEFAULT_EVENT_CAPACITY,
            input_capacity: DEFAULT_INPUT_CAPACITY,
        }
    }
}

impl HostConfig {
    fn sanitized(self) -> Self {
        Self {
            wait_timeout_ms: self.wait_timeout_ms,
            output_chunk_bytes: self.output_chunk_bytes.max(MIN_BUFFER_BYTES),
            call_capacity: self.call_capacity.max(MIN_CAPACITY),
            event_capacity: self.event_capacity.max(MIN_CAPACITY),
            input_capacity: self.input_capacity.max(MIN_CAPACITY),
        }
    }
}

pub struct HostTask {
    pub handle: HostHandle,
    pub events: HostEvents,
    pub join: JoinHandle<()>,
}

#[derive(Clone)]
pub struct HostHandle {
    calls: mpsc::Sender<CallMessage>,
}

impl HostHandle {
    pub async fn call(&self, call: HostCall) -> HostReply {
        let (reply_tx, reply_rx) = oneshot::channel();
        let message = CallMessage {
            call,
            reply: reply_tx,
        };
        if self.calls.send(message).await.is_err() {
            return HostReply::error(HostErrorTag::HostUnavailable);
        }
        match reply_rx.await {
            Ok(reply) => reply,
            Err(_) => HostReply::error(HostErrorTag::HostUnavailable),
        }
    }
}

pub struct HostEvents {
    receiver: mpsc::Receiver<HostEvent>,
}

impl HostEvents {
    pub async fn recv(&mut self) -> Option<HostEvent> {
        self.receiver.recv().await
    }
}

struct CallMessage {
    call: HostCall,
    reply: oneshot::Sender<HostReply>,
}

struct HostState {
    processes: HashMap<ProcessId, ProcessEntry>,
    next_id: u64,
}

pub fn spawn_host(config: HostConfig) -> HostTask {
    let config = config.sanitized();
    let (call_tx, call_rx) = mpsc::channel(config.call_capacity);
    let (event_tx, event_rx) = mpsc::channel(config.event_capacity);
    let join = tokio::spawn(run_host_task(config, call_rx, event_tx));
    HostTask {
        handle: HostHandle { calls: call_tx },
        events: HostEvents { receiver: event_rx },
        join,
    }
}

async fn run_host_task(
    config: HostConfig,
    mut inbox: mpsc::Receiver<CallMessage>,
    events: mpsc::Sender<HostEvent>,
) {
    let mut state = HostState {
        processes: HashMap::new(),
        next_id: FIRST_PROCESS_ID,
    };
    while let Some(message) = inbox.recv().await {
        dispatch_call(message, &mut state, config, &events);
    }
    for entry in state.processes.values() {
        for task in &entry.tasks {
            task.abort();
        }
    }
}

fn dispatch_call(
    message: CallMessage,
    state: &mut HostState,
    config: HostConfig,
    events: &mpsc::Sender<HostEvent>,
) {
    let CallMessage { call, reply } = message;
    match call {
        HostCall::StartProcess(request) => {
            let response = handle_start_process(state, config, events.clone(), request);
            send_reply(reply, response);
        }
        HostCall::WriteInput { process_id, bytes } => {
            handle_write_input(state, process_id, bytes, reply);
        }
        HostCall::CloseInput { process_id } => handle_close_input(state, process_id, reply),
        HostCall::StopProcess { process_id } => handle_stop_process(state, process_id, reply),
        HostCall::WaitForExit { process_id } => {
            handle_wait_for_exit(state, process_id, config, reply);
        }
    }
}

fn handle_start_process(
    state: &mut HostState,
    config: HostConfig,
    events: mpsc::Sender<HostEvent>,
    request: StartProcess,
) -> HostReply {
    if let Err(error) = validate_start_process(&request) {
        return HostReply::Error { error };
    }
    let process_id = ProcessId(state.next_id);
    state.next_id = state.next_id.saturating_add(PROCESS_ID_STEP);
    match spawn_process(&request, process_id, config, events) {
        Ok(entry) => {
            state.processes.insert(process_id, entry);
            HostReply::ProcessStarted { process_id }
        }
        Err(error) => HostReply::Error { error },
    }
}

fn validate_start_process(request: &StartProcess) -> Result<(), HostError> {
    if request.program.trim().is_empty() || request.program.contains('\0') {
        return Err(HostError::new(HostErrorTag::InvalidProgram));
    }
    if request
        .arguments
        .iter()
        .any(|argument| argument.contains('\0'))
    {
        return Err(HostError::new(HostErrorTag::InvalidArgument));
    }
    if request.working_folder.trim().is_empty() || request.working_folder.contains('\0') {
        return Err(HostError::new(HostErrorTag::InvalidWorkingFolder));
    }
    let bad_environment = request.environment.iter().any(|variable| {
        variable.name.is_empty()
            || variable.name.contains('=')
            || variable.name.contains('\0')
            || variable.value.contains('\0')
    });
    if bad_environment {
        return Err(HostError::new(HostErrorTag::InvalidEnvironment));
    }
    Ok(())
}

fn handle_write_input(
    state: &HostState,
    process_id: ProcessId,
    bytes: Vec<u8>,
    reply: oneshot::Sender<HostReply>,
) {
    let Some(entry) = state.processes.get(&process_id) else {
        send_reply(reply, HostReply::error(HostErrorTag::ProcessNotFound));
        return;
    };
    let Some(input) = entry.input.clone() else {
        send_reply(reply, HostReply::error(HostErrorTag::ProcessInputClosed));
        return;
    };
    let failure = HostErrorTag::ProcessInputClosed;
    let build = move |result_tx| InputMessage::Write {
        bytes,
        reply: result_tx,
    };
    tokio::spawn(forward_request(input, failure, reply, build));
}

fn handle_close_input(
    state: &mut HostState,
    process_id: ProcessId,
    reply: oneshot::Sender<HostReply>,
) {
    let Some(entry) = state.processes.get_mut(&process_id) else {
        send_reply(reply, HostReply::error(HostErrorTag::ProcessNotFound));
        return;
    };
    let Some(input) = entry.input.take() else {
        send_reply(reply, HostReply::error(HostErrorTag::ProcessInputClosed));
        return;
    };
    let failure = HostErrorTag::ProcessInputClosed;
    let build = |result_tx| InputMessage::Close { reply: result_tx };
    tokio::spawn(forward_request(input, failure, reply, build));
}

fn handle_stop_process(
    state: &HostState,
    process_id: ProcessId,
    reply: oneshot::Sender<HostReply>,
) {
    let Some(entry) = state.processes.get(&process_id) else {
        send_reply(reply, HostReply::error(HostErrorTag::ProcessNotFound));
        return;
    };
    let failure = HostErrorTag::ProcessStopFailed;
    let build = |result_tx| ControlMessage::Stop { reply: result_tx };
    tokio::spawn(forward_request(
        entry.control.clone(),
        failure,
        reply,
        build,
    ));
}

async fn forward_request<T, F>(
    sender: mpsc::Sender<T>,
    failure: HostErrorTag,
    reply: oneshot::Sender<HostReply>,
    build: F,
) where
    T: Send + 'static,
    F: FnOnce(oneshot::Sender<HostReply>) -> T + Send + 'static,
{
    let (result_tx, result_rx) = oneshot::channel();
    let response = if sender.send(build(result_tx)).await.is_err() {
        HostReply::error(failure)
    } else {
        match result_rx.await {
            Ok(response) => response,
            Err(_) => HostReply::error(failure),
        }
    };
    send_reply(reply, response);
}

fn handle_wait_for_exit(
    state: &HostState,
    process_id: ProcessId,
    config: HostConfig,
    reply: oneshot::Sender<HostReply>,
) {
    let Some(entry) = state.processes.get(&process_id) else {
        send_reply(reply, HostReply::error(HostErrorTag::ProcessNotFound));
        return;
    };
    let exit = entry.exit.clone();
    tokio::spawn(wait_for_exit(exit, config.wait_timeout_ms, reply));
}

async fn wait_for_exit(
    mut exit: watch::Receiver<Option<ExitResult>>,
    timeout_ms: u64,
    reply: oneshot::Sender<HostReply>,
) {
    let wait = async {
        loop {
            let current = *exit.borrow_and_update();
            if let Some(result) = current {
                return result;
            }
            if exit.changed().await.is_err() {
                return ExitResult::Failed;
            }
        }
    };
    let timeout = Duration::from_millis(timeout_ms);
    let response = match tokio::time::timeout(timeout, wait).await {
        Ok(ExitResult::Code(exit_code)) => HostReply::ProcessExited { exit_code },
        Ok(ExitResult::Failed) => HostReply::error(HostErrorTag::ProcessWaitFailed),
        Err(_) => HostReply::error(HostErrorTag::ProcessWaitTimeout),
    };
    send_reply(reply, response);
}

fn send_reply(reply: oneshot::Sender<HostReply>, response: HostReply) {
    let _ = reply.send(response);
}
