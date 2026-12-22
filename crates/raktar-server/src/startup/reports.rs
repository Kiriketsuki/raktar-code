use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, MutexGuard};

use raktar_launch::{
    MigrationFinishReport, MigrationStartReport, MigrationStepReport, ReadinessReport,
    write_migration_finish_report, write_migration_start_report, write_migration_step_report,
    write_readiness_report,
};
use raktar_store::MigrationEvent;

use crate::logging;

use super::config::ServerConfig;
use super::failures::fail_startup;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum LastMigrationReport {
    Start(MigrationStartReport),
    Step(MigrationStepReport),
}

pub(super) struct MigrationReporter {
    identity: String,
    last: Arc<Mutex<Option<LastMigrationReport>>>,
    new_database: bool,
}

impl MigrationReporter {
    pub(super) fn new(identity: String, last: Arc<Mutex<Option<LastMigrationReport>>>) -> Self {
        Self {
            identity,
            last,
            new_database: false,
        }
    }

    pub(super) fn record(&mut self, event: MigrationEvent) {
        match event {
            MigrationEvent::Started { new_database } => {
                self.new_database = new_database;
                write_migration_start(&self.identity, &self.last);
            }
            MigrationEvent::Step(step) => {
                if self.new_database {
                    return;
                }
                let report = MigrationStepReport::step(
                    crate::PROTOCOL_VERSION,
                    step.step_number,
                    step.step_count,
                    step.long_step,
                );
                write_migration_step(&self.identity, &self.last, report);
            }
            MigrationEvent::Finished => {
                write_migration_finish(&self.identity, &self.last);
            }
        }
    }
}

fn write_migration_start(identity: &str, last: &Mutex<Option<LastMigrationReport>>) {
    let report = MigrationStartReport::start(crate::PROTOCOL_VERSION);
    let mut guard = lock_last(last);
    let stdout = std::io::stdout();
    match write_migration_start_report(stdout.lock(), &report) {
        Ok(()) => *guard = Some(LastMigrationReport::Start(report)),
        Err(error) => {
            *guard = None;
            log_report_error(identity, error.tag(), error.message());
        }
    }
}

fn write_migration_step(
    identity: &str,
    last: &Mutex<Option<LastMigrationReport>>,
    report: MigrationStepReport,
) {
    let mut guard = lock_last(last);
    let stdout = std::io::stdout();
    match write_migration_step_report(stdout.lock(), &report) {
        Ok(()) => *guard = Some(LastMigrationReport::Step(report)),
        Err(error) => {
            *guard = None;
            log_report_error(identity, error.tag(), error.message());
        }
    }
}

fn write_migration_finish(identity: &str, last: &Mutex<Option<LastMigrationReport>>) {
    let report = MigrationFinishReport::finish(crate::PROTOCOL_VERSION);
    let mut guard = lock_last(last);
    *guard = None;
    let stdout = std::io::stdout();
    if let Err(error) = write_migration_finish_report(stdout.lock(), &report) {
        log_report_error(identity, error.tag(), error.message());
    }
}

pub(super) fn write_migration_repeat(
    identity: &str,
    last: &Mutex<Option<LastMigrationReport>>,
) -> bool {
    let guard = lock_last(last);
    let Some(report) = guard.as_ref() else {
        return true;
    };
    let stdout = std::io::stdout();
    let result = match report {
        LastMigrationReport::Start(report) => write_migration_start_report(stdout.lock(), report),
        LastMigrationReport::Step(report) => write_migration_step_report(stdout.lock(), report),
    };
    match result {
        Ok(()) => true,
        Err(error) => {
            log_report_error(identity, error.tag(), error.message());
            false
        }
    }
}

pub(super) fn send_readiness(
    config: &ServerConfig,
    identity: &str,
    bound_port: u16,
) -> Result<(), ExitCode> {
    if !config.emit_readiness {
        return Ok(());
    }
    let address = format!("http://{}", SocketAddr::new(config.bind_host, bound_port));
    let report = ReadinessReport::ready(crate::PROTOCOL_VERSION, address);
    let stdout = std::io::stdout();
    if let Err(error) = write_readiness_report(stdout.lock(), &report) {
        return Err(fail_startup(identity, error.tag(), error.message()));
    }
    Ok(())
}

fn lock_last(
    last: &Mutex<Option<LastMigrationReport>>,
) -> MutexGuard<'_, Option<LastMigrationReport>> {
    last.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn log_report_error(identity: &str, tag: &'static str, message: &'static str) {
    logging::error_event(identity, "migration_report_failed", tag, message);
}
