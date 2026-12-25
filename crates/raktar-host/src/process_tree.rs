use std::io::Error as IoError;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

#[cfg(all(windows, feature = "test-support"))]
use process_wrap::tokio::CommandWrapper;
#[cfg(unix)]
use process_wrap::tokio::ProcessGroup;
use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
#[cfg(windows)]
use process_wrap::tokio::{CreationFlags, JobObject};
#[cfg(windows)]
use std::ffi::OsString;
#[cfg(windows)]
use std::path::PathBuf;
use tokio::process::{ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

use crate::error::{HostError, HostErrorTag};
use crate::messages::{HostReply, StartProcess};
use crate::process::{ControlMessage, send_stop_reply};
use crate::task::HostConfig;

#[cfg(unix)]
const SIGNAL_TERM: i32 = 15;
#[cfg(all(unix, target_os = "linux"))]
const SIGNAL_CONTINUE: i32 = 18;
#[cfg(all(unix, not(target_os = "linux")))]
const SIGNAL_CONTINUE: i32 = 19;
#[cfg(unix)]
const ESRCH: i32 = 3;
const CHILD_POLL_INTERVAL_MS: u64 = 20;
/// Windows process creation flag that starts a console program with no console window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const TASKKILL_PROGRAM: &str = "taskkill.exe";
#[cfg(windows)]
const SYSTEM_ROOT_ENV: &str = "SystemRoot";
#[cfg(windows)]
const SYSTEM32_FOLDER: &str = "System32";
#[cfg(windows)]
const TASKKILL_PID_ARG: &str = "/PID";
#[cfg(windows)]
const TASKKILL_TREE_ARG: &str = "/T";
#[cfg(windows)]
const TASKKILL_FORCE_ARG: &str = "/F";
#[cfg(all(windows, feature = "test-support"))]
pub const SUSPENDED_SPAWN_WAIT_ENV: &str = "RAKTAR_TEST_SUSPENDED_SPAWN_WAIT";
#[cfg(all(windows, feature = "test-support"))]
const SUSPENDED_SPAWN_MARKER_EXTENSION: &str = "suspended";
#[cfg(all(windows, feature = "test-support"))]
const SUSPENDED_SPAWN_POLL_MS: u64 = 10;

pub(crate) struct ChildTree {
    child: Box<dyn ChildWrapper>,
    #[cfg(windows)]
    has_job_object: bool,
    #[cfg(windows)]
    tree_end_tool_timeout_ms: u64,
    #[cfg(all(test, windows))]
    tree_end_tool_program: Option<(String, Vec<String>)>,
}

impl ChildTree {
    pub(crate) fn spawn(request: &StartProcess, config: &HostConfig) -> Result<Self, IoError> {
        #[cfg(any(test, feature = "test-support"))]
        let refuse_job_object = config.refuse_job_object;
        #[cfg(not(any(test, feature = "test-support")))]
        let refuse_job_object = false;
        #[cfg(windows)]
        {
            let (child, has_job_object) = spawn_child(request, refuse_job_object)?;
            Ok(Self {
                child,
                has_job_object,
                tree_end_tool_timeout_ms: config.tree_end_tool_timeout_ms,
                #[cfg(test)]
                tree_end_tool_program: config.tree_end_tool_program.clone(),
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (config, refuse_job_object);
            let child = spawn_child(request)?;
            Ok(Self { child })
        }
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
    pub(crate) async fn request_normal_end(&mut self) -> Result<bool, IoError> {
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
            self.force_end().await?;
            Ok(true)
        }
    }

    pub(crate) async fn force_end(&mut self) -> Result<(), IoError> {
        #[cfg(windows)]
        if !self.has_job_object {
            self.force_tree_without_job().await?;
            return Ok(());
        }
        self.end_tree_directly()
    }

    /// End the processes the child wrapper owns.
    /// That is the Unix group, the Windows job, or one process without a job.
    fn end_tree_directly(&mut self) -> Result<(), IoError> {
        match self.child.start_kill() {
            Ok(()) => Ok(()),
            Err(error) if is_group_gone(&error) => Ok(()),
            Err(error) => Err(error),
        }
    }

    #[cfg(windows)]
    async fn force_tree_without_job(&mut self) -> Result<(), IoError> {
        if self.child.try_wait()?.is_some() {
            // Spec 05 B149: descendants can stay after the agent exits by itself.
            return Ok(());
        }
        let Some(pid) = self.child.id() else {
            return Ok(());
        };
        #[cfg(test)]
        let mut command = test_taskkill_command(pid, self.tree_end_tool_program.as_ref());
        #[cfg(not(test))]
        let mut command = taskkill_command(pid);
        let limit = Duration::from_millis(self.tree_end_tool_timeout_ms);
        let ended_tree = match tokio::time::timeout(limit, command.status()).await {
            Ok(Ok(status)) => status.success(),
            Ok(Err(_)) | Err(_) => false,
        };
        if ended_tree {
            return Ok(());
        }
        // The tool cannot start, exits nonzero, or hits its limit.
        // Each case ends the agent directly and the normal wait goes on.
        self.end_tree_directly()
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
                // Spec 05 B144: the probe runs only after the agent exit.
                // Spec 05 B151: a failed probe does not fail the wait, and the exit bound ends it.
                Err(_) => Ok(false),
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

#[cfg(unix)]
fn read_exit_after_group_signal_error(
    tree: &mut ChildTree,
    error: IoError,
) -> Result<ExitStatus, IoError> {
    // Spec 05 B143, B144 and B151: after the exit, a failed group signal keeps the exit code.
    match tree.leader_exited() {
        Ok(Some(status)) => Ok(status),
        Ok(None) => Err(error),
        Err(_read_error) => {
            // Spec 05 B143, B144 and B151: a failed exit read does not replace the
            // group-signal error. raktar-host has no logger, so the read error is
            // dropped on purpose here. The caller keeps the group-signal error and
            // its EPERM code.
            Err(error)
        }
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
fn spawn_child(
    request: &StartProcess,
    refuse_job_object: bool,
) -> Result<(Box<dyn ChildWrapper>, bool), IoError> {
    if refuse_job_object {
        let child = build_windows_command(request, false).spawn()?;
        return Ok((child, false));
    }
    let (child, fallback) = spawn_with_job_fallback(
        || build_windows_command(request, true).spawn(),
        || build_windows_command(request, false).spawn(),
    )?;
    Ok((child, !fallback))
}

#[cfg(windows)]
fn build_windows_command(request: &StartProcess, use_job: bool) -> CommandWrap {
    let mut wrapped = CommandWrap::from(base_command(request));
    wrapped.wrap(KillOnDrop);
    wrapped.wrap(CreationFlags(CREATE_NO_WINDOW));
    #[cfg(feature = "test-support")]
    if use_job {
        wrapped.wrap(SuspendedSpawnWait::from_env());
    }
    if use_job {
        wrapped.wrap(JobObject);
    }
    wrapped
}

#[cfg(all(windows, feature = "test-support"))]
#[derive(Debug)]
struct SuspendedSpawnWait {
    release_path: Option<PathBuf>,
}

#[cfg(all(windows, feature = "test-support"))]
impl SuspendedSpawnWait {
    fn from_env() -> Self {
        Self {
            release_path: std::env::var_os(SUSPENDED_SPAWN_WAIT_ENV).map(PathBuf::from),
        }
    }
}

#[cfg(all(windows, feature = "test-support"))]
impl CommandWrapper for SuspendedSpawnWait {
    fn wrap_child(
        &mut self,
        child: Box<dyn ChildWrapper>,
        _core: &CommandWrap,
    ) -> Result<Box<dyn ChildWrapper>, IoError> {
        let Some(release_path) = &self.release_path else {
            return Ok(child);
        };
        let marker_path = release_path.with_extension(SUSPENDED_SPAWN_MARKER_EXTENSION);
        std::fs::write(&marker_path, child.id().unwrap_or_default().to_string())?;
        while !release_path.exists() {
            std::thread::sleep(Duration::from_millis(SUSPENDED_SPAWN_POLL_MS));
        }
        Ok(child)
    }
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
fn taskkill_program() -> OsString {
    let Some(root) = std::env::var_os(SYSTEM_ROOT_ENV) else {
        return OsString::from(TASKKILL_PROGRAM);
    };
    let mut path = PathBuf::from(root);
    path.push(SYSTEM32_FOLDER);
    path.push(TASKKILL_PROGRAM);
    path.into_os_string()
}

#[cfg(windows)]
fn build_tool_command(program: OsString, arguments: Vec<String>) -> Command {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

#[cfg(windows)]
fn taskkill_command(pid: u32) -> Command {
    let pid_text = pid.to_string();
    let arguments = vec![
        TASKKILL_PID_ARG.to_string(),
        pid_text,
        TASKKILL_TREE_ARG.to_string(),
        TASKKILL_FORCE_ARG.to_string(),
    ];
    build_tool_command(taskkill_program(), arguments)
}

#[cfg(all(windows, test))]
fn test_taskkill_command(pid: u32, tool_override: Option<&(String, Vec<String>)>) -> Command {
    match tool_override {
        Some((program, arguments)) => {
            build_tool_command(OsString::from(program.as_str()), arguments.clone())
        }
        None => taskkill_command(pid),
    }
}

struct WaitState {
    leader_exited: Option<ExitStatus>,
    end_requested: bool,
    group_ended: bool,
    deadline: Option<Instant>,
    exit_deadline: Option<Instant>,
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
            exit_deadline: None,
            force_sent: false,
            control_closed: false,
            replies: Vec::new(),
        }
    }
}

pub(crate) struct ChildExit {
    pub(crate) status: ExitStatus,
    pub(crate) output_deadline: Instant,
}

pub(crate) async fn wait_for_child(
    tree: &mut ChildTree,
    control: &mut mpsc::Receiver<ControlMessage>,
    force: &watch::Receiver<bool>,
    input_close: &watch::Sender<bool>,
    exit_read_timeout_ms: u64,
) -> Result<ChildExit, IoError> {
    let mut state = WaitState::new();
    loop {
        match run_step(
            tree,
            control,
            force,
            input_close,
            exit_read_timeout_ms,
            &mut state,
        )
        .await
        {
            Ok(Some(status)) => {
                answer_stops(&mut state.replies, HostReply::ProcessStopped);
                let output_deadline = state.exit_deadline.unwrap_or_else(Instant::now);
                return Ok(ChildExit {
                    status,
                    output_deadline,
                });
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
    force: &watch::Receiver<bool>,
    input_close: &watch::Sender<bool>,
    exit_read_timeout_ms: u64,
    state: &mut WaitState,
) -> Result<Option<ExitStatus>, IoError> {
    let now = Instant::now();
    if state.leader_exited.is_none() {
        state.leader_exited = tree.leader_exited()?;
        if state.leader_exited.is_some() {
            record_exit_deadline(state, exit_read_timeout_ms, now);
        }
    }
    if state.leader_exited.is_some() && !state.end_requested {
        begin_natural_end(tree, state).await?;
    }
    apply_forced_end(tree, state, force, exit_read_timeout_ms).await?;
    check_force_deadline(tree, state, now, exit_read_timeout_ms).await?;
    if let Some(status) = state.leader_exited {
        if state.group_ended || tree.tree_exited()? {
            state.group_ended = true;
            return Ok(Some(status));
        }
        if state.exit_deadline.is_some_and(|deadline| now >= deadline) {
            state.group_ended = true;
            return Ok(Some(status));
        }
    }
    tokio::select! {
        _ = tokio::time::sleep(Duration::from_millis(CHILD_POLL_INTERVAL_MS)) => {}
        message = control.recv(), if !state.control_closed => {
            handle_control(tree, input_close, state, message, exit_read_timeout_ms).await?;
        }
    }
    Ok(None)
}

async fn apply_forced_end(
    tree: &mut ChildTree,
    state: &mut WaitState,
    force: &watch::Receiver<bool>,
    exit_read_timeout_ms: u64,
) -> Result<(), IoError> {
    if !*force.borrow() || state.force_sent {
        return Ok(());
    }
    state.force_sent = true;
    state.end_requested = true;
    if state.leader_exited.is_some() {
        force_end_after_exit(tree).await
    } else {
        force_end_before_exit(tree, state, exit_read_timeout_ms).await
    }
}

fn record_exit_deadline(state: &mut WaitState, exit_read_timeout_ms: u64, now: Instant) {
    let deadline = now + Duration::from_millis(exit_read_timeout_ms);
    state.exit_deadline = Some(deadline);
    state.deadline = Some(
        state
            .deadline
            .map_or(deadline, |current| current.min(deadline)),
    );
}

async fn begin_natural_end(tree: &mut ChildTree, state: &mut WaitState) -> Result<(), IoError> {
    state.end_requested = true;
    if !request_normal_end_after_exit(tree).await? {
        state.group_ended = true;
    }
    #[cfg(windows)]
    {
        state.force_sent = true;
    }
    Ok(())
}

async fn request_normal_end_before_exit(
    tree: &mut ChildTree,
    state: &mut WaitState,
    exit_read_timeout_ms: u64,
) -> Result<bool, IoError> {
    let result = tree.request_normal_end().await;
    #[cfg(unix)]
    let result = match result {
        Ok(group_present) => Ok(group_present),
        Err(error) => read_exit_after_group_signal_error(tree, error).map(|status| {
            state.leader_exited = Some(status);
            record_exit_deadline(state, exit_read_timeout_ms, Instant::now());
            true
        }),
    };
    #[cfg(not(unix))]
    let _ = (state, exit_read_timeout_ms);
    result
}

async fn force_end_before_exit(
    tree: &mut ChildTree,
    state: &mut WaitState,
    exit_read_timeout_ms: u64,
) -> Result<(), IoError> {
    let result = tree.force_end().await;
    #[cfg(unix)]
    let result = match result {
        Ok(()) => Ok(()),
        Err(error) => read_exit_after_group_signal_error(tree, error).map(|status| {
            state.leader_exited = Some(status);
            record_exit_deadline(state, exit_read_timeout_ms, Instant::now());
        }),
    };
    #[cfg(not(unix))]
    let _ = (state, exit_read_timeout_ms);
    result
}

#[cfg(unix)]
async fn request_normal_end_after_exit(tree: &mut ChildTree) -> Result<bool, IoError> {
    // Spec 05 B143 and B144: after the agent exit, a failed group signal does not fail the wait.
    // Spec 05 B151: the exit bound ends the wait in that case.
    Ok(tree.request_normal_end().await.unwrap_or(true))
}

#[cfg(not(unix))]
async fn request_normal_end_after_exit(tree: &mut ChildTree) -> Result<bool, IoError> {
    tree.request_normal_end().await
}

#[cfg(unix)]
async fn force_end_after_exit(tree: &mut ChildTree) -> Result<(), IoError> {
    // Spec 05 B144 and B151: the error is dropped on purpose after the agent exit.
    tree.force_end().await.ok();
    Ok(())
}

#[cfg(not(unix))]
async fn force_end_after_exit(tree: &mut ChildTree) -> Result<(), IoError> {
    tree.force_end().await
}

async fn check_force_deadline(
    tree: &mut ChildTree,
    state: &mut WaitState,
    now: Instant,
    exit_read_timeout_ms: u64,
) -> Result<(), IoError> {
    let Some(deadline) = state.deadline else {
        return Ok(());
    };
    if state.force_sent || now < deadline {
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
        if state.leader_exited.is_some() {
            force_end_after_exit(tree).await?;
        } else {
            force_end_before_exit(tree, state, exit_read_timeout_ms).await?;
        }
    }
    state.force_sent = true;
    Ok(())
}

async fn handle_control(
    tree: &mut ChildTree,
    input_close: &watch::Sender<bool>,
    state: &mut WaitState,
    message: Option<ControlMessage>,
    exit_read_timeout_ms: u64,
) -> Result<(), IoError> {
    match message {
        Some(ControlMessage::Stop { grace_ms, reply }) => {
            close_agent_input(input_close);
            request_stop(tree, state, grace_ms, reply, exit_read_timeout_ms).await
        }
        None => {
            state.control_closed = true;
            close_agent_input(input_close);
            if state.leader_exited.is_some() {
                force_end_after_exit(tree).await?;
            } else {
                force_end_before_exit(tree, state, exit_read_timeout_ms).await?;
            }
            state.force_sent = true;
            Ok(())
        }
    }
}

async fn request_stop(
    tree: &mut ChildTree,
    state: &mut WaitState,
    grace_ms: u64,
    reply: oneshot::Sender<HostReply>,
    exit_read_timeout_ms: u64,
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
        if !request_normal_end_before_exit(tree, state, exit_read_timeout_ms).await? {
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
mod tests;

#[cfg(all(test, unix))]
mod unix_tests;
