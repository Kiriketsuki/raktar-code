use std::io::Error as IoError;
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{Barrier, mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::error::{HostError, HostErrorTag};
use crate::messages::{HostEvent, HostReply, OutputStream, ProcessId, StartProcess};
use crate::task::HostConfig;

const CONTROL_CAPACITY: usize = 1;
const READER_COUNT: usize = 2;
const BARRIER_PARTIES: usize = READER_COUNT + 1;

pub(crate) struct ProcessEntry {
    pub(crate) input: Option<mpsc::Sender<InputMessage>>,
    pub(crate) control: mpsc::Sender<ControlMessage>,
    pub(crate) exit: watch::Receiver<Option<ExitResult>>,
    pub(crate) tasks: Vec<JoinHandle<()>>,
}

pub(crate) enum InputMessage {
    Write {
        bytes: Vec<u8>,
        reply: oneshot::Sender<HostReply>,
    },
    Close {
        reply: oneshot::Sender<HostReply>,
    },
}

pub(crate) enum ControlMessage {
    Stop { reply: oneshot::Sender<HostReply> },
}

pub(crate) enum HostNotice {
    ProcessExited {
        process_id: ProcessId,
        result: ExitResult,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExitResult {
    Code(Option<i32>),
    Failed,
}

#[derive(Clone, Copy)]
struct ReaderConfig {
    process_id: ProcessId,
    chunk_bytes: usize,
}

pub(crate) fn spawn_process(
    request: &StartProcess,
    process_id: ProcessId,
    config: HostConfig,
    events: mpsc::Sender<HostEvent>,
    notices: mpsc::Sender<HostNotice>,
) -> Result<ProcessEntry, HostError> {
    let mut child = build_command(request).spawn().map_err(|_| start_failed())?;
    let stdin = child.stdin.take().ok_or_else(start_failed)?;
    let stdout = child.stdout.take().ok_or_else(start_failed)?;
    let stderr = child.stderr.take().ok_or_else(start_failed)?;
    let (input_tx, input_rx) = mpsc::channel(config.input_capacity);
    let input_task = tokio::spawn(run_stdin(stdin, input_rx));
    let reader_config = ReaderConfig {
        process_id,
        chunk_bytes: config.output_chunk_bytes,
    };
    let barrier = Arc::new(Barrier::new(BARRIER_PARTIES));
    let stdout_reader = spawn_reader(
        stdout,
        OutputStream::StandardOutput,
        reader_config,
        &events,
        &barrier,
    );
    let stderr_reader = spawn_reader(
        stderr,
        OutputStream::StandardError,
        reader_config,
        &events,
        &barrier,
    );
    let (exit_tx, exit_rx) = watch::channel(None);
    let (control_tx, control_rx) = mpsc::channel(CONTROL_CAPACITY);
    let waiter = tokio::spawn(run_waiter(
        child, control_rx, exit_tx, events, notices, process_id, barrier,
    ));
    Ok(ProcessEntry {
        input: Some(input_tx),
        control: control_tx,
        exit: exit_rx,
        tasks: vec![input_task, stdout_reader, stderr_reader, waiter],
    })
}

fn build_command(request: &StartProcess) -> Command {
    let mut command = Command::new(&request.program);
    command
        .args(&request.arguments)
        .envs(
            request
                .environment
                .iter()
                .map(|variable| (variable.name.as_str(), variable.value.as_str())),
        )
        .current_dir(&request.working_folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    command
}

fn spawn_reader<R: AsyncRead + Unpin + Send + 'static>(
    reader: R,
    stream: OutputStream,
    config: ReaderConfig,
    events: &mpsc::Sender<HostEvent>,
    barrier: &Arc<Barrier>,
) -> JoinHandle<()> {
    let events = events.clone();
    let barrier = Arc::clone(barrier);
    tokio::spawn(read_pipe(reader, stream, config, events, barrier))
}

async fn read_pipe<R: AsyncRead + Unpin>(
    mut reader: R,
    stream: OutputStream,
    config: ReaderConfig,
    events: mpsc::Sender<HostEvent>,
    barrier: Arc<Barrier>,
) {
    let mut buffer = vec![0u8; config.chunk_bytes];
    loop {
        match reader.read(&mut buffer).await {
            Ok(0) => break,
            Ok(count) => {
                let Some(bytes) = buffer.get(..count).map(<[u8]>::to_vec) else {
                    break;
                };
                let event = HostEvent::Output {
                    process_id: config.process_id,
                    stream,
                    bytes,
                };
                if let Err(_closed) = events.send(event).await {
                    // The receiver is gone. Keep draining the pipe for the child.
                }
            }
            Err(_) => break,
        }
    }
    barrier.wait().await;
}

async fn run_stdin(mut stdin: ChildStdin, mut inbox: mpsc::Receiver<InputMessage>) {
    while let Some(message) = inbox.recv().await {
        match message {
            InputMessage::Write { bytes, reply } => {
                // The caller may drop its reply receiver before the write finishes.
                let _ = reply.send(write_input(&mut stdin, &bytes).await);
            }
            InputMessage::Close { reply } => {
                // The caller may drop its reply receiver before the close finishes.
                let _ = reply.send(close_input(&mut stdin).await);
                break;
            }
        }
    }
}

async fn write_input(stdin: &mut ChildStdin, bytes: &[u8]) -> HostReply {
    if stdin.write_all(bytes).await.is_err() {
        return HostReply::error(HostErrorTag::ProcessInputWriteFailed);
    }
    if stdin.flush().await.is_err() {
        return HostReply::error(HostErrorTag::ProcessInputWriteFailed);
    }
    HostReply::InputWritten
}

async fn close_input(stdin: &mut ChildStdin) -> HostReply {
    if stdin.shutdown().await.is_err() {
        return HostReply::error(HostErrorTag::ProcessInputWriteFailed);
    }
    HostReply::InputClosed
}

async fn run_waiter(
    mut child: Child,
    mut control: mpsc::Receiver<ControlMessage>,
    exit_tx: watch::Sender<Option<ExitResult>>,
    events: mpsc::Sender<HostEvent>,
    notices: mpsc::Sender<HostNotice>,
    process_id: ProcessId,
    barrier: Arc<Barrier>,
) {
    let wait_result = wait_for_child(&mut child, &mut control).await;
    let result = match wait_result {
        Ok(status) => {
            barrier.wait().await;
            ExitResult::Code(status.code())
        }
        Err(_) => ExitResult::Failed,
    };
    finish_process(&exit_tx, &events, &notices, process_id, result).await;
}

async fn finish_process(
    exit_tx: &watch::Sender<Option<ExitResult>>,
    events: &mpsc::Sender<HostEvent>,
    notices: &mpsc::Sender<HostNotice>,
    process_id: ProcessId,
    result: ExitResult,
) {
    if let ExitResult::Code(exit_code) = result
        && let Err(_closed) = events
            .send(HostEvent::Exited {
                process_id,
                exit_code,
            })
            .await
    {
        // The receiver is gone. Pending waits still receive the exit code.
    }
    if let Err(_closed) = exit_tx.send(Some(result)) {
        // The caller may have dropped its exit receiver.
    }
    if let Err(_closed) = notices
        .send(HostNotice::ProcessExited { process_id, result })
        .await
    {
        // The host task is gone. No cleanup is needed.
    }
}

async fn wait_for_child(
    child: &mut Child,
    control: &mut mpsc::Receiver<ControlMessage>,
) -> Result<ExitStatus, IoError> {
    let mut control_closed = false;
    loop {
        tokio::select! {
            result = child.wait() => return result,
            message = control.recv(), if !control_closed => match message {
                Some(ControlMessage::Stop { reply }) => {
                    let response = match child.start_kill() {
                        Ok(()) => HostReply::ProcessStopped,
                        Err(_) => HostReply::error(HostErrorTag::ProcessStopFailed),
                    };
                    // The caller may drop its reply receiver before the stop reply.
                    let _ = reply.send(response);
                }
                None => {
                    control_closed = true;
                    child.start_kill()?;
                }
            }
        }
    }
}

fn start_failed() -> HostError {
    HostError::new(HostErrorTag::ProcessStartFailed)
}
