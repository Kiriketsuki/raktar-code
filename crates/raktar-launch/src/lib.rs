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
//! the readiness and migration reports, the startup secret rules
//! and the startup token check.
//! The desktop shell and the server share these definitions.
//! Every failure is returned as a value.

mod home_folder;
mod launch;
mod line;
mod migration_report;
mod readiness;
mod server_report;
mod stop;
mod token;

pub use home_folder::{HomeFolderError, home_folder, home_folder_from_env};
pub use launch::{
    LaunchError, LaunchInput, LaunchMessage, MAX_LAUNCH_MESSAGE_BYTES, MIN_STARTUP_SECRET_LENGTH,
    read_launch_message, validate_startup_secret, write_launch_message,
};
pub use migration_report::{
    MAX_MIGRATION_REPORT_BYTES, MIGRATION_FINISH_STATE, MIGRATION_START_STATE,
    MIGRATION_STEP_STATE, MigrationFinishReport, MigrationReportError, MigrationStartReport,
    MigrationStepReport, read_migration_finish_report, read_migration_start_report,
    read_migration_step_report, write_migration_finish_report, write_migration_start_report,
    write_migration_step_report,
};
pub use readiness::{
    MAX_READINESS_REPORT_BYTES, READY_STATE, ReadinessError, ReadinessReport,
    read_readiness_report, write_readiness_report,
};
pub use server_report::{ServerReport, ServerReportError, read_server_report};
pub use stop::{
    MAX_STOP_REQUEST_BYTES, StopError, StopInput, read_stop_request, write_stop_request,
};
pub use token::{STARTUP_WINDOW_SECONDS, TokenError, derive_startup_token, verify_startup_token};
