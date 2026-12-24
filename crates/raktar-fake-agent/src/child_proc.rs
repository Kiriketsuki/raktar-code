use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

use agent_client_protocol::{Error, Result};

const SLEEP_CHILD_FLAG: &str = "--sleep-child";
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
        std::future::pending::<()>().await;
        Ok(())
    })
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
    let child = Command::new(current)
        .args([SLEEP_CHILD_FLAG, pid_file])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Error::invalid_params().data("child process start failed"))?;
    let pid = child.id().to_string();
    std::fs::write(pid_file, pid)
        .map_err(|_| Error::invalid_params().data("child pid file write failed"))?;
    guard.push(child);
    Ok(())
}
