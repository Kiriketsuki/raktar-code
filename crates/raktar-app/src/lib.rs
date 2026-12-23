#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! Desktop shell modules for the local server launch and saved local state.

pub mod appearance;
pub mod dialog;
pub mod launcher;
pub mod list_panel;
pub mod local_connection;
pub mod local_state;
pub mod menu;
pub mod notice_view;
pub mod notices;
pub mod open_parts;
pub mod picker_list;
pub mod port_scan;
pub mod preferences;
pub mod server_binary;
mod server_process;
pub mod shared_texts;
pub mod shell_connection;
pub mod startup_secret;
pub mod storage;
pub mod supervision;
pub mod theme;
