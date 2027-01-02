//! Small controllable server used by the launcher integration tests.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use raktar_launch::{
    LaunchInput, MigrationFinishReport, MigrationReportError, MigrationStartReport,
    MigrationStepReport, ReadinessReport, StopInput, read_launch_message, read_stop_request,
    write_migration_finish_report, write_migration_start_report, write_migration_step_report,
    write_readiness_report,
};

const PROTOCOL_VERSION: u32 = 1;
const NO_READINESS_MARKER: &str = "probe-no-readiness";
const IGNORE_STOP_MARKER: &str = "probe-ignore-stop";
const PROGRESS_MARKER: &str = "probe-progress";
const EXIT_AFTER_READY_MARKER: &str = "probe-exit-after-ready";
const EXIT_BEFORE_READY_PORT_MARKER: &str = "probe-exit-before-ready-port";
const RECORDED_PORTS_FILE: &str = "probe-recorded-ports.txt";
const WORKING_FOLDER_MARKER: &str = "probe-working-folder";
const WORKING_FOLDER_FILE: &str = "probe-working-folder.txt";
const IDLE_SLEEP: Duration = Duration::from_secs(1);
const EXIT_AFTER_READY_SLEEP: Duration = Duration::from_secs(1);
const PROBE_STEP_NUMBER: u32 = 1;
const PROBE_STEP_COUNT: u32 = 1;

fn main() -> ExitCode {
    let Ok(LaunchInput::Message(message)) = read_launch_message(std::io::stdin().lock()) else {
        return ExitCode::from(1);
    };
    let home = message.home_path.to_string_lossy();
    if home.contains(EXIT_BEFORE_READY_PORT_MARKER) {
        if record_port(&message.home_path, message.port).is_err() {
            return ExitCode::from(2);
        }
        return ExitCode::from(1);
    }
    if home.contains(PROGRESS_MARKER) {
        if write_migration_reports().is_err() {
            return ExitCode::from(1);
        }
        return wait_for_stop_line();
    }
    if home.contains(NO_READINESS_MARKER) {
        return wait_for_stop_line();
    }
    if home.contains(WORKING_FOLDER_MARKER) && record_working_folder(&message.home_path).is_err() {
        return ExitCode::from(1);
    }
    let report = ReadinessReport::ready(PROTOCOL_VERSION);
    if write_readiness_report(std::io::stdout().lock(), &report).is_err() {
        return ExitCode::from(1);
    }
    if std::io::stdout().flush().is_err() {
        return ExitCode::from(1);
    }
    if home.contains(EXIT_AFTER_READY_MARKER) {
        std::thread::sleep(EXIT_AFTER_READY_SLEEP);
        return ExitCode::SUCCESS;
    }
    if home.contains(IGNORE_STOP_MARKER) {
        loop {
            std::thread::sleep(IDLE_SLEEP);
        }
    }
    wait_for_stop_line()
}

fn write_migration_reports() -> Result<(), MigrationReportError> {
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    let start = MigrationStartReport::start(PROTOCOL_VERSION);
    let step =
        MigrationStepReport::step(PROTOCOL_VERSION, PROBE_STEP_NUMBER, PROBE_STEP_COUNT, false);
    let finish = MigrationFinishReport::finish(PROTOCOL_VERSION);
    write_migration_start_report(&mut output, &start)?;
    write_migration_step_report(&mut output, &step)?;
    write_migration_finish_report(&mut output, &finish)?;
    Ok(())
}

fn record_port(home_path: &Path, port: u16) -> Result<(), std::io::Error> {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(home_path.join(RECORDED_PORTS_FILE))?;
    writeln!(file, "{port}")?;
    file.flush()
}

fn record_working_folder(home_path: &Path) -> Result<(), std::io::Error> {
    let folder = std::env::current_dir()?;
    let record = folder.to_string_lossy();
    fs::write(home_path.join(WORKING_FOLDER_FILE), record.as_bytes())
}

fn wait_for_stop_line() -> ExitCode {
    let stdin = std::io::stdin();
    let mut reader = stdin.lock();
    match read_stop_request(&mut reader) {
        Ok(StopInput::Stop) => ExitCode::SUCCESS,
        Ok(StopInput::EndOfFile) | Err(_) => loop {
            std::thread::sleep(IDLE_SLEEP);
        },
    }
}
