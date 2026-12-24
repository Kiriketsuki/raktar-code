//! HTTP routes of the wire protocol for the local environment server.

mod check_in_flight;
mod command_execute;
mod commands;
mod file_content;
mod file_diff;
mod file_paths;
mod history;
mod id_limit;
mod record_reads;
mod repository_state;
mod respond;
mod routes;
pub mod session;
mod socket;
mod state;

pub use state::{HttpServer, HttpState};
