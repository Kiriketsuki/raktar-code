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

pub mod add_step;
pub mod add_step_model;
pub mod add_step_texts;
pub mod add_step_view;
mod add_step_worker;
pub mod agent_notice;
mod app_lifecycle;
pub mod app_log;
pub mod app_log_writer;
pub mod appearance;
pub mod approval_card;
mod approval_card_view;
pub mod approval_text;
pub mod approval_texts;
mod approval_view;
mod approval_wiring;
pub mod boot_view;
mod catalog_adapter;
pub mod catalog_data;
pub mod chooser_keys;
pub mod chooser_model;
pub mod chooser_texts;
pub mod client_ids;
mod code_language;
pub mod code_tokenizer;
pub mod command_runner;
pub mod composer_host;
pub mod composer_model;
pub mod composer_row_layout;
pub mod composer_send;
pub mod composer_texts;
pub mod composer_view;
pub mod connection_notice;
pub mod dialog;
mod draft_host;
pub mod draft_model;
pub mod draft_send_choice;
pub mod draft_view;
pub mod environment_bindings;
pub mod environment_data;
mod environment_link;
pub mod environment_parts;
pub mod environment_view;
pub mod error_notice;
pub mod error_window;
pub mod first_message_title;
mod first_send_host;
pub mod first_send_texts;
mod focus_return;
pub mod home_route;
pub mod home_view;
pub mod launcher;
pub mod letter_tile;
pub(crate) mod list_panel;
pub mod local_connection;
pub mod local_state;
pub mod local_time;
mod main_route;
pub mod main_window;
pub mod menu;
mod message_text_code_block;
pub mod message_text_model;
pub mod message_text_parser;
#[cfg(test)]
mod message_text_parser_tests;
mod message_text_prepared;
mod message_text_table;
mod message_text_table_source;
mod message_text_table_widths;
pub mod message_text_texts;
pub mod message_text_view;
#[cfg(test)]
mod message_text_view_tests;
pub mod model_choice;
pub mod new_thread;
pub(crate) mod notice_layer;
pub mod notice_view;
pub mod notices;
pub mod open_parts;
pub(crate) mod open_parts_state;
pub(crate) mod panel_model;
pub mod permission_mode_view;
pub mod picker_list;
pub mod port_scan;
pub mod preferences;
pub mod project_path;
pub mod promoting_draft_recovery;
pub mod providers_form_model;
mod providers_form_read;
pub mod providers_form_rows;
pub mod providers_page;
mod providers_page_controls;
#[cfg(test)]
mod providers_page_field_tests;
mod providers_page_fields;
mod providers_page_layout;
pub mod providers_texts;
pub mod refusal_words;
pub mod route_history;
pub mod route_view;
pub mod saved_text;
pub mod second_start;
mod second_start_rule;
pub mod send_machine;
pub mod server_binary;
mod server_process;
mod settings_basic_page;
mod settings_composer_page;
mod settings_controls;
mod settings_look_page;
pub mod settings_model;
pub mod settings_screen;
pub mod settings_texts;
pub(crate) mod settings_ui;
pub mod shared_texts;
pub mod shell_connection;
pub mod shell_runner;
pub mod shortcuts;
pub(crate) mod sidebar_controller;
pub mod sidebar_frame;
pub mod sidebar_view;
pub mod startup_secret;
pub mod state_writer;
pub mod storage;
pub mod stream_controller;
mod stream_thread_cache;
pub mod supervision;
pub mod system_clock;
pub mod text_field;
pub mod texts;
pub mod theme;
mod thread_data;
pub mod thread_list_model;
pub mod thread_list_view;
mod thread_view_keep;
pub mod thread_visits;
pub mod timeline_follow;
pub mod timeline_layout;
pub mod timeline_model;
mod timeline_row_view;
pub mod timeline_rows;
pub mod timeline_view;
mod timeline_view_parts;
pub mod top_bar;
mod welcome_gate_host;
pub mod welcome_gate_model;
pub mod welcome_gate_texts;
pub mod welcome_gate_view;
pub mod window_placement;
pub mod window_title;
pub(crate) mod work_panel_controller;
pub mod work_panel_model;
pub mod work_panel_texts;
pub mod work_panel_view;

pub use app_log_writer::log_event;
pub use open_parts_state::{OpenPartsState, escape_is_free};
