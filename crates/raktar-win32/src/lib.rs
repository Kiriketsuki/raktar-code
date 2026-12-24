//! Safe Windows helpers for process control.
//!
//! The crate is empty on macOS and Linux.

#[cfg(windows)]
mod server_job;

#[cfg(windows)]
pub use server_job::begin_server_job;
