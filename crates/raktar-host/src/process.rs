use std::io::Error as IoError;
use std::process::{ExitStatus, Stdio};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::error::{HostError, HostErrorTag};
use crate::messages::{HostEvent, HostReply, OutputStream, ProcessId, StartProcess};
use crate::task::HostConfig;

const CONTROL_CAPACITY: usize = 1;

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
    let stdout_reader = tokio::spawn(read_pipe(
        stdout,
        OutputStream::StandardOutput,
        reader_config,
        events.clone(),
    ));
    let stderr_reader = tokio::spawn(read_pipe(
        stderr,
        OutputStream::StandardError,
        reader_config,
        events.clone(),
    ));
    let (exit_tx, exit_rx) = watch::channel(None);
    let (control_tx, control_rx) = mpsc::channel(CONTROL_CAPACITY);
    let waiter = tokio::spawn(run_waiter(
        child,
        control_rx,
        exit_tx,
        events,
        process_id,
        vec![stdout_reader, stderr_reader],
    ));
    Ok(ProcessEntry {
        input: Some(input_tx),
        control: control_tx,
        exit: exit_rx,
        tasks: vec![input_task, waiter],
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

async fn read_pipe<R: AsyncRead + Unpin>(
    mut reader: R,
    stream: OutputStream,
    config: ReaderConfig,
    events: mpsc::Sender<HostEvent>,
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
}

async fn run_stdin(mut stdin: ChildStdin, mut inbox: mpsc::Receiver<InputMessage>) {
    while let Some(message) = inbox.recv().await {
        match message {
            InputMessage::Write { bytes, reply } => {
                let _ = reply.send(write_input(&mut stdin, &bytes).await);
            }
            InputMessage::Close { reply } => {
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
    process_id: ProcessId,
    readers: Vec<JoinHandle<()>>,
) {
    let wait_result = wait_for_child(&mut child, &mut control).await;
    let Ok(status) = wait_result else {
        let _ = exit_tx.send(Some(ExitResult::Failed));
        return;
    };
    for reader in readers {
        if reader.await.is_err() {
            let _ = exit_tx.send(Some(ExitResult::Failed));
            return;
        }
    }
    let exit_code = status.code();
    if let Err(_closed) = events
        .send(HostEvent::Exited {
            process_id,
            exit_code,
        })
        .await
    {
        // The receiver is gone. Pending waits still receive the exit code.
    }
    let _ = exit_tx.send(Some(ExitResult::Code(exit_code)));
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
