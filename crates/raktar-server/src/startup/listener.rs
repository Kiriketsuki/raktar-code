use std::net::SocketAddr;
use std::path::Path;
use std::process::ExitCode;

use tokio::net::TcpListener;

use crate::logging;
use crate::owner::{self, OwnerRuntimeRecord};

use super::config::ServerConfig;
use super::failures::fail_startup;

pub(super) async fn bind_listener(
    config: &ServerConfig,
    identity: &str,
) -> Result<(TcpListener, u16), ExitCode> {
    let address = SocketAddr::new(config.bind_host, config.port);
    let listener = match TcpListener::bind(address).await {
        Ok(listener) => listener,
        Err(_) => {
            return Err(fail_startup(
                identity,
                "listener-bind-failed",
                "could not bind the server listener",
            ));
        }
    };
    let bound_port = match listener.local_addr() {
        Ok(address) => address.port(),
        Err(_) => {
            return Err(fail_startup(
                identity,
                "listener-address-failed",
                "could not read the bound listener address",
            ));
        }
    };
    Ok((listener, bound_port))
}

pub(super) fn write_runtime_record(
    home_path: &Path,
    identity: &str,
    port: u16,
) -> Result<(), ExitCode> {
    let record = match OwnerRuntimeRecord::current(std::process::id(), port) {
        Ok(record) => record,
        Err(error) => return Err(fail_startup(identity, error.tag(), error.message())),
    };
    match owner::write_owner_runtime_record(home_path, &record) {
        Ok(()) => Ok(()),
        Err(error) => Err(fail_startup(identity, error.tag(), error.message())),
    }
}

pub(super) fn cleanup_owner_record(home_path: &Path, identity: &str) {
    if let Err(error) = owner::remove_owner_runtime_record(home_path) {
        logging::error_event(identity, "cleanup_failed", error.tag(), error.message());
    }
}
