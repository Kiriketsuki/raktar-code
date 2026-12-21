#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! # Launch protocol
//!
//! This crate defines the local launch message, the readiness report,
//! the startup secret rules and the startup token derivation and check.
//! The desktop shell and the server share these definitions.
//! Every failure is returned as a value.

mod launch;
mod line;
mod readiness;
mod token;

pub use launch::{
    LaunchError, LaunchInput, LaunchMessage, MAX_LAUNCH_MESSAGE_BYTES, MIN_STARTUP_SECRET_LENGTH,
    read_launch_message, validate_startup_secret, write_launch_message,
};
pub use readiness::{
    MAX_READINESS_REPORT_BYTES, READY_STATE, ReadinessError, ReadinessReport,
    read_readiness_report, write_readiness_report,
};
pub use token::{STARTUP_WINDOW_SECONDS, TokenError, derive_startup_token, verify_startup_token};
