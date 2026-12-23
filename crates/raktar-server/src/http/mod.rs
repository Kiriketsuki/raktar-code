//! HTTP routes of the wire protocol for the local environment server.

mod command_execute;
mod commands;
mod file_content;
mod history;
mod id_limit;
mod respond;
mod routes;
pub mod session;
mod socket;
mod state;

pub use state::{HttpServer, HttpState};
