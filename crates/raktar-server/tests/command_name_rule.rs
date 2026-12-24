mod common;
mod engine_support;

use engine_support::{
    command_payload, project_payload, rig_session, seed_provider, spawn_rig, thread_payload,
    workspace_folder,
};
use raktar_server::command_task::CommandError;
use raktar_wire::{CREATE_THREAD, PROJECT_CREATE};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b47_a23_reused_command_id_with_another_command_name_gets_conflict_and_keeps_first_reply() {
    let rig = spawn_rig("command-name-rule").await;
    seed_provider(rig.system.handle()).await;
    let root = workspace_folder(&rig.home);
    let session = rig_session(rig.port);
    command_payload(
        rig.port,
        &session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload("project-1", "Project", &root),
    );
    command_payload(
        rig.port,
        &session,
        "cmd-thread",
        CREATE_THREAD,
        thread_payload("project-1", "thread-1", "Thread"),
    );
    let handle = rig.system.handle();
    let first = handle
        .rename_thread("cmd-reused", "thread-1", "Renamed")
        .await
        .expect("rename");
    assert!(!first.repeat);
    let conflict = handle
        .retire_thread("cmd-reused", "thread-1")
        .await
        .expect_err("retire with rename id");
    assert_eq!(conflict, CommandError::Conflict);
    let state = handle.decision_state().await.expect("state");
    let thread = state.thread("thread-1").expect("thread");
    assert_eq!(thread.title, "Renamed");
    assert!(!thread.retired);
    let repeated = handle
        .rename_thread("cmd-reused", "thread-1", "Other")
        .await
        .expect("repeat rename");
    assert!(repeated.repeat);
    assert_eq!(repeated.outcome, first.outcome);
    let after = handle.decision_state().await.expect("state");
    assert_eq!(after.thread("thread-1").expect("thread").title, "Renamed");
    rig.shutdown().await;
}
