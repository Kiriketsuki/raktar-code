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
//! This crate defines the local launch message, the stop request line,
//! the readiness and migration progress reports, the startup secret rules
//! and the startup token check.
//! The desktop shell and the server share these definitions.
//! Every failure is returned as a value.

mod launch;
mod line;
mod progress;
mod readiness;
mod stop;
mod token;

pub use launch::{
    LaunchError, LaunchInput, LaunchMessage, MAX_LAUNCH_MESSAGE_BYTES, MIN_STARTUP_SECRET_LENGTH,
    read_launch_message, validate_startup_secret, write_launch_message,
};
pub use progress::{
    MAX_MIGRATION_PROGRESS_REPORT_BYTES, MIGRATING_STATE, MigrationProgressReport, ProgressError,
    ServerReport, ServerReportError, read_migration_progress_report, read_server_report,
    write_migration_progress_report,
};
pub use readiness::{
    MAX_READINESS_REPORT_BYTES, READY_STATE, ReadinessError, ReadinessReport,
    read_readiness_report, write_readiness_report,
};
pub use stop::{
    MAX_STOP_REQUEST_BYTES, StopError, StopInput, read_stop_request, write_stop_request,
};
pub use token::{STARTUP_WINDOW_SECONDS, TokenError, derive_startup_token, verify_startup_token};
