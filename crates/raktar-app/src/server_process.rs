use std::io::{BufRead, BufReader};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use raktar_launch::{
    LaunchMessage, ReadinessReport, ServerReport, ServerReportError, StopError, read_server_report,
    write_launch_message, write_stop_request,
};

use crate::launcher::{LauncherError, MigrationReport};
use crate::supervision::{ChildExit, ShutdownDecision, shutdown_decision};

const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(10);
const KILL_REAP_TIMEOUT: Duration = Duration::from_secs(5);

/// Microsoft process creation flag that starts the server without a console window.
/// https://learn.microsoft.com/en-us/windows/win32/procthread/process-creation-flags
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

struct RawParts {
    stdin: ChildStdin,
    stdout: ChildStdout,
    stderr: ChildStderr,
}

enum ExitWait {
    Exited,
    TimedOut,
    Failed(std::io::ErrorKind),
}

pub(crate) enum ServerStreamEvent {
    Readiness(ReadinessReport),
    Migration(MigrationReport),
    Error(ServerReportError),
}

pub(crate) struct ActiveChild {
    child: Child,
    stdin: Option<ChildStdin>,
    reports: Receiver<ServerStreamEvent>,
    reports_closed: bool,
}

impl ActiveChild {
    pub(crate) fn spawn(
        binary: &Path,
        working_folder: &Path,
        message: &LaunchMessage,
    ) -> Result<Self, LauncherError> {
        let mut command = server_command(binary, working_folder);
        let mut child = command
            .spawn()
            .map_err(|error| LauncherError::SpawnFailed(error.kind()))?;
        let parts = match take_parts(&mut child) {
            Ok(parts) => parts,
            Err(error) => {
                terminate_raw(&mut child);
                return Err(error);
            }
        };
        let RawParts {
            mut stdin,
            stdout,
            stderr,
        } = parts;
        if let Err(error) = write_launch_message(&mut stdin, message) {
            terminate_raw(&mut child);
            return Err(LauncherError::Launch(error));
        }
        let reports = match spawn_report_reader(stdout) {
            Ok(receiver) => receiver,
            Err(error) => {
                terminate_raw(&mut child);
                return Err(error);
            }
        };
        if let Err(error) = spawn_stderr_drain(stderr) {
            terminate_raw(&mut child);
            return Err(error);
        }
        Ok(Self {
            child,
            stdin: Some(stdin),
            reports,
            reports_closed: false,
        })
    }

    pub(crate) fn drain_stream_events(&mut self) -> Vec<ServerStreamEvent> {
        if self.reports_closed {
            return Vec::new();
        }
        let mut events = Vec::new();
        loop {
            match self.reports.try_recv() {
                Ok(event) => events.push(event),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.reports_closed = true;
                    break;
                }
            }
        }
        events
    }

    pub(crate) fn try_exit(&mut self) -> Result<Option<ChildExit>, std::io::ErrorKind> {
        match self.child.try_wait() {
            Ok(Some(status)) => {
                let exit = match status.code() {
                    Some(code) => ChildExit::Code(code),
                    None => ChildExit::Killed,
                };
                Ok(Some(exit))
            }
            Ok(None) => Ok(None),
            Err(error) => Err(error.kind()),
        }
    }

    pub(crate) fn shutdown(mut self, wait_timeout: Duration) -> Result<(), LauncherError> {
        if let Err(error) = self.request_stop() {
            return Err(LauncherError::Stop(error));
        }
        let started = Instant::now();
        loop {
            match self.try_exit() {
                Ok(Some(_)) => return Ok(()),
                Ok(None) => {}
                Err(kind) => return Err(LauncherError::WaitFailed(kind)),
            }
            let elapsed = started.elapsed();
            if shutdown_decision(Duration::ZERO, elapsed, wait_timeout) == ShutdownDecision::Kill {
                break;
            }
            std::thread::sleep(EXIT_POLL_INTERVAL);
        }
        self.kill_and_wait()
    }

    fn request_stop(&mut self) -> Result<(), StopError> {
        let Some(mut stdin) = self.stdin.take() else {
            return Err(StopError::WriteFailed);
        };
        write_stop_request(&mut stdin)
    }

    fn kill(&mut self) -> Result<(), std::io::ErrorKind> {
        self.child.kill().map_err(|error| error.kind())
    }

    fn kill_and_wait(&mut self) -> Result<(), LauncherError> {
        match self.kill() {
            Ok(()) => self.wait_after_kill(),
            Err(kind) => match self.wait_for_exit(KILL_REAP_TIMEOUT) {
                ExitWait::Exited => Ok(()),
                ExitWait::TimedOut | ExitWait::Failed(_) => Err(LauncherError::KillFailed(kind)),
            },
        }
    }

    fn wait_after_kill(&mut self) -> Result<(), LauncherError> {
        match self.wait_for_exit(KILL_REAP_TIMEOUT) {
            ExitWait::Exited => Ok(()),
            ExitWait::TimedOut => Err(LauncherError::ReapTimeout),
            ExitWait::Failed(kind) => Err(LauncherError::WaitFailed(kind)),
        }
    }

    fn wait_for_exit(&mut self, timeout: Duration) -> ExitWait {
        let started = Instant::now();
        loop {
            match self.try_exit() {
                Ok(Some(_)) => return ExitWait::Exited,
                Ok(None) => {}
                Err(kind) => return ExitWait::Failed(kind),
            }
            if started.elapsed() >= timeout {
                return ExitWait::TimedOut;
            }
            std::thread::sleep(EXIT_POLL_INTERVAL);
        }
    }
}

impl Drop for ActiveChild {
    fn drop(&mut self) {
        match self.try_exit() {
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => {
                match self.kill() {
                    Ok(()) => {}
                    Err(_) => {
                        // Kill failed during cleanup. The bounded wait below still tries to reap.
                    }
                }
                // Drop cannot return errors, so the bounded wait is best effort.
                let _ = self.wait_for_exit(KILL_REAP_TIMEOUT);
            }
        }
    }
}

fn take_parts(child: &mut Child) -> Result<RawParts, LauncherError> {
    let stdin = child.stdin.take().ok_or(LauncherError::ChildPipeMissing)?;
    let stdout = child.stdout.take().ok_or(LauncherError::ChildPipeMissing)?;
    let stderr = child.stderr.take().ok_or(LauncherError::ChildPipeMissing)?;
    Ok(RawParts {
        stdin,
        stdout,
        stderr,
    })
}

fn spawn_report_reader(stdout: ChildStdout) -> Result<Receiver<ServerStreamEvent>, LauncherError> {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::Builder::new()
        .name("server-reports".to_string())
        .spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                match read_server_report(&mut reader) {
                    Ok(Some(report)) => {
                        let event = match report {
                            ServerReport::Readiness(report) => ServerStreamEvent::Readiness(report),
                            ServerReport::MigrationStart(_) => {
                                ServerStreamEvent::Migration(MigrationReport::Start)
                            }
                            ServerReport::MigrationStep(report) => {
                                ServerStreamEvent::Migration(MigrationReport::Step {
                                    step_number: report.step_number,
                                    step_count: report.step_count,
                                    long_step: report.long_step,
                                })
                            }
                            ServerReport::MigrationFinish(_) => {
                                ServerStreamEvent::Migration(MigrationReport::Finish)
                            }
                        };
                        if sender.send(event).is_err() {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        // The receiver may be gone after quit. The stream error ends reading.
                        let _ = sender.send(ServerStreamEvent::Error(error));
                        break;
                    }
                }
            }
        })
        .map_err(|error| LauncherError::ThreadFailed(error.kind()))?;
    drop(handle);
    Ok(receiver)
}

fn spawn_stderr_drain(stderr: ChildStderr) -> Result<(), LauncherError> {
    let handle = std::thread::Builder::new()
        .name("server-stderr".to_string())
        .spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines() {
                let Ok(line) = line else {
                    break;
                };
                crate::app_log_writer::log_server_line(&line);
            }
        })
        .map_err(|error| LauncherError::ThreadFailed(error.kind()))?;
    drop(handle);
    Ok(())
}

fn terminate_raw(child: &mut Child) {
    // Cleanup after a failed launch. A bounded wait below observes exit.
    let _ = child.kill();
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) => {}
        }
        if started.elapsed() >= KILL_REAP_TIMEOUT {
            return;
        }
        std::thread::sleep(EXIT_POLL_INTERVAL);
    }
}

fn base_server_command(binary: &Path, working_folder: &Path) -> Command {
    let mut command = Command::new(binary);
    command
        .current_dir(working_folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

#[cfg(windows)]
fn server_command(binary: &Path, working_folder: &Path) -> Command {
    let mut command = base_server_command(binary, working_folder);
    command.creation_flags(server_creation_flags());
    command
}

#[cfg(windows)]
fn server_creation_flags() -> u32 {
    CREATE_NO_WINDOW
}

#[cfg(not(windows))]
fn server_command(binary: &Path, working_folder: &Path) -> Command {
    base_server_command(binary, working_folder)
}

#[cfg(all(test, windows))]
mod tests {
    use super::{CREATE_NO_WINDOW, server_creation_flags};

    #[test]
    fn windows_server_command_uses_create_no_window_flag() {
        assert_eq!(CREATE_NO_WINDOW, 0x0800_0000);
        assert_eq!(server_creation_flags(), CREATE_NO_WINDOW);
    }
}
