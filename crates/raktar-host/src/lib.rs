#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! Host process control behind plain data messages and local executable resolution.

mod error;
#[cfg_attr(not(windows), allow(dead_code))]
mod file_open_rule;
mod git;
mod git_diff;
mod git_parse;
mod git_state;
mod messages;
mod process;
mod process_capture;
mod process_tree;
mod resolve;
#[cfg(windows)]
mod server_job;
mod task;
mod task_file;
mod task_git;

#[cfg(all(test, windows))]
mod agent_exit_tests;

pub use error::{HostError, HostErrorTag};
pub use git::{
    DEFAULT_GIT_TIMEOUT_MS, MAX_GIT_LIST_OUTPUT_BYTES, MAX_GIT_SHORT_OUTPUT_BYTES,
    MAX_UNTRACKED_FILE_BYTES,
};
pub use git_parse::{
    MAX_PATCH_BYTES, StatusPath, parse_numstat, parse_status_paths, patch_change_kind,
};
pub use messages::{
    ChangedFile, EnvironmentVariable, FileChange, FileChangeKind, FileContent, FileContentRequest,
    FileDiff, FileDiffRequest, FileIdentity, HostCall, HostEvent, HostReply, OutputStream,
    ProcessId, RepositoryState, RepositoryStateRequest, StartProcess,
};
#[cfg(all(windows, feature = "test-support"))]
pub use process_tree::SUSPENDED_SPAWN_WAIT_ENV;
pub use resolve::{resolve_executable, trim_outer_white_space};
#[cfg(windows)]
pub use server_job::{ServerJob, ServerJobError, begin_server_job};
pub use task::{
    DEFAULT_CALL_CAPACITY, DEFAULT_EVENT_CAPACITY, DEFAULT_EXIT_READ_TIMEOUT_MS,
    DEFAULT_GIT_EXECUTABLE, DEFAULT_INPUT_CAPACITY, DEFAULT_OUTPUT_CHUNK_BYTES,
    DEFAULT_STOP_GRACE_MS, DEFAULT_TREE_END_TOOL_TIMEOUT_MS, DEFAULT_WAIT_TIMEOUT_MS, HostConfig,
    HostEvents, HostForceHandle, HostHandle, HostTask, MAX_CONCURRENT_GIT_READS, spawn_host,
};
pub use task_file::file_identity;
