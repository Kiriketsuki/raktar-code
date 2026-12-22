use std::io::Error as IoError;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::error::{HostError, HostErrorTag};
use crate::messages::{HostEvent, HostReply, OutputStream, ProcessId, StartProcess};
use crate::task::HostConfig;

const CONTROL_CAPACITY: usize = 1;
const READER_COUNT: usize = 2;
const READER_DONE_CAPACITY: usize = READER_COUNT;
const PIPE_DRAIN_TIMEOUT_MS: u64 = 500;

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

struct ReaderTasks {
    stdout: JoinHandle<()>,
    stderr: JoinHandle<()>,
    done: mpsc::Receiver<()>,
    cancel: watch::Sender<bool>,
}

struct WaiterChannels {
    exit_tx: watch::Sender<Option<ExitResult>>,
    events: mpsc::Sender<HostEvent>,
    notices: mpsc::Sender<HostNotice>,
    done_rx: mpsc::Receiver<()>,
    cancel_tx: watch::Sender<bool>,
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
    let readers = spawn_readers(stdout, stderr, reader_config, &events);
    let (exit_tx, exit_rx) = watch::channel(None);
    let (control_tx, control_rx) = mpsc::channel(CONTROL_CAPACITY);
    let waiter = tokio::spawn(run_waiter(
        child,
        control_rx,
        process_id,
        WaiterChannels {
            exit_tx,
            events,
            notices,
            done_rx: readers.done,
            cancel_tx: readers.cancel,
        },
    ));
    Ok(ProcessEntry {
        input: Some(input_tx),
        control: control_tx,
        exit: exit_rx,
        tasks: vec![input_task, readers.stdout, readers.stderr, waiter],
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

fn spawn_readers(
    stdout: ChildStdout,
    stderr: ChildStderr,
    config: ReaderConfig,
    events: &mpsc::Sender<HostEvent>,
) -> ReaderTasks {
    let (done_tx, done) = mpsc::channel(READER_DONE_CAPACITY);
    let (cancel, cancel_rx) = watch::channel(false);
    let stdout = spawn_reader(
        stdout,
        OutputStream::StandardOutput,
        config,
        events,
        cancel_rx.clone(),
        done_tx.clone(),
    );
    let stderr = spawn_reader(
        stderr,
        OutputStream::StandardError,
        config,
        events,
        cancel_rx,
        done_tx,
    );
    ReaderTasks {
        stdout,
        stderr,
        done,
        cancel,
    }
}

fn spawn_reader<R: AsyncRead + Unpin + Send + 'static>(
    reader: R,
    stream: OutputStream,
    config: ReaderConfig,
    events: &mpsc::Sender<HostEvent>,
    cancel: watch::Receiver<bool>,
    done: mpsc::Sender<()>,
) -> JoinHandle<()> {
    let events = events.clone();
    tokio::spawn(read_pipe(reader, stream, config, events, cancel, done))
}

async fn read_pipe<R: AsyncRead + Unpin>(
    mut reader: R,
    stream: OutputStream,
    config: ReaderConfig,
    events: mpsc::Sender<HostEvent>,
    mut cancel: watch::Receiver<bool>,
    done: mpsc::Sender<()>,
) {
    let mut buffer = vec![0u8; config.chunk_bytes];
    loop {
        let read = tokio::select! {
            result = reader.read(&mut buffer) => result,
            _ = cancel.changed() => break,
        };
        match read {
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
    // The waiter may stop waiting for readers at the drain bound.
    let _ = done.send(()).await;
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
    process_id: ProcessId,
    channels: WaiterChannels,
) {
    let WaiterChannels {
        exit_tx,
        events,
        notices,
        mut done_rx,
        cancel_tx,
    } = channels;
    let wait_result = wait_for_child(&mut child, &mut control).await;
    let result = match wait_result {
        Ok(status) => {
            if !wait_for_readers(&mut done_rx, &mut control).await
                && let Err(_closed) = cancel_tx.send(true)
            {
                // The readers are gone. No reader needs the cancel signal.
            }
            ExitResult::Code(status.code())
        }
        Err(_) => ExitResult::Failed,
    };
    finish_process(
        &exit_tx,
        &events,
        &notices,
        process_id,
        result,
        &mut control,
    )
    .await;
}

async fn wait_for_readers(
    done_rx: &mut mpsc::Receiver<()>,
    control: &mut mpsc::Receiver<ControlMessage>,
) -> bool {
    let drain = async {
        let mut drained: usize = 0;
        while drained < READER_COUNT {
            tokio::select! {
                done = done_rx.recv() => match done {
                    Some(()) => drained += 1,
                    None => return false,
                },
                message = control.recv() => match message {
                    Some(ControlMessage::Stop { reply }) => {
                        // The child has exited. The stop is complete.
                        send_stop_reply(reply, HostReply::ProcessStopped);
                    }
                    None => return false,
                },
            }
        }
        true
    };
    matches!(
        tokio::time::timeout(Duration::from_millis(PIPE_DRAIN_TIMEOUT_MS), drain).await,
        Ok(true)
    )
}

async fn finish_process(
    exit_tx: &watch::Sender<Option<ExitResult>>,
    events: &mpsc::Sender<HostEvent>,
    notices: &mpsc::Sender<HostNotice>,
    process_id: ProcessId,
    result: ExitResult,
    control: &mut mpsc::Receiver<ControlMessage>,
) {
    let exit_code = match result {
        ExitResult::Code(exit_code) => exit_code,
        ExitResult::Failed => None,
    };
    if let Err(_closed) = events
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
    answer_queued_stops(control);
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
                Some(ControlMessage::Stop { reply }) => match child.start_kill() {
                    Ok(()) => send_stop_reply(reply, HostReply::ProcessStopped),
                    Err(_) => match child.try_wait() {
                        Ok(Some(status)) => {
                            send_stop_reply(reply, HostReply::ProcessStopped);
                            return Ok(status);
                        }
                        Ok(None) | Err(_) => send_stop_reply(
                            reply,
                            HostReply::error(HostErrorTag::ProcessStopFailed),
                        ),
                    },
                },
                None => {
                    control_closed = true;
                    child.start_kill()?;
                }
            }
        }
    }
}

fn send_stop_reply(reply: oneshot::Sender<HostReply>, response: HostReply) {
    // The caller may drop its reply receiver before the stop reply.
    let _ = reply.send(response);
}

fn answer_queued_stops(control: &mut mpsc::Receiver<ControlMessage>) {
    while let Ok(ControlMessage::Stop { reply }) = control.try_recv() {
        // The child has exited. The stop is complete.
        send_stop_reply(reply, HostReply::ProcessStopped);
    }
}

fn start_failed() -> HostError {
    HostError::new(HostErrorTag::ProcessStartFailed)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::timeout;

    use super::*;

    #[tokio::test]
    async fn finish_process_sends_one_terminal_event() {
        for (result, expected_code) in [
            (ExitResult::Failed, None),
            (ExitResult::Code(Some(7)), Some(7)),
            (ExitResult::Code(None), None),
        ] {
            let (exit_tx, _exit_rx) = watch::channel(None);
            let (events_tx, mut events_rx) = mpsc::channel(4);
            let (notices_tx, _notices_rx) = mpsc::channel(4);
            let (_control_tx, mut control_rx) = mpsc::channel(1);
            finish_process(
                &exit_tx,
                &events_tx,
                &notices_tx,
                ProcessId(1),
                result,
                &mut control_rx,
            )
            .await;
            let event = timeout(Duration::from_millis(100), events_rx.recv())
                .await
                .expect("terminal event")
                .expect("event stream");
            assert_eq!(
                event,
                HostEvent::Exited {
                    process_id: ProcessId(1),
                    exit_code: expected_code,
                }
            );
            assert!(events_rx.try_recv().is_err(), "expected one terminal event");
        }
    }

    #[tokio::test]
    async fn queued_stops_answer_process_stopped() {
        let (control_tx, mut control_rx) = mpsc::channel(READER_COUNT);
        let (first_tx, first_rx) = oneshot::channel();
        let (second_tx, second_rx) = oneshot::channel();
        control_tx
            .send(ControlMessage::Stop { reply: first_tx })
            .await
            .expect("send first stop");
        control_tx
            .send(ControlMessage::Stop { reply: second_tx })
            .await
            .expect("send second stop");
        answer_queued_stops(&mut control_rx);
        assert_eq!(
            first_rx.await.expect("first reply"),
            HostReply::ProcessStopped
        );
        assert_eq!(
            second_rx.await.expect("second reply"),
            HostReply::ProcessStopped
        );
    }
}
