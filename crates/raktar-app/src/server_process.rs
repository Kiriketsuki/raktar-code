use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use raktar_launch::{
    LaunchMessage, ReadinessError, ReadinessReport, StopError, read_readiness_report,
    write_launch_message, write_stop_request,
};

use crate::launcher::LauncherError;
use crate::supervision::{ChildExit, ShutdownDecision, shutdown_decision};

const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(10);
const KILL_REAP_TIMEOUT: Duration = Duration::from_secs(5);
const MIGRATION_PROGRESS_MARKER: &str = "\"event\":\"migration_progress\"";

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

pub(crate) struct ActiveChild {
    child: Child,
    stdin: Option<ChildStdin>,
    readiness: Receiver<Result<ReadinessReport, ReadinessError>>,
    readiness_closed: bool,
    progress: Receiver<()>,
    progress_closed: bool,
}

impl ActiveChild {
    pub(crate) fn spawn(binary: &Path, message: &LaunchMessage) -> Result<Self, LauncherError> {
        let mut command = Command::new(binary);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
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
        let readiness = match spawn_readiness_reader(stdout) {
            Ok(receiver) => receiver,
            Err(error) => {
                terminate_raw(&mut child);
                return Err(error);
            }
        };
        let progress = match spawn_progress_reader(stderr) {
            Ok(receiver) => receiver,
            Err(error) => {
                terminate_raw(&mut child);
                return Err(error);
            }
        };
        Ok(Self {
            child,
            stdin: Some(stdin),
            readiness,
            readiness_closed: false,
            progress,
            progress_closed: false,
        })
    }

    pub(crate) fn take_readiness(&mut self) -> Option<Result<ReadinessReport, ReadinessError>> {
        if self.readiness_closed {
            return None;
        }
        match self.readiness.try_recv() {
            Ok(result) => {
                self.readiness_closed = true;
                Some(result)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.readiness_closed = true;
                None
            }
        }
    }

    pub(crate) fn take_migration_progress(&mut self) -> bool {
        if self.progress_closed {
            return false;
        }
        let mut saw_progress = false;
        loop {
            match self.progress.try_recv() {
                Ok(()) => saw_progress = true,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.progress_closed = true;
                    break;
                }
            }
        }
        saw_progress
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

    pub(crate) fn shutdown(mut self) -> Result<(), LauncherError> {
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
            if shutdown_decision(Duration::ZERO, elapsed) == ShutdownDecision::Kill {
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

fn spawn_readiness_reader(
    stdout: ChildStdout,
) -> Result<Receiver<Result<ReadinessReport, ReadinessError>>, LauncherError> {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::Builder::new()
        .name("server-readiness".to_string())
        .spawn(move || {
            let mut reader = BufReader::new(stdout);
            let result = read_readiness_report(&mut reader);
            // The receiver closes when the shell stops listening on quit.
            let _ = sender.send(result);
        })
        .map_err(|error| LauncherError::ThreadFailed(error.kind()))?;
    drop(handle);
    Ok(receiver)
}

fn spawn_progress_reader(stderr: ChildStderr) -> Result<Receiver<()>, LauncherError> {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::Builder::new()
        .name("server-stderr".to_string())
        .spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines() {
                let Ok(line) = line else {
                    break;
                };
                if line.contains(MIGRATION_PROGRESS_MARKER) && sender.send(()).is_err() {
                    break;
                }
            }
        })
        .map_err(|error| LauncherError::ThreadFailed(error.kind()))?;
    drop(handle);
    Ok(receiver)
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
