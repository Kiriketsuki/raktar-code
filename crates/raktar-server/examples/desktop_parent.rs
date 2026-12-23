use std::io::{BufReader, Write};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

use raktar_launch::{ServerReport, read_server_report};

const READY_MARKER: &str = "ready";
const PARENT_HOLD_INTERVAL: Duration = Duration::from_secs(1);

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(()) => ExitCode::from(1),
    }
}

fn run() -> Result<(), ()> {
    let mut args = std::env::args().skip(1);
    let server = args.next().ok_or(())?;
    let launch_file = args.next().ok_or(())?;
    let launch = std::fs::read(&launch_file).map_err(|_| ())?;
    let working_folder = Path::new(&launch_file).parent().ok_or(())?;
    let mut child = Command::new(server)
        .current_dir(working_folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|_| ())?;
    let mut stdin = child.stdin.take().ok_or(())?;
    let stdout = child.stdout.take().ok_or(())?;
    stdin.write_all(&launch).map_err(|_| ())?;
    stdin.flush().map_err(|_| ())?;
    wait_for_readiness(stdout)?;
    println!("{READY_MARKER}");
    std::io::stdout().flush().map_err(|_| ())?;
    loop {
        std::thread::sleep(PARENT_HOLD_INTERVAL);
    }
}

fn wait_for_readiness(stdout: std::process::ChildStdout) -> Result<(), ()> {
    let mut reader = BufReader::new(stdout);
    loop {
        match read_server_report(&mut reader) {
            Ok(Some(ServerReport::Readiness(_))) => return Ok(()),
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => return Err(()),
        }
    }
}
