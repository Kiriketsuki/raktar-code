use std::process::ExitCode;

use raktar_launch::{
    MigrationProgressReport, ReadinessReport, write_migration_progress_report,
    write_readiness_report,
};

use crate::logging;

use super::config::ServerConfig;
use super::failures::fail_startup;

pub(super) fn write_migration_progress(identity: &str) -> bool {
    let report = MigrationProgressReport::migrating(crate::PROTOCOL_VERSION);
    let stdout = std::io::stdout();
    match write_migration_progress_report(stdout.lock(), &report) {
        Ok(()) => true,
        Err(error) => {
            logging::error_event(
                identity,
                "migration_progress_failed",
                error.tag(),
                error.message(),
            );
            false
        }
    }
}

pub(super) fn send_readiness(config: &ServerConfig, identity: &str) -> Result<(), ExitCode> {
    if !config.emit_readiness {
        return Ok(());
    }
    let report = ReadinessReport::ready(crate::PROTOCOL_VERSION);
    let stdout = std::io::stdout();
    if let Err(error) = write_readiness_report(stdout.lock(), &report) {
        return Err(fail_startup(identity, error.tag(), error.message()));
    }
    Ok(())
}
