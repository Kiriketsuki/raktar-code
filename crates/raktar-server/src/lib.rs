#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! Raktar Code environment server.
//!
//! This crate owns startup for one server process and one state home.
//! Every failure is returned as a value.

mod catalog_migration;
pub mod command_task;
pub mod environment_parts;
pub mod error;
pub mod follow_up_task;
mod history_page;
mod host_link;
pub mod http;
pub mod identity;
mod lock;
pub mod logging;
pub mod machine_name;
pub mod owner;
pub mod profile;
mod project_folder;
mod provider_driver_migration;
pub mod provider_ready;
pub mod provider_worker;
pub mod runtime;
mod sensitive_migration;
mod settings_file;
mod startup;
pub mod startup_paths;
pub mod state_home;
pub mod store_task;
#[cfg(feature = "test-support")]
mod store_task_counters;
#[cfg(feature = "test-support")]
mod store_task_faults;
#[cfg(feature = "test-support")]
pub mod test_actions;
#[cfg(feature = "test-support")]
pub mod test_gates;
mod thread_conversation;
pub mod thread_parts;
pub mod timestamp;
pub mod turn_start;
mod value_reconcile;
pub mod value_records;
pub mod workspace_folders;

pub use startup::run;

/// Protocol version of the local wire protocol.
pub const PROTOCOL_VERSION: u32 = 1;
