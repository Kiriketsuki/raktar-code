//! Real-server end-to-end test for keyboard binding save and reset through ShellHandle (M6).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::environment_bindings::{
    NEW_THREAD_ACTION, NEW_THREAD_DEFAULT_CHORD, NEW_THREAD_DEFAULT_CONDITION,
    NEW_THREAD_SECONDARY_DEFAULT_CHORD,
};
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_client::{BindingReply, BindingRule, ConnectionState};

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-kb-real-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn rule(chord: &str) -> BindingRule {
    BindingRule {
        action: NEW_THREAD_ACTION.to_string(),
        chord: chord.to_string(),
        condition: Some(NEW_THREAD_DEFAULT_CONDITION.to_string()),
    }
}

fn wait_until_connected(handle: &ShellHandle) {
    let deadline = Instant::now() + WAIT_LIMIT;
    while Instant::now() < deadline {
        for event in handle.drain_events() {
            if let ShellEvent::Snapshot(snapshot) = event
                && snapshot.view.state == ConnectionState::Connected
            {
                return;
            }
        }
        thread::sleep(POLL_STEP);
    }
    panic!("server did not reach Connected within {WAIT_LIMIT:?}");
}

fn wait_for_save_reply(handle: &ShellHandle, expected_id: &str) -> BindingReply {
    let deadline = Instant::now() + WAIT_LIMIT;
    while Instant::now() < deadline {
        for event in handle.drain_events() {
            if let ShellEvent::KeyboardBindingSave { command_id, result } = event
                && command_id == expected_id
            {
                return result.expect("real server save succeeded");
            }
        }
        thread::sleep(POLL_STEP);
    }
    panic!("did not receive save reply for {expected_id}");
}

fn wait_for_reset_reply(handle: &ShellHandle, expected_id: &str) -> BindingReply {
    let deadline = Instant::now() + WAIT_LIMIT;
    while Instant::now() < deadline {
        for event in handle.drain_events() {
            if let ShellEvent::KeyboardBindingReset { command_id, result } = event
                && command_id == expected_id
            {
                return result.expect("real server reset succeeded");
            }
        }
        thread::sleep(POLL_STEP);
    }
    panic!("did not receive reset reply for {expected_id}");
}

#[test]
fn m6_real_server_save_and_reset_keyboard_binding_round_trip() {
    let home = TempHome::new("save-reset");
    let launcher = LocalServerLauncher::with_binary(
        LauncherConfig::new(home.path().to_path_buf()),
        find_server_binary().expect("find server binary"),
    )
    .expect("create launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    let handle = ShellHandle::spawn(shell, Instant::now()).expect("spawn shell");

    wait_until_connected(&handle);

    let save_id = "00000000000000000000000000000001".to_string();
    let custom = rule("primary+k");
    let primary_default = rule(NEW_THREAD_DEFAULT_CHORD);
    handle
        .for_identity(handle.live_connection().1)
        .start_keyboard_binding_save(
            save_id.clone(),
            custom.clone(),
            Some(primary_default.clone()),
        )
        .expect("send save");
    let saved = wait_for_save_reply(&handle, &save_id);
    assert!(saved.problems.is_empty());
    assert!(saved.effective.contains(&custom));
    assert!(
        saved
            .effective
            .contains(&rule(NEW_THREAD_SECONDARY_DEFAULT_CHORD))
    );
    assert!(!saved.effective.contains(&primary_default));

    let reset_id = "00000000000000000000000000000002".to_string();
    handle
        .for_identity(handle.live_connection().1)
        .start_keyboard_binding_reset(reset_id.clone(), primary_default.clone(), custom.clone())
        .expect("send reset");
    let reset = wait_for_reset_reply(&handle, &reset_id);
    assert!(reset.problems.is_empty());
    assert!(reset.effective.contains(&primary_default));
    assert!(
        reset
            .effective
            .contains(&rule(NEW_THREAD_SECONDARY_DEFAULT_CHORD))
    );
    assert!(!reset.effective.contains(&custom));

    handle.shutdown().expect("shutdown shell");
}
