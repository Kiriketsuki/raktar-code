//! Unit tests for shell worker identity-change call clearing and Retry event ordering.

use std::sync::mpsc;

use raktar_client::{ClientError, ConnectionState};

use super::*;
use crate::launcher::{LauncherConfig, LocalServerLauncher};
use crate::local_connection::LocalConnectionView;

fn test_shell() -> LocalConnectionShell {
    let dir = std::env::temp_dir().join(format!("raktar-shell-runner-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let binary = std::env::current_exe().expect("current exe");
    let launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(dir), binary).expect("launcher");
    LocalConnectionShell::new(launcher)
}

#[test]
fn b161_shell_calls_clear_for_identity_change_drops_pending_work_and_emits_nothing() {
    let (tx, rx) = mpsc::channel();
    let mut calls = ShellCalls::new();
    calls
        .project
        .start("cmd-proj".to_string(), async { Ok("p1".to_string()) });
    calls.send.start("cmd-send".to_string(), async {
        Err(ClientError::runtime("stale send"))
    });
    calls.pending_file_reads.insert(1);
    calls.pending_file_diff_reads.insert(2);
    calls.pending_history_reads.insert(
        3,
        (
            Some("env-a".to_string()),
            "t1".to_string(),
            "tok".to_string(),
        ),
    );

    calls.clear_for_identity_change();
    poll_calls(&mut calls, &tx);

    assert!(calls.pending_file_reads.is_empty());
    assert!(calls.pending_file_diff_reads.is_empty());
    assert!(calls.pending_history_reads.is_empty());
    assert!(rx.try_recv().is_err(), "cleared calls must emit no events");
}

#[test]
fn b161_retry_command_emits_snapshot_before_notices_and_retry_started() {
    let (tx, rx) = mpsc::channel();
    let mut shell = test_shell();
    shell.resend_notices();
    let mut last_snapshot = ShellSnapshot {
        view: LocalConnectionView {
            state: ConnectionState::Connected,
            reason: None,
            identity: Some("env-old".to_string()),
            startup_notice: None,
            caches: Default::default(),
        },
        server_ready: true,
        readiness_seen: true,
    };
    let mut calls = ShellCalls::new();

    let keep = handle_shell_command(
        &mut shell,
        ShellCommand::Retry,
        &mut last_snapshot,
        &mut calls,
        &tx,
    );
    assert!(keep);

    let events: Vec<ShellEvent> = rx.try_iter().collect();
    let snapshot_pos = events
        .iter()
        .position(|event| matches!(event, ShellEvent::Snapshot(_)))
        .expect("snapshot emitted");
    let notice_pos = events
        .iter()
        .position(|event| matches!(event, ShellEvent::Environment(_)))
        .expect("environment notice emitted");
    let retry_pos = events
        .iter()
        .position(|event| matches!(event, ShellEvent::RetryStarted))
        .expect("retry started emitted");
    assert!(
        snapshot_pos < notice_pos,
        "snapshot must precede stream notices"
    );
    assert!(notice_pos < retry_pos, "notices must precede RetryStarted");
}
