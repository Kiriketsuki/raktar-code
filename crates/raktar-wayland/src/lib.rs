#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! Safe Wayland activation helper for a second app start.
//!
//! The crate is empty on Windows and macOS.

#[cfg(any(test, target_os = "linux"))]
mod time_limit;
#[cfg(any(test, target_os = "linux"))]
mod token;

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "linux")]
pub use linux::{ActivateError, activate_window};
