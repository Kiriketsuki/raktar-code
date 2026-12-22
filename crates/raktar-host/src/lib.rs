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
mod messages;
mod process;
mod process_tree;
mod resolve;
mod task;

pub use error::{HostError, HostErrorTag};
pub use messages::{
    EnvironmentVariable, HostCall, HostEvent, HostReply, OutputStream, ProcessId, StartProcess,
};
pub use resolve::{resolve_executable, trim_outer_white_space};
pub use task::{
    DEFAULT_CALL_CAPACITY, DEFAULT_EVENT_CAPACITY, DEFAULT_INPUT_CAPACITY,
    DEFAULT_OUTPUT_CHUNK_BYTES, DEFAULT_STOP_GRACE_MS, DEFAULT_WAIT_TIMEOUT_MS, HostConfig,
    HostEvents, HostHandle, HostTask, spawn_host,
};
