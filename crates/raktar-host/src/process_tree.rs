use std::io::Error as IoError;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

#[cfg(windows)]
use process_wrap::tokio::JobObject;
#[cfg(unix)]
use process_wrap::tokio::ProcessGroup;
use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

use crate::error::{HostError, HostErrorTag};
use crate::messages::{HostReply, StartProcess};
use crate::process::{ControlMessage, send_stop_reply};
use crate::task::DEFAULT_STOP_GRACE_MS;

#[cfg(unix)]
const SIGNAL_TERM: i32 = 15;
#[cfg(all(unix, target_os = "linux"))]
const SIGNAL_CONTINUE: i32 = 18;
#[cfg(all(unix, not(target_os = "linux")))]
const SIGNAL_CONTINUE: i32 = 19;
#[cfg(unix)]
const ESRCH: i32 = 3;
const CHILD_POLL_INTERVAL_MS: u64 = 20;
#[cfg(windows)]
const JOB_FALLBACK_WARNING: &str =
    "warning: Windows refused the job object, so the agent starts without a job";

pub(crate) struct ChildTree {
    child: Box<dyn ChildWrapper>,
}

impl ChildTree {
    pub(crate) fn spawn(request: &StartProcess) -> Result<Self, IoError> {
        let child = spawn_child(request)?;
        Ok(Self { child })
    }

    pub(crate) fn take_stdin(&mut self) -> Option<ChildStdin> {
        self.child.stdin().take()
    }

    pub(crate) fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout().take()
    }

    pub(crate) fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.child.stderr().take()
    }

    pub(crate) fn leader_exited(&mut self) -> Result<Option<ExitStatus>, IoError> {
        self.child.inner_mut().try_wait()
    }

    /// Start the normal end of the tree. Returns false when no member is left.
    pub(crate) fn request_normal_end(&mut self) -> Result<bool, IoError> {
        #[cfg(unix)]
        {
            match self.child.signal(SIGNAL_TERM) {
                Ok(()) => Ok(true),
                Err(error) if is_group_gone(&error) => Ok(false),
                Err(error) => Err(error),
            }
        }
        #[cfg(windows)]
        {
            if self.child.try_wait()?.is_some() {
                return Ok(false);
            }
            self.force_end()?;
            Ok(true)
        }
    }

    pub(crate) fn force_end(&mut self) -> Result<(), IoError> {
        match self.child.start_kill() {
            Ok(()) => Ok(()),
            Err(error) if is_group_gone(&error) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Check whether every process of the tree has ended.
    pub(crate) fn tree_exited(&mut self) -> Result<bool, IoError> {
        #[cfg(unix)]
        {
            // The wrapper sends signals to the group, not to one process.
            // Signal 0 is not available through the wrapper, so the probe keeps SIGCONT.
            // The probe runs only after the end signal. A continue helps there.
            match self.child.signal(SIGNAL_CONTINUE) {
                Ok(()) => Ok(false),
                Err(error) if is_group_gone(&error) => Ok(true),
                Err(error) => Err(error),
            }
        }
        #[cfg(windows)]
        {
            Ok(self.child.try_wait()?.is_some())
        }
    }
}

fn is_group_gone(error: &IoError) -> bool {
    #[cfg(unix)]
    {
        error.raw_os_error() == Some(ESRCH)
    }
    #[cfg(not(unix))]
    {
        let _ = error;
        false
    }
}

fn base_command(request: &StartProcess) -> Command {
    let mut command = Command::new(&request.program);
    command.args(&request.arguments).envs(
        request
            .environment
            .iter()
            .map(|variable| (variable.name.as_str(), variable.value.as_str())),
    );
    for name in &request.remove_environment {
        command.env_remove(name);
    }
    command
        .current_dir(&request.working_folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

pub(crate) fn validate_start_process(request: &StartProcess) -> Result<(), HostError> {
    let program = Path::new(&request.program);
    if request.program.trim().is_empty() || request.program.contains('\0') || !program.is_absolute()
    {
        return Err(HostError::new(HostErrorTag::InvalidProgram));
    }
    #[cfg(windows)]
    if crate::resolve::is_batch_file(program) {
        return Err(HostError::new(HostErrorTag::BatchFileUnsupported));
    }
    if request
        .arguments
        .iter()
        .any(|argument| argument.contains('\0'))
    {
        return Err(HostError::new(HostErrorTag::InvalidArgument));
    }
    let folder = Path::new(&request.working_folder);
    if request.working_folder.trim().is_empty()
        || request.working_folder.contains('\0')
        || !folder.is_absolute()
    {
        return Err(HostError::new(HostErrorTag::InvalidWorkingFolder));
    }
    let bad_environment = request.environment.iter().any(|variable| {
        variable.name.is_empty()
            || variable.name.contains('=')
            || variable.name.contains('\0')
            || variable.value.contains('\0')
    }) || request
        .remove_environment
        .iter()
        .any(|name| name.is_empty() || name.contains('=') || name.contains('\0'));
    if bad_environment {
        return Err(HostError::new(HostErrorTag::InvalidEnvironment));
    }
    Ok(())
}

#[cfg(unix)]
fn spawn_child(request: &StartProcess) -> Result<Box<dyn ChildWrapper>, IoError> {
    let mut wrapped = CommandWrap::from(base_command(request));
    wrapped.wrap(KillOnDrop);
    wrapped.wrap(ProcessGroup::leader());
    wrapped.spawn()
}

#[cfg(windows)]
fn spawn_child(request: &StartProcess) -> Result<Box<dyn ChildWrapper>, IoError> {
    let (child, fallback) = spawn_with_job_fallback(
        || build_windows_command(request, true).spawn(),
        || build_windows_command(request, false).spawn(),
    )?;
    if fallback {
        write_job_fallback_warning();
    }
    Ok(child)
}

#[cfg(windows)]
fn build_windows_command(request: &StartProcess, use_job: bool) -> CommandWrap {
    let mut wrapped = CommandWrap::from(base_command(request));
    wrapped.wrap(KillOnDrop);
    if use_job {
        wrapped.wrap(JobObject);
    }
    wrapped
}

#[cfg(windows)]
fn spawn_with_job_fallback<T>(
    spawn_job: impl FnOnce() -> Result<T, IoError>,
    spawn_plain: impl FnOnce() -> Result<T, IoError>,
) -> Result<(T, bool), IoError> {
    match spawn_job() {
        Ok(child) => Ok((child, false)),
        Err(job_error) => match spawn_plain() {
            Ok(child) => Ok((child, true)),
            Err(_) => Err(job_error),
        },
    }
}

#[cfg(windows)]
fn write_job_fallback_warning() {
    use std::io::Write;

    let mut stderr = std::io::stderr().lock();
    if writeln!(stderr, "{JOB_FALLBACK_WARNING}").is_err() {
        // A closed stderr has no place to receive the warning.
    }
}

struct WaitState {
    leader_exited: Option<ExitStatus>,
    end_requested: bool,
    group_ended: bool,
    deadline: Option<Instant>,
    force_sent: bool,
    control_closed: bool,
    replies: Vec<oneshot::Sender<HostReply>>,
}

impl WaitState {
    fn new() -> Self {
        Self {
            leader_exited: None,
            end_requested: false,
            group_ended: false,
            deadline: None,
            force_sent: false,
            control_closed: false,
            replies: Vec::new(),
        }
    }
}

pub(crate) async fn wait_for_child(
    tree: &mut ChildTree,
    control: &mut mpsc::Receiver<ControlMessage>,
    input_close: &watch::Sender<bool>,
) -> Result<ExitStatus, IoError> {
    let mut state = WaitState::new();
    loop {
        match run_step(tree, control, input_close, &mut state).await {
            Ok(Some(status)) => {
                answer_stops(&mut state.replies, HostReply::ProcessStopped);
                return Ok(status);
            }
            Ok(None) => {}
            Err(error) => {
                let response = HostReply::error(HostErrorTag::ProcessStopFailed);
                answer_stops(&mut state.replies, response);
                return Err(error);
            }
        }
    }
}

async fn run_step(
    tree: &mut ChildTree,
    control: &mut mpsc::Receiver<ControlMessage>,
    input_close: &watch::Sender<bool>,
    state: &mut WaitState,
) -> Result<Option<ExitStatus>, IoError> {
    if state.leader_exited.is_none() {
        state.leader_exited = tree.leader_exited()?;
    }
    if state.leader_exited.is_some() && !state.end_requested {
        begin_natural_end(tree, state)?;
    }
    check_force_deadline(tree, state)?;
    if let Some(status) = state.leader_exited
        && (state.group_ended || tree.tree_exited()?)
    {
        state.group_ended = true;
        return Ok(Some(status));
    }
    tokio::select! {
        _ = tokio::time::sleep(Duration::from_millis(CHILD_POLL_INTERVAL_MS)) => {}
        message = control.recv(), if !state.control_closed => {
            handle_control(tree, input_close, state, message)?;
        }
    }
    Ok(None)
}

fn begin_natural_end(tree: &mut ChildTree, state: &mut WaitState) -> Result<(), IoError> {
    state.end_requested = true;
    if !tree.request_normal_end()? {
        state.group_ended = true;
    }
    #[cfg(windows)]
    {
        state.force_sent = true;
    }
    if state.deadline.is_none() && !state.group_ended {
        let grace = Duration::from_millis(DEFAULT_STOP_GRACE_MS);
        state.deadline = Some(Instant::now() + grace);
    }
    Ok(())
}

fn check_force_deadline(tree: &mut ChildTree, state: &mut WaitState) -> Result<(), IoError> {
    let Some(deadline) = state.deadline else {
        return Ok(());
    };
    if state.force_sent || Instant::now() < deadline {
        return Ok(());
    }
    let still_present = if state.group_ended {
        false
    } else if state.leader_exited.is_some() {
        !tree.tree_exited()?
    } else {
        true
    };
    if still_present {
        tree.force_end()?;
    }
    state.force_sent = true;
    Ok(())
}

fn handle_control(
    tree: &mut ChildTree,
    input_close: &watch::Sender<bool>,
    state: &mut WaitState,
    message: Option<ControlMessage>,
) -> Result<(), IoError> {
    match message {
        Some(ControlMessage::Stop { grace_ms, reply }) => {
            close_agent_input(input_close);
            request_stop(tree, state, grace_ms, reply)
        }
        None => {
            state.control_closed = true;
            close_agent_input(input_close);
            tree.force_end()?;
            state.force_sent = true;
            Ok(())
        }
    }
}

fn request_stop(
    tree: &mut ChildTree,
    state: &mut WaitState,
    grace_ms: u64,
    reply: oneshot::Sender<HostReply>,
) -> Result<(), IoError> {
    let first_stop = state.replies.is_empty();
    state.replies.push(reply);
    let stop_deadline = Instant::now() + Duration::from_millis(grace_ms);
    if first_stop {
        state.deadline = Some(
            state
                .deadline
                .map_or(stop_deadline, |deadline| deadline.min(stop_deadline)),
        );
    }
    if state.leader_exited.is_none() && !state.end_requested {
        state.end_requested = true;
        if !tree.request_normal_end()? {
            state.group_ended = true;
        }
        #[cfg(windows)]
        {
            state.force_sent = true;
        }
    }
    Ok(())
}

fn close_agent_input(input_close: &watch::Sender<bool>) {
    if input_close.send(true).is_err() {
        // The input task has already ended and dropped its receiver.
    }
}

fn answer_stops(replies: &mut Vec<oneshot::Sender<HostReply>>, response: HostReply) {
    for reply in replies.drain(..) {
        send_stop_reply(reply, response.clone());
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn windows_job_fallback_retries_without_job() {
        let result = spawn_with_job_fallback(
            || -> Result<&'static str, IoError> { Err(IoError::other("job refused")) },
            || Ok("child"),
        );
        assert_eq!(result.expect("fallback child"), ("child", true));
    }

    #[test]
    fn windows_job_success_skips_fallback() {
        let result = spawn_with_job_fallback(
            || Ok("child"),
            || -> Result<&'static str, IoError> { panic!("fallback must not run") },
        );
        assert_eq!(result.expect("job child"), ("child", false));
    }

    #[test]
    fn windows_fallback_keeps_job_error_when_plain_spawn_fails() {
        let result = spawn_with_job_fallback::<&'static str>(
            || Err(IoError::other("job refused")),
            || Err(IoError::other("plain failed")),
        );
        let error = result.expect_err("spawn error");
        assert!(error.to_string().contains("job refused"));
    }
}
