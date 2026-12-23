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
pub mod boot_view;
pub mod dialog;
pub mod focus_return;
pub mod launcher;
pub mod list_panel;
pub mod local_connection;
pub mod local_state;
pub mod main_window;
pub mod menu;
pub mod notice_view;
pub mod notices;
pub mod open_parts;
pub mod open_parts_state;
pub mod panel_model;
pub mod picker_list;
pub mod port_scan;
pub mod preferences;
pub mod server_binary;
mod server_process;
pub mod shared_texts;
pub mod shell_connection;
pub mod shell_runner;
pub mod startup_secret;
pub mod storage;
pub mod supervision;
pub mod texts;
pub mod theme;
pub mod top_bar;
pub mod window_placement;
pub mod window_title;
