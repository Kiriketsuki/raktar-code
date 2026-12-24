use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use agent_client_protocol::{Error, Result};

const SLEEP_CHILD_FLAG: &str = "--sleep-child";
/// Bounded self-exit so a leaked test agent or child never lives past the test run.
const STOP_HOLD_LIMIT: Duration = Duration::from_secs(120);
static SPAWNED_CHILDREN: Mutex<Vec<Child>> = Mutex::new(Vec::new());

pub fn is_sleep_child_mode(args: &[String]) -> bool {
    args.first().map(String::as_str) == Some(SLEEP_CHILD_FLAG)
}

pub fn run_sleep_child() -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Error::invalid_params().data("child runtime start failed"))?;
    runtime.block_on(async {
        #[cfg(unix)]
        let _terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .map_err(|_| Error::invalid_params().data("child signal handler failed"))?;
        tokio::time::sleep(STOP_HOLD_LIMIT).await;
        Ok(())
    })
}

pub async fn hold_ignoring_stop() {
    tokio::time::sleep(STOP_HOLD_LIMIT).await;
}

pub fn ensure_child_spawned(pid_file: &str) -> Result<()> {
    let mut guard = match SPAWNED_CHILDREN.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if !guard.is_empty() {
        return Ok(());
    }
    let current = std::env::current_exe()
        .map_err(|_| Error::invalid_params().data("current exe unavailable"))?;
    let mut child = Command::new(current)
        .args([SLEEP_CHILD_FLAG, pid_file])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Error::invalid_params().data("child process start failed"))?;
    let pid = child.id().to_string();
    if std::fs::write(pid_file, pid).is_err() {
        // End and reap the spawned child before returning so a write failure cannot leak it.
        let _ = child.kill();
        let _ = child.wait();
        return Err(Error::invalid_params().data("child pid file write failed"));
    }
    guard.push(child);
    Ok(())
}
