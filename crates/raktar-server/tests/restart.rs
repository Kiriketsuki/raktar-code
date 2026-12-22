mod common;

use common::{TempHome, WAIT_TIMEOUT, free_loopback_port, spawn_ready};
use raktar_core::{
    DecisionState, KeyboardBindingRule, NEW_THREAD_ACTION, NEW_THREAD_DEFAULT_CONDITION,
    NEW_THREAD_PRIMARY_CHORD, Reply,
};
use raktar_server::command_task::{CommandHandle, CommandOutcome, CommandSystem};
use raktar_server::environment_parts::{
    KeyboardBindingRuleRecord, SavedKeyboardBindingRecord, read_saved_keyboard_bindings,
};
use raktar_server::profile::{EnvironmentProfile, build_environment_profile};
use raktar_server::state_home;
use raktar_store::Store;

const DISPLAY_NAME: &str = "Work Desk";
const SAVED_KEYBOARD_CHORD: &str = "primary+m";

fn build_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build runtime")
}

fn keyboard_rule(chord: &str) -> KeyboardBindingRule {
    KeyboardBindingRule {
        action: NEW_THREAD_ACTION.to_string(),
        chord: chord.to_string(),
        condition: Some(NEW_THREAD_DEFAULT_CONDITION.to_string()),
    }
}

fn expected_saved_record() -> SavedKeyboardBindingRecord {
    SavedKeyboardBindingRecord {
        action: NEW_THREAD_ACTION.to_string(),
        chord: SAVED_KEYBOARD_CHORD.to_string(),
        condition: Some(NEW_THREAD_DEFAULT_CONDITION.to_string()),
        replaces: Some(KeyboardBindingRuleRecord {
            action: NEW_THREAD_ACTION.to_string(),
            chord: NEW_THREAD_PRIMARY_CHORD.to_string(),
            condition: Some(NEW_THREAD_DEFAULT_CONDITION.to_string()),
        }),
    }
}

async fn save_initial_settings(handle: &CommandHandle) {
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.save_server_settings("cmd-restart", Some(DISPLAY_NAME)),
    )
    .await
    .expect("command timeout")
    .expect("display name command");
    assert_eq!(
        reply.outcome,
        CommandOutcome::Accepted {
            reply: Reply::ServerSettingsSaved {
                display_name: DISPLAY_NAME.to_string(),
            },
            cursor: 1,
        }
    );
    let saved = keyboard_rule(SAVED_KEYBOARD_CHORD);
    let default_binding = keyboard_rule(NEW_THREAD_PRIMARY_CHORD);
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.save_keyboard_binding("cmd-keyboard", saved.clone(), Some(default_binding)),
    )
    .await
    .expect("binding timeout")
    .expect("keyboard binding command");
    assert_eq!(
        reply.outcome,
        CommandOutcome::Accepted {
            reply: Reply::KeyboardBindingSaved { binding: saved },
            cursor: 2,
        }
    );
}

fn commit_initial_state(home: &TempHome, identity: &str) -> (DecisionState, EnvironmentProfile) {
    build_runtime().block_on(async {
        let path = state_home::database_path(&home.path);
        let store = Store::open(path).expect("open store");
        let mut system = CommandSystem::start(store, identity.to_string()).expect("start system");
        let handle = system.handle();
        save_initial_settings(&handle).await;
        let state = tokio::time::timeout(WAIT_TIMEOUT, handle.decision_state())
            .await
            .expect("state timeout")
            .expect("decision state");
        let profile = build_environment_profile(&home.path).expect("profile");
        drop(handle);
        system.shutdown().await;
        (state, profile)
    })
}

fn verify_binary_runs(home: &TempHome, before_profile: &EnvironmentProfile) {
    for _ in 0..2 {
        let port = free_loopback_port("127.0.0.1");
        let process = spawn_ready(&home.path, "127.0.0.1", port);
        let replay_log = process.wait_for_stderr_line("state_replayed", WAIT_TIMEOUT);
        let log: serde_json::Value = serde_json::from_str(&replay_log).expect("replay log");
        assert_eq!(log["environment_stream_position"], 2);
        let profile = build_environment_profile(&home.path).expect("profile after binary");
        assert_eq!(profile.display_name, before_profile.display_name);
        assert_eq!(
            profile.environment_identity,
            before_profile.environment_identity
        );
        let _ = process.finish();
    }
}

fn assert_restart_state(
    home: &TempHome,
    identity: &str,
    before_state: &DecisionState,
    before_profile: &EnvironmentProfile,
) {
    build_runtime().block_on(async {
        let path = state_home::database_path(&home.path);
        let store = Store::open(path).expect("reopen store");
        let mut system = CommandSystem::start(store, identity.to_string()).expect("restart system");
        let handle = system.handle();
        let state = tokio::time::timeout(WAIT_TIMEOUT, handle.decision_state())
            .await
            .expect("state timeout")
            .expect("restarted decision state");
        assert_eq!(&state, before_state);
        let stored = tokio::time::timeout(
            WAIT_TIMEOUT,
            read_saved_keyboard_bindings(&system.store_handle()),
        )
        .await
        .expect("binding read timeout")
        .expect("saved keyboard bindings");
        assert_eq!(stored, vec![expected_saved_record()]);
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

#[test]
fn a1_restart_binary_twice_preserves_decision_state_and_profile() {
    let home = TempHome::new("command-restart");
    let identity = raktar_server::identity::load_or_create_environment_identity(&home.path)
        .expect("load identity");
    let (before_state, before_profile) = commit_initial_state(&home, &identity);
    assert_eq!(before_state.display_name(), Some(DISPLAY_NAME));
    assert_eq!(before_state.environment_stream_position(), 2);
    assert_eq!(before_profile.display_name, DISPLAY_NAME);
    verify_binary_runs(&home, &before_profile);
    assert_restart_state(&home, &identity, &before_state, &before_profile);
}
