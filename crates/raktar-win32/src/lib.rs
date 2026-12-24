//! Safe Windows helpers for process control.
//!
//! The crate is empty on macOS and Linux.

#[cfg(windows)]
mod foreground;
#[cfg(windows)]
mod server_job;

#[cfg(windows)]
pub use foreground::allow_foreground;
#[cfg(windows)]
pub use server_job::begin_server_job;

/// Lets the running app bring its window to the front for a second start.
#[cfg(not(windows))]
pub fn allow_foreground(_process_id: u32) -> Result<(), &'static str> {
    Ok(())
}
