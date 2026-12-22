mod common;

use std::sync::Arc;

use common::http::{send_command, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use raktar_server::environment_parts::{
    KeyboardBindingRuleRecord, read_saved_keyboard_bindings, read_server_settings,
};
use raktar_wire::{KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE, SERVER_SETTINGS_SAVE};
use serde_json::{Value, json};

const BASE_SECONDS: i64 = 1_798_761_600;
const NEW_THREAD_ACTION: &str = "new_thread";
const NEW_THREAD_PRIMARY_CHORD: &str = "primary+n";
const NEW_THREAD_OTHER_CHORD: &str = "primary+m";
const NEW_THREAD_CONDITION: &str = "terminal_not_focused";

fn session_token(port: u16) -> String {
    let response = start_session(port, &token_for_seconds(BASE_SECONDS));
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

fn rule(chord: &str) -> Value {
    json!({
        "action": NEW_THREAD_ACTION,
        "chord": chord,
        "condition": NEW_THREAD_CONDITION,
    })
}

fn rule_record(chord: &str) -> KeyboardBindingRuleRecord {
    KeyboardBindingRuleRecord {
        action: NEW_THREAD_ACTION.to_string(),
        chord: chord.to_string(),
        condition: Some(NEW_THREAD_CONDITION.to_string()),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn second_session_reads_saved_server_settings_and_keyboard_bindings() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("environment-parts", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let store = rig.system.store_handle();
    let initial_settings = read_server_settings(&store)
        .await
        .expect("default settings");
    assert_eq!(initial_settings.display_name, "");
    assert!(
        read_saved_keyboard_bindings(&store)
            .await
            .expect("default bindings")
            .is_empty()
    );

    let first_session = session_token(rig.port);
    let response = send_command(
        rig.port,
        &first_session,
        "cmd-1",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": "  Work Desk  "}),
    );
    assert_eq!(response.status, 200);
    assert_eq!(
        response.json()["payload"],
        json!({"cursor": 1, "settings": {"display_name": "Work Desk"}})
    );
    let save_payload = json!({
        "binding": rule(NEW_THREAD_OTHER_CHORD),
        "replaced_binding": rule(NEW_THREAD_PRIMARY_CHORD),
    });
    let response = send_command(
        rig.port,
        &first_session,
        "cmd-2",
        KEYBOARD_BINDING_SAVE,
        save_payload,
    );
    assert_eq!(response.status, 200);

    let second_session = session_token(rig.port);
    assert_ne!(first_session, second_session);
    let settings = read_server_settings(&store)
        .await
        .expect("saved server settings");
    assert_eq!(settings.display_name, "Work Desk");
    let bindings = read_saved_keyboard_bindings(&store)
        .await
        .expect("saved keyboard bindings");
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].action, NEW_THREAD_ACTION);
    assert_eq!(bindings[0].chord, NEW_THREAD_OTHER_CHORD);
    assert_eq!(bindings[0].condition.as_deref(), Some(NEW_THREAD_CONDITION));
    assert_eq!(
        bindings[0].replaces,
        Some(rule_record(NEW_THREAD_PRIMARY_CHORD))
    );

    let reset_payload = json!({
        "default_binding": rule(NEW_THREAD_PRIMARY_CHORD),
        "replaced_binding": rule(NEW_THREAD_OTHER_CHORD),
    });
    let response = send_command(
        rig.port,
        &second_session,
        "cmd-3",
        KEYBOARD_BINDING_RESET,
        reset_payload,
    );
    assert_eq!(response.status, 200);
    assert_eq!(
        response.json()["payload"],
        json!({"cursor": 3, "binding": rule(NEW_THREAD_PRIMARY_CHORD)})
    );
    let response = send_command(
        rig.port,
        &second_session,
        "cmd-4",
        SERVER_SETTINGS_SAVE,
        json!({}),
    );
    assert_eq!(response.status, 200);
    assert_eq!(
        response.json()["payload"],
        json!({"cursor": 3, "settings": {"display_name": "Work Desk"}})
    );
    assert!(
        read_saved_keyboard_bindings(&store)
            .await
            .expect("reset bindings")
            .is_empty()
    );
    rig.shutdown().await;
}
