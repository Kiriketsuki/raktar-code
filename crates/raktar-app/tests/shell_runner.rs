use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_client::ConnectionState;

const TEST_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_INTERVAL: Duration = Duration::from_millis(20);
const OWNER_RECORD_FILE: &str = "owner-runtime.json";
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new() -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("raktar-app-worker-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn a1_a48_shell_worker_drives_the_connection_and_stops_the_server() {
    let home = TempHome::new();
    let launcher = LocalServerLauncher::with_binary(
        LauncherConfig::new(home.path.clone()),
        find_server_binary().expect("find server binary"),
    )
    .expect("create launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    let origin = Instant::now();
    let handle = ShellHandle::spawn(shell, origin).expect("spawn worker");
    let deadline = Instant::now() + TEST_TIMEOUT;
    let mut connected = false;
    while Instant::now() < deadline && !connected {
        for event in handle.drain_events() {
            if let ShellEvent::Snapshot(snapshot) = event {
                connected =
                    snapshot.server_ready && snapshot.view.state == ConnectionState::Connected;
            }
        }
        if !connected {
            thread::sleep(POLL_INTERVAL);
        }
    }
    assert!(connected, "worker did not reach a ready connection");
    handle.shutdown().expect("shutdown worker");
    assert!(!home.path.join(OWNER_RECORD_FILE).exists());
}
