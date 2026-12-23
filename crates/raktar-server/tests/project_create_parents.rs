mod common;

use std::time::Duration;

use common::{TempHome, WAIT_TIMEOUT};
use raktar_core::{PROJECT_RECORD_KIND, ProjectRecord, Reply, read_project_record};
use raktar_server::command_task::{CommandHandle, CommandOutcome, CommandReply, CommandSystem};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_store::Store;

fn start_system(home: &TempHome) -> CommandSystem {
    let identity = load_or_create_environment_identity(&home.path).expect("load identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    CommandSystem::start(store, identity).expect("start command system")
}

async fn create_project(handle: &CommandHandle, root: &str) -> CommandReply {
    tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.create_project("cmd-parents", "p-parents", "Parents", root, true),
    )
    .await
    .expect("command timeout")
    .expect("command result")
}

fn project_rows(home: &TempHome) -> Vec<(String, ProjectRecord)> {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    store
        .read_model_rows(PROJECT_RECORD_KIND)
        .expect("read model rows")
        .into_iter()
        .map(|row| {
            let record = read_project_record(&row.record_text).expect("decode project record");
            (row.key, record)
        })
        .collect()
}

#[tokio::test]
// Spec 07 A5 and B7. Missing parents of a new project folder come into being too.
async fn spec07_a5_b7_missing_parent_folders_are_created() {
    let home = TempHome::new("project-parents");
    let first = home.path.join("one");
    let folder = first.join("two").join("three");
    assert!(!first.exists());
    let mut system = start_system(&home);
    let handle = system.handle();
    let root = folder.to_string_lossy().into_owned();
    let reply = create_project(&handle, &root).await;
    let project = match &reply.outcome {
        CommandOutcome::Accepted { reply, .. } => match reply.as_ref() {
            Reply::ProjectCreated { project } => project.clone(),
            other => panic!("expected project reply, got {other:?}"),
        },
        other => panic!("expected accepted project reply, got {other:?}"),
    };
    assert!(first.is_dir());
    assert!(folder.is_dir());
    assert_eq!(project.workspace_root, root);
    assert_eq!(project_rows(&home).len(), 1);
    drop(handle);
    system.shutdown().await;
}
