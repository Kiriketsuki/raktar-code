//! Unit tests for shell worker identity-change call clearing and Retry event ordering.

use std::sync::mpsc;
use std::time::Instant;

use raktar_client::{
    AnswerApprovalRequestInput, ApprovalDecision, ClientError, ConnectionState, ConnectionUpdate,
    DeleteThreadInput, FailureReason, MessageDelivery, RenameThreadInput, SendMessageInput,
    StopThreadInput,
};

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
        Instant::now(),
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

fn five_targeted_actions() -> Vec<TargetedShellCommand> {
    let tid = || "t1".to_string();
    vec![
        TargetedShellCommand::SendMessage(
            "c-send".into(),
            SendMessageInput {
                thread_id: tid(),
                message_id: "m1".into(),
                text: "leak".into(),
                delivery: MessageDelivery::Automatic,
            },
        ),
        TargetedShellCommand::RenameThread(
            "c-rename".into(),
            RenameThreadInput {
                thread_id: tid(),
                title: "Leak".into(),
            },
        ),
        TargetedShellCommand::DeleteThread(
            "c-delete".into(),
            DeleteThreadInput { thread_id: tid() },
        ),
        TargetedShellCommand::StopThread("c-stop".into(), StopThreadInput { thread_id: tid() }),
        TargetedShellCommand::AnswerApproval(
            "c-answer".into(),
            AnswerApprovalRequestInput {
                thread_id: tid(),
                request_id: "req-1".into(),
                decision: ApprovalDecision::Approve,
            },
        ),
    ]
}

fn mismatch_reason(event: &ShellEvent) -> Option<FailureReason> {
    match event {
        ShellEvent::SendMessage { result, .. } => result.as_ref().err().and_then(|e| e.reason()),
        ShellEvent::RenameThread { result, .. } => result.as_ref().err().and_then(|e| e.reason()),
        ShellEvent::DeleteThread { result, .. } => result.as_ref().err().and_then(|e| e.reason()),
        ShellEvent::StopThread { result, .. } => result.as_ref().err().and_then(|e| e.reason()),
        ShellEvent::ApprovalAnswer { result, .. } => result.as_ref().err().and_then(|e| e.reason()),
        _ => None,
    }
}

fn shell_with_env_b_update() -> (LocalConnectionShell, ShellSnapshot) {
    let (update_tx, update_rx) = mpsc::channel();
    let mut shell = test_shell();
    shell.install_test_updates(update_rx, Some("env-a"));
    update_tx
        .send(ConnectionUpdate {
            state: ConnectionState::Connected,
            failure: None,
            retry_delay: None,
            identity: Some("env-b".to_string()),
            address_generation: 0,
        })
        .expect("send env-b update");
    let snap = snapshot(&shell);
    (shell, snap)
}

#[test]
fn case2_targeted_command_reads_updates_and_rejects_mismatched_identity() {
    let (tx, rx) = mpsc::channel();
    let (mut shell, mut last_snapshot) = shell_with_env_b_update();
    let (mut calls, origin) = (ShellCalls::new(), Instant::now());
    let mut actions = five_targeted_actions();
    actions.push(TargetedShellCommand::SetThread(None));
    for action in actions {
        let cmd = ShellCommand::Targeted {
            expected_identity: ExpectedIdentity::Exact(Some("env-a".to_string())),
            action: Box::new(action),
        };
        assert!(handle_shell_command(
            &mut shell,
            origin,
            cmd,
            &mut last_snapshot,
            &mut calls,
            &tx,
        ));
    }
    let events: Vec<ShellEvent> = rx.try_iter().collect();
    let snap_pos = events
        .iter()
        .position(
            |e| matches!(e, ShellEvent::Snapshot(s) if s.view.identity.as_deref() == Some("env-b")),
        )
        .expect("updated env-b snapshot emitted first");
    let mismatches: Vec<usize> = events
        .iter()
        .enumerate()
        .filter(|(_, e)| mismatch_reason(e) == Some(FailureReason::EnvironmentMismatch))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(mismatches.len(), 5);
    assert!(mismatches.iter().all(|&i| i > snap_pos));
}
