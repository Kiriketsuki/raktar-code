mod common;

use common::{TempHome, WAIT_TIMEOUT, free_loopback_port, spawn_ready};
use raktar_core::binding_rules::{BINDING_RULE_SAVED_EVENT, BindingRule};
use raktar_core::{DISPLAY_NAME_SET_EVENT, DecisionState, LOCAL_PROVIDER_ID, Reply};
use raktar_server::command_task::{CommandHandle, CommandOutcome, CommandSystem};
use raktar_server::environment_parts::read_keyboard_bindings;
use raktar_server::profile::{EnvironmentProfile, build_environment_profile_with_display_name};
use raktar_server::state_home;
use raktar_store::{EventFilter, Store};

const DISPLAY_NAME: &str = "Work Desk";
const SAVED_KEYBOARD_CHORD: &str = "primary+m";
const PRIMARY_CHORD: &str = "primary+n";
const SECONDARY_CHORD: &str = "primary+shift+o";
const THREAD_ACTION: &str = "new_thread";
const THREAD_CONDITION: &str = "terminal_not_focused";

fn build_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build runtime")
}

fn keyboard_rule(chord: &str) -> BindingRule {
    BindingRule {
        action: THREAD_ACTION.to_string(),
        chord: chord.to_string(),
        condition: Some(THREAD_CONDITION.to_string()),
    }
}

async fn save_display_name(handle: &CommandHandle) {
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
            reply: Box::new(Reply::ServerSettingsSaved {
                display_name: DISPLAY_NAME.to_string(),
            }),
            cursor: 1,
        }
    );
}

async fn save_binding(handle: &CommandHandle) {
    let saved = keyboard_rule(SAVED_KEYBOARD_CHORD);
    let default_binding = keyboard_rule(PRIMARY_CHORD);
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.save_keyboard_binding("cmd-keyboard", saved.clone(), Some(default_binding)),
    )
    .await
    .expect("binding timeout")
    .expect("keyboard binding command");
    let CommandOutcome::Accepted { reply, cursor } = reply.outcome else {
        panic!("binding save reply expected");
    };
    let Reply::BindingRuleSaved {
        effective,
        problems,
    } = *reply
    else {
        panic!("binding save reply expected");
    };
    assert_eq!(cursor, 2);
    assert!(problems.is_empty());
    assert!(effective.contains(&saved));
    assert!(effective.contains(&keyboard_rule(SECONDARY_CHORD)));
    assert!(!effective.contains(&keyboard_rule(PRIMARY_CHORD)));
}

async fn stored_events(handle: &CommandHandle) -> Vec<raktar_store::StoredEvent> {
    tokio::time::timeout(WAIT_TIMEOUT, handle.read_events(EventFilter::default()))
        .await
        .expect("events timeout")
        .expect("stored events")
}

fn commit_initial_state(home: &TempHome, identity: &str) -> (DecisionState, EnvironmentProfile) {
    build_runtime().block_on(async {
        let path = state_home::database_path(&home.path);
        let store = Store::open(path).expect("open store");
        let mut system = CommandSystem::start(store, identity.to_string()).expect("start system");
        let handle = system.handle();
        save_display_name(&handle).await;
        save_binding(&handle).await;
        let state = tokio::time::timeout(WAIT_TIMEOUT, handle.decision_state())
            .await
            .expect("state timeout")
            .expect("decision state");
        assert_eq!(state.environment_stream_position(), 2);
        let events = stored_events(&handle).await;
        assert_eq!(
            events
                .iter()
                .map(|event| event.stream_position)
                .collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert_eq!(events[0].event_type, DISPLAY_NAME_SET_EVENT);
        assert_eq!(events[1].event_type, BINDING_RULE_SAVED_EVENT);
        let profile = build_environment_profile_with_display_name(&home.path, state.display_name())
            .expect("profile");
        drop(handle);
        system.shutdown().await;
        (state, profile)
    })
}

fn verify_binary_runs(home: &TempHome, before_profile: &EnvironmentProfile) {
    let mut previous_position = 2;
    for run_index in 0..2 {
        let port = free_loopback_port("127.0.0.1");
        let process = spawn_ready(&home.path, "127.0.0.1", port);
        let replay_log = process.wait_for_stderr_line("state_replayed", WAIT_TIMEOUT);
        let log: serde_json::Value = serde_json::from_str(&replay_log).expect("replay log");
        let position = log["environment_stream_position"]
            .as_i64()
            .expect("stream position");
        assert!(position >= previous_position);
        // The second start sees provider record events from the first start.
        if run_index == 1 {
            assert!(position > previous_position);
        }
        previous_position = position;
        let profile = build_environment_profile_with_display_name(&home.path, Some(DISPLAY_NAME))
            .expect("profile after binary");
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
        assert_eq!(state.display_name(), before_state.display_name());
        assert_eq!(
            state.saved_binding_rules(),
            before_state.saved_binding_rules()
        );
        assert!(state.provider_record(LOCAL_PROVIDER_ID).is_some());
        let stored =
            tokio::time::timeout(WAIT_TIMEOUT, read_keyboard_bindings(&system.store_handle()))
                .await
                .expect("binding read timeout")
                .expect("keyboard bindings");
        assert!(stored.problems.is_empty());
        assert!(
            stored
                .effective
                .contains(&raktar_server_rule(SAVED_KEYBOARD_CHORD))
        );
        assert!(
            stored
                .effective
                .contains(&raktar_server_rule(SECONDARY_CHORD))
        );
        let profile = build_environment_profile_with_display_name(&home.path, state.display_name())
            .expect("profile after restart");
        assert_eq!(profile.display_name, before_profile.display_name);
        assert_eq!(
            profile.environment_identity,
            before_profile.environment_identity
        );
        drop(handle);
        system.shutdown().await;
    });
}

fn raktar_server_rule(chord: &str) -> raktar_server::environment_parts::KeyboardBindingRuleRecord {
    let rule = keyboard_rule(chord);
    raktar_server::environment_parts::KeyboardBindingRuleRecord {
        action: rule.action,
        chord: rule.chord,
        condition: rule.condition,
    }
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
