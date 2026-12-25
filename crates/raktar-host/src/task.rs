use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{Semaphore, mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::error::HostErrorTag;
use crate::messages::{HostCall, HostEvent, HostReply, ProcessId, StartProcess};
use crate::process::{
    ControlMessage, ExitResult, HostNotice, InputMessage, ProcessEntry, spawn_process,
};

pub const DEFAULT_WAIT_TIMEOUT_MS: u64 = 30_000;
pub const DEFAULT_STOP_GRACE_MS: u64 = 5_000;
// Spec 05 B151 bounds all post-exit work, including the B143 group wait.
pub const DEFAULT_EXIT_READ_TIMEOUT_MS: u64 = 5_000;
// Build choice of Raktar Code under spec 05 B149.
// This limit stays below HOST_SHUTDOWN_TIMEOUT_MS so the stop path can answer.
pub const DEFAULT_TREE_END_TOOL_TIMEOUT_MS: u64 = 3_000;
pub const DEFAULT_OUTPUT_CHUNK_BYTES: usize = 8 * 1024;
pub const DEFAULT_CALL_CAPACITY: usize = 32;
pub const DEFAULT_EVENT_CAPACITY: usize = 64;
pub const DEFAULT_INPUT_CAPACITY: usize = 16;
pub const DEFAULT_GIT_EXECUTABLE: &str = "git";
pub const MAX_CONCURRENT_GIT_READS: usize = 4;

const NOTICE_CHANNEL_CAPACITY: usize = 64;
const HOST_SHUTDOWN_TIMEOUT_MS: u64 = 5_000;
const MAX_EXITED_RECORDS: usize = 64;
const FIRST_PROCESS_ID: u64 = 1;
const PROCESS_ID_STEP: u64 = 1;
const MIN_CAPACITY: usize = 1;
const MIN_BUFFER_BYTES: usize = 1;
const MIN_GIT_TIMEOUT_MS: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostConfig {
    pub wait_timeout_ms: u64,
    pub exit_read_timeout_ms: u64,
    pub tree_end_tool_timeout_ms: u64,
    pub output_chunk_bytes: usize,
    pub call_capacity: usize,
    pub event_capacity: usize,
    pub input_capacity: usize,
    pub git_executable: String,
    pub git_timeout_ms: u64,
    #[cfg(feature = "test-support")]
    pub refuse_job_object: bool,
    #[cfg(all(test, not(feature = "test-support")))]
    pub(crate) refuse_job_object: bool,
    #[cfg(all(test, windows))]
    pub(crate) tree_end_tool_program: Option<(String, Vec<String>)>,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            wait_timeout_ms: DEFAULT_WAIT_TIMEOUT_MS,
            exit_read_timeout_ms: DEFAULT_EXIT_READ_TIMEOUT_MS,
            tree_end_tool_timeout_ms: DEFAULT_TREE_END_TOOL_TIMEOUT_MS,
            output_chunk_bytes: DEFAULT_OUTPUT_CHUNK_BYTES,
            call_capacity: DEFAULT_CALL_CAPACITY,
            event_capacity: DEFAULT_EVENT_CAPACITY,
            input_capacity: DEFAULT_INPUT_CAPACITY,
            git_executable: DEFAULT_GIT_EXECUTABLE.to_string(),
            git_timeout_ms: crate::git::DEFAULT_GIT_TIMEOUT_MS,
            #[cfg(any(test, feature = "test-support"))]
            refuse_job_object: false,
            #[cfg(all(test, windows))]
            tree_end_tool_program: None,
        }
    }
}

impl HostConfig {
    fn sanitized(self) -> Self {
        Self {
            wait_timeout_ms: self.wait_timeout_ms,
            exit_read_timeout_ms: self.exit_read_timeout_ms,
            tree_end_tool_timeout_ms: self.tree_end_tool_timeout_ms,
            output_chunk_bytes: self.output_chunk_bytes.max(MIN_BUFFER_BYTES),
            call_capacity: self.call_capacity.max(MIN_CAPACITY),
            event_capacity: self.event_capacity.max(MIN_CAPACITY),
            input_capacity: self.input_capacity.max(MIN_CAPACITY),
            git_executable: self.git_executable,
            git_timeout_ms: self.git_timeout_ms.max(MIN_GIT_TIMEOUT_MS),
            #[cfg(any(test, feature = "test-support"))]
            refuse_job_object: self.refuse_job_object,
            #[cfg(all(test, windows))]
            tree_end_tool_program: self.tree_end_tool_program,
        }
    }

    #[cfg(feature = "test-support")]
    pub fn with_refuse_job_object(self, refuse_job_object: bool) -> Self {
        Self {
            refuse_job_object,
            ..self
        }
    }
}

pub struct HostTask {
    pub handle: HostHandle,
    pub force: HostForceHandle,
    pub events: HostEvents,
    pub join: JoinHandle<()>,
}

#[derive(Clone)]
pub struct HostForceHandle {
    forces: mpsc::Sender<oneshot::Sender<HostReply>>,
}

impl HostForceHandle {
    pub async fn force_end_all(&self) -> HostReply {
        let (reply_tx, reply_rx) = oneshot::channel();
        if self.forces.send(reply_tx).await.is_err() {
            return HostReply::error(HostErrorTag::HostUnavailable);
        }
        match reply_rx.await {
            Ok(reply) => reply,
            Err(_) => HostReply::error(HostErrorTag::HostUnavailable),
        }
    }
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

/// Event stream for all host processes.
///
/// One event queue serves all processes. The reader must never wait on one
/// worker, or the output of every agent stops.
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
    exited: VecDeque<(ProcessId, ExitResult)>,
    next_id: u64,
    git_reads: Arc<Semaphore>,
}

pub fn spawn_host(config: HostConfig) -> HostTask {
    let config = config.sanitized();
    let (call_tx, call_rx) = mpsc::channel(config.call_capacity);
    let (force_tx, force_rx) = mpsc::channel(config.call_capacity);
    let (event_tx, event_rx) = mpsc::channel(config.event_capacity);
    let join = tokio::spawn(run_host_task(config, call_rx, force_rx, event_tx));
    HostTask {
        handle: HostHandle { calls: call_tx },
        force: HostForceHandle { forces: force_tx },
        events: HostEvents { receiver: event_rx },
        join,
    }
}

async fn run_host_task(
    config: HostConfig,
    mut inbox: mpsc::Receiver<CallMessage>,
    mut force_rx: mpsc::Receiver<oneshot::Sender<HostReply>>,
    events: mpsc::Sender<HostEvent>,
) {
    let mut state = HostState {
        processes: HashMap::new(),
        exited: VecDeque::new(),
        next_id: FIRST_PROCESS_ID,
        git_reads: Arc::new(Semaphore::new(MAX_CONCURRENT_GIT_READS)),
    };
    let (notice_tx, mut notice_rx) = mpsc::channel(NOTICE_CHANNEL_CAPACITY);
    let mut force_open = true;
    loop {
        tokio::select! {
            message = inbox.recv() => match message {
                Some(message) => {
                    dispatch_call(message, &mut state, &config, &events, &notice_tx);
                }
                None => break,
            },
            force = force_rx.recv(), if force_open => match force {
                Some(reply) => handle_force_end_all(&mut state, reply),
                None => force_open = false,
            },
            notice = notice_rx.recv() => {
                if let Some(notice) = notice {
                    handle_notice(notice, &mut state);
                }
            }
        }
    }
    shutdown_host(&mut state).await;
}

async fn shutdown_host(state: &mut HostState) {
    let processes = std::mem::take(&mut state.processes);
    let mut pending = Vec::with_capacity(processes.len());
    for (_, entry) in processes {
        let ProcessEntry {
            input,
            control,
            force: _force,
            exit,
            tasks,
        } = entry;
        drop(input);
        // Closing control makes the waiter force the whole tree on its closed-control path.
        drop(control);
        pending.push((exit, tasks));
    }
    let wait_exits = async {
        for (exit, _) in &mut pending {
            // A closed watch means the waiter has ended.
            let _ = exit.wait_for(|value| value.is_some()).await;
        }
    };
    let timeout = Duration::from_millis(HOST_SHUTDOWN_TIMEOUT_MS);
    if tokio::time::timeout(timeout, wait_exits).await.is_err() {
        // Abort the remaining tasks below.
    }
    for (_, tasks) in &pending {
        for task in tasks {
            task.abort();
        }
    }
}

fn handle_notice(notice: HostNotice, state: &mut HostState) {
    let HostNotice::ProcessExited { process_id, result } = notice;
    if let Some(entry) = state.processes.remove(&process_id) {
        for task in &entry.tasks {
            task.abort();
        }
    }
    record_exited(&mut state.exited, process_id, result);
}

fn record_exited(
    exited: &mut VecDeque<(ProcessId, ExitResult)>,
    process_id: ProcessId,
    result: ExitResult,
) {
    exited.push_back((process_id, result));
    if exited.len() > MAX_EXITED_RECORDS {
        // Drop the oldest record at the cap.
        let _ = exited.pop_front();
    }
}

fn take_exited(
    exited: &mut VecDeque<(ProcessId, ExitResult)>,
    process_id: ProcessId,
) -> Option<ExitResult> {
    let index = exited.iter().position(|(id, _)| *id == process_id)?;
    exited.remove(index).map(|(_, result)| result)
}

fn dispatch_call(
    message: CallMessage,
    state: &mut HostState,
    config: &HostConfig,
    events: &mpsc::Sender<HostEvent>,
    notices: &mpsc::Sender<HostNotice>,
) {
    let CallMessage { call, reply } = message;
    match call {
        HostCall::StartProcess(request) => {
            let response = handle_start_process(state, config, events, notices, request);
            send_reply(reply, response);
        }
        HostCall::WriteInput { process_id, bytes } => {
            handle_write_input(state, process_id, bytes, reply);
        }
        HostCall::CloseInput { process_id } => handle_close_input(state, process_id, reply),
        HostCall::StopProcess {
            process_id,
            grace_ms,
        } => handle_stop_process(state, process_id, grace_ms, reply),
        HostCall::WaitForExit { process_id } => {
            handle_wait_for_exit(state, process_id, config, reply);
        }
        HostCall::ReadRepositoryState(request) => {
            crate::task_git::handle_read_repository_state(config, &state.git_reads, request, reply);
        }
        HostCall::ReadFileDiff(request) => {
            crate::task_git::handle_read_file_diff(config, &state.git_reads, request, reply);
        }
        HostCall::ReadFileContent(request) => {
            crate::task_file::handle_read_file_content(request, reply);
        }
    }
}

fn handle_start_process(
    state: &mut HostState,
    config: &HostConfig,
    events: &mpsc::Sender<HostEvent>,
    notices: &mpsc::Sender<HostNotice>,
    request: StartProcess,
) -> HostReply {
    if let Err(error) = crate::process_tree::validate_start_process(&request) {
        return HostReply::Error { error };
    }
    let process_id = ProcessId(state.next_id);
    state.next_id = state.next_id.saturating_add(PROCESS_ID_STEP);
    match spawn_process(
        &request,
        process_id,
        config,
        events.clone(),
        notices.clone(),
    ) {
        Ok(entry) => {
            state.processes.insert(process_id, entry);
            HostReply::ProcessStarted { process_id }
        }
        Err(error) => HostReply::Error { error },
    }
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
    let (result_tx, result_rx) = oneshot::channel();
    let message = InputMessage::Write {
        bytes,
        reply: result_tx,
    };
    match input.try_send(message) {
        Ok(()) => {
            let fallback = HostReply::error(HostErrorTag::ProcessInputClosed);
            tokio::spawn(await_reply(result_rx, fallback, reply));
        }
        Err(TrySendError::Full(_)) => {
            send_reply(reply, HostReply::error(HostErrorTag::ProcessInputQueueFull));
        }
        Err(TrySendError::Closed(_)) => {
            send_reply(reply, HostReply::error(HostErrorTag::ProcessInputClosed));
        }
    }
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
    let Some(input) = entry.input.as_ref() else {
        send_reply(reply, HostReply::error(HostErrorTag::ProcessInputClosed));
        return;
    };
    let (result_tx, result_rx) = oneshot::channel();
    let message = InputMessage::Close { reply: result_tx };
    match input.try_send(message) {
        Ok(()) => {
            entry.input = None;
            let fallback = HostReply::error(HostErrorTag::ProcessInputClosed);
            tokio::spawn(await_reply(result_rx, fallback, reply));
        }
        Err(TrySendError::Full(_)) => {
            send_reply(reply, HostReply::error(HostErrorTag::ProcessInputQueueFull));
        }
        Err(TrySendError::Closed(_)) => {
            entry.input = None;
            send_reply(reply, HostReply::error(HostErrorTag::ProcessInputClosed));
        }
    }
}

fn handle_stop_process(
    state: &mut HostState,
    process_id: ProcessId,
    grace_ms: u64,
    reply: oneshot::Sender<HostReply>,
) {
    let Some(entry) = state.processes.get_mut(&process_id) else {
        send_reply(reply, HostReply::error(HostErrorTag::ProcessNotFound));
        return;
    };
    let (result_tx, result_rx) = oneshot::channel();
    let message = ControlMessage::Stop {
        grace_ms,
        reply: result_tx,
    };
    match entry.control.try_send(message) {
        Ok(()) => {
            entry.input = None;
            tokio::spawn(await_reply(result_rx, HostReply::ProcessStopped, reply));
        }
        Err(TrySendError::Full(_)) => {
            let exit = entry.exit.clone();
            tokio::spawn(wait_for_process_stop(exit, reply));
        }
        Err(TrySendError::Closed(_)) => send_reply(reply, HostReply::ProcessStopped),
    }
}

async fn wait_for_process_stop(
    mut exit: watch::Receiver<Option<ExitResult>>,
    reply: oneshot::Sender<HostReply>,
) {
    let wait = async {
        loop {
            let current = *exit.borrow_and_update();
            if current.is_some() {
                return;
            }
            if exit.changed().await.is_err() {
                return;
            }
        }
    };
    wait.await;
    send_reply(reply, HostReply::ProcessStopped);
}

async fn await_reply(
    result_rx: oneshot::Receiver<HostReply>,
    fallback: HostReply,
    reply: oneshot::Sender<HostReply>,
) {
    let response = match result_rx.await {
        Ok(response) => response,
        Err(_) => fallback,
    };
    send_reply(reply, response);
}

fn handle_wait_for_exit(
    state: &mut HostState,
    process_id: ProcessId,
    config: &HostConfig,
    reply: oneshot::Sender<HostReply>,
) {
    if let Some(entry) = state.processes.get(&process_id) {
        let exit = entry.exit.clone();
        tokio::spawn(wait_for_exit(exit, config.wait_timeout_ms, reply));
        return;
    }
    match take_exited(&mut state.exited, process_id) {
        Some(ExitResult::Code(exit_code)) => {
            send_reply(reply, HostReply::ProcessExited { exit_code });
        }
        Some(ExitResult::Failed) => {
            send_reply(reply, HostReply::error(HostErrorTag::ProcessWaitFailed));
        }
        None => send_reply(reply, HostReply::error(HostErrorTag::ProcessNotFound)),
    }
}

fn handle_force_end_all(state: &mut HostState, reply: oneshot::Sender<HostReply>) {
    let exits: Vec<watch::Receiver<Option<ExitResult>>> = state
        .processes
        .values()
        .map(|entry| {
            // The waiter may have ended and dropped its receiver, so force is best effort.
            let _ = entry.force.send(true);
            entry.exit.clone()
        })
        .collect();
    if exits.is_empty() {
        send_reply(reply, HostReply::ProcessStopped);
        return;
    }
    tokio::spawn(wait_for_all_exits(exits, reply));
}

async fn wait_for_all_exits(
    mut exits: Vec<watch::Receiver<Option<ExitResult>>>,
    reply: oneshot::Sender<HostReply>,
) {
    for exit in &mut exits {
        // A closed watch means the waiter ended, so the process has no live entry.
        let _ = exit.wait_for(|value| value.is_some()).await;
    }
    send_reply(reply, HostReply::ProcessStopped);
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

pub(crate) fn send_reply(reply: oneshot::Sender<HostReply>, response: HostReply) {
    // The caller may drop its reply receiver before the host replies.
    let _ = reply.send(response);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::CONTROL_CAPACITY;

    #[test]
    fn exited_records_are_taken_and_capped() {
        let mut exited = VecDeque::new();
        for id in 0..=MAX_EXITED_RECORDS as u64 {
            let result = ExitResult::Code(Some(id as i32));
            record_exited(&mut exited, ProcessId(id), result);
        }
        assert_eq!(exited.len(), MAX_EXITED_RECORDS);
        assert_eq!(take_exited(&mut exited, ProcessId(0)), None);
        let oldest = ExitResult::Code(Some(1));
        assert_eq!(take_exited(&mut exited, ProcessId(1)), Some(oldest));
        assert_eq!(take_exited(&mut exited, ProcessId(1)), None);
        let newest_id = MAX_EXITED_RECORDS as u64;
        let newest = ExitResult::Code(Some(MAX_EXITED_RECORDS as i32));
        assert_eq!(take_exited(&mut exited, ProcessId(newest_id)), Some(newest));
    }

    #[tokio::test]
    async fn p2_two_stops_in_one_poll_both_reply_process_stopped() {
        let id = ProcessId(1);
        let (input_tx, _input_rx) = mpsc::channel(1);
        let (control_tx, _control_rx) = mpsc::channel(CONTROL_CAPACITY);
        let (force_tx, _force_rx) = watch::channel(false);
        let (exit_tx, exit_rx) = watch::channel(None);
        let mut processes = HashMap::new();
        processes.insert(
            id,
            ProcessEntry {
                input: Some(input_tx),
                control: control_tx,
                force: force_tx,
                exit: exit_rx,
                tasks: Vec::new(),
            },
        );
        let mut state = HostState {
            processes,
            exited: VecDeque::new(),
            next_id: 2,
            git_reads: Arc::new(Semaphore::new(MAX_CONCURRENT_GIT_READS)),
        };
        let (first_reply, _first_receiver) = oneshot::channel();
        handle_stop_process(&mut state, id, DEFAULT_STOP_GRACE_MS, first_reply);
        let (second_reply, mut second_receiver) = oneshot::channel();
        handle_stop_process(&mut state, id, DEFAULT_STOP_GRACE_MS, second_reply);
        assert!(
            second_receiver.try_recv().is_err(),
            "second stop answered before process exit"
        );
        if exit_tx.send(Some(ExitResult::Code(Some(0)))).is_err() {
            panic!("exit watch receiver is open");
        }
        let reply = tokio::time::timeout(Duration::from_secs(1), second_receiver)
            .await
            .expect("second stop answered in time")
            .expect("reply channel is open");
        assert_eq!(reply, HostReply::ProcessStopped);
    }

    #[tokio::test]
    async fn p3_shutdown_closes_control_when_stop_queue_is_full() {
        let (input_tx, _input_rx) = mpsc::channel(1);
        let (control_tx, mut control_rx) = mpsc::channel(CONTROL_CAPACITY);
        let (force_tx, _force_rx) = watch::channel(false);
        let (exit_tx, exit_rx) = watch::channel(None);
        let (queued_reply, _queued_receiver) = oneshot::channel();
        if control_tx
            .try_send(ControlMessage::Stop {
                grace_ms: DEFAULT_STOP_GRACE_MS,
                reply: queued_reply,
            })
            .is_err()
        {
            panic!("control queue accepted the first stop");
        }
        let waiter = tokio::spawn(async move {
            while control_rx.recv().await.is_some() {}
            if exit_tx.send(Some(ExitResult::Code(Some(0)))).is_err() {
                panic!("exit watch receiver is open");
            }
        });
        let mut processes = HashMap::new();
        processes.insert(
            ProcessId(1),
            ProcessEntry {
                input: Some(input_tx),
                control: control_tx,
                force: force_tx,
                exit: exit_rx,
                tasks: vec![waiter],
            },
        );
        let mut state = HostState {
            processes,
            exited: VecDeque::new(),
            next_id: 2,
            git_reads: Arc::new(Semaphore::new(MAX_CONCURRENT_GIT_READS)),
        };
        tokio::time::timeout(Duration::from_secs(2), shutdown_host(&mut state))
            .await
            .expect("shutdown closes the control path");
    }
}
