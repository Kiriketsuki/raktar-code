mod common;

use common::{TempHome, WAIT_TIMEOUT, free_loopback_port, spawn_ready};
use raktar_core::Reply;
use raktar_server::command_task::{CommandOutcome, CommandSystem};
use raktar_server::profile::build_environment_profile;
use raktar_server::state_home;
use raktar_store::Store;

const DISPLAY_NAME: &str = "Work Desk";

#[test]
fn restart_binary_twice_preserves_decision_state_and_profile() {
    let home = TempHome::new("command-restart");
    let identity = raktar_server::identity::load_or_create_environment_identity(&home.path)
        .expect("load identity");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build runtime");
    let (before_state, before_profile) = runtime.block_on(async {
        let path = state_home::database_path(&home.path);
        let store = Store::open(path).expect("open store");
        let mut system = CommandSystem::start(store, identity.clone()).expect("start system");
        let handle = system.handle();
        let reply = tokio::time::timeout(
            WAIT_TIMEOUT,
            handle.set_display_name("cmd-restart", DISPLAY_NAME),
        )
        .await
        .expect("command timeout")
        .expect("display name command");
        assert_eq!(
            reply.outcome,
            CommandOutcome::Accepted {
                reply: Reply::DisplayNameSet {
                    display_name: DISPLAY_NAME.to_string(),
                },
                cursor: 1,
            }
        );
        let state = tokio::time::timeout(WAIT_TIMEOUT, handle.decision_state())
            .await
            .expect("state timeout")
            .expect("decision state");
        let profile = build_environment_profile(&home.path).expect("profile");
        drop(handle);
        system.shutdown().await;
        (state, profile)
    });
    assert_eq!(before_state.display_name(), Some(DISPLAY_NAME));
    assert_eq!(before_state.environment_stream_position(), 1);
    assert_eq!(before_profile.display_name, DISPLAY_NAME);

    for _ in 0..2 {
        let port = free_loopback_port("127.0.0.1");
        let process = spawn_ready(&home.path, "127.0.0.1", port);
        let replay_log = process.wait_for_stderr_line("state_replayed", WAIT_TIMEOUT);
        let log: serde_json::Value = serde_json::from_str(&replay_log).expect("replay log");
        assert_eq!(log["environment_stream_position"], 1);
        let profile = build_environment_profile(&home.path).expect("profile after binary");
        assert_eq!(profile.display_name, before_profile.display_name);
        assert_eq!(
            profile.environment_identity,
            before_profile.environment_identity
        );
        let _ = process.finish();
    }

    runtime.block_on(async {
        let path = state_home::database_path(&home.path);
        let store = Store::open(path).expect("reopen store");
        let mut system = CommandSystem::start(store, identity).expect("restart system");
        let handle = system.handle();
        let state = tokio::time::timeout(WAIT_TIMEOUT, handle.decision_state())
            .await
            .expect("state timeout")
            .expect("restarted decision state");
        assert_eq!(state, before_state);
        let profile = build_environment_profile(&home.path).expect("profile after restart");
        assert_eq!(profile.display_name, before_profile.display_name);
        assert_eq!(
            profile.environment_identity,
            before_profile.environment_identity
        );
        drop(handle);
        system.shutdown().await;
    });
}
