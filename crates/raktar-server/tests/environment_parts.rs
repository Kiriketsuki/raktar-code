mod common;

use std::sync::Arc;
use std::time::Duration;

use common::http::{Response, send_command, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use raktar_core::binding_rules::{
    BINDING_RULE_KIND, BindingRule as CoreBindingRule, decode_saved_binding_rule,
};
use raktar_core::{
    LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, encode_local_agent_settings_record,
};
use raktar_messages::{LocalAgentEnvironmentVariable, LocalAgentSettings};
use raktar_server::environment_parts::{
    KeyboardBindingRuleRecord, KeyboardBindingsRecord, local_agent_settings,
    read_keyboard_bindings, read_server_settings,
};
use raktar_server::state_home;
use raktar_wire::{KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE, SERVER_SETTINGS_SAVE};
use serde_json::{Value, json};

const BASE_SECONDS: i64 = 1_798_761_600;
const THREAD_ACTION: &str = "new_thread";
const PRIMARY_CHORD: &str = "primary+n";
const SECONDARY_CHORD: &str = "primary+shift+o";
const OTHER_CHORD: &str = "primary+m";
const THREAD_CONDITION: &str = "terminal_not_focused";
const SIDEBAR_ACTION: &str = "sidebar_show_hide";
const SIDEBAR_PRIMARY_CHORD: &str = "primary+b";
const SIDEBAR_OTHER_CHORD: &str = "primary+x";

fn session_token(port: u16) -> String {
    let response = start_session(port, &token_for_seconds(BASE_SECONDS));
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

fn rule(action: &str, chord: &str, condition: Option<&str>) -> Value {
    match condition {
        Some(condition) => json!({"action": action, "chord": chord, "condition": condition}),
        None => json!({"action": action, "chord": chord}),
    }
}

fn rule_record(chord: &str) -> KeyboardBindingRuleRecord {
    KeyboardBindingRuleRecord {
        action: THREAD_ACTION.to_string(),
        chord: chord.to_string(),
        condition: Some(THREAD_CONDITION.to_string()),
    }
}

fn has_rule(record: &KeyboardBindingsRecord, action: &str, chord: &str) -> bool {
    record
        .effective
        .iter()
        .any(|binding| binding.action == action && binding.chord == chord)
}

fn save_binding(
    rig: &Rig,
    session: &str,
    id: &str,
    binding: Value,
    replaced: Option<Value>,
) -> Response {
    let payload = match replaced {
        Some(replaced) => json!({"binding": binding, "replaced_binding": replaced}),
        None => json!({"binding": binding}),
    };
    send_command(rig.port, session, id, KEYBOARD_BINDING_SAVE, payload)
}

fn reset_binding(rig: &Rig, session: &str, id: &str, default: Value, replaced: Value) -> Response {
    send_command(
        rig.port,
        session,
        id,
        KEYBOARD_BINDING_RESET,
        json!({"default_binding": default, "replaced_binding": replaced}),
    )
}

async fn spawn_rig(name: &str) -> Rig {
    let clock = TestClock::new(BASE_SECONDS);
    Rig::spawn(name, Arc::clone(&clock)).await.ready().await
}

async fn stored_rules(rig: &Rig) -> Vec<CoreBindingRule> {
    rig.system
        .store_handle()
        .read_model_rows(BINDING_RULE_KIND)
        .await
        .expect("binding rows")
        .iter()
        .map(|row| decode_saved_binding_rule(&row.record_text).expect("decode saved rule"))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn default_reads_return_effective_bindings_and_empty_settings() {
    let rig = spawn_rig("environment-parts-defaults").await;
    let store = rig.system.store_handle();
    let settings = read_server_settings(&store).await.expect("settings");
    assert_eq!(settings.display_name, "");
    let initial = read_keyboard_bindings(&store)
        .await
        .expect("default bindings");
    assert!(initial.problems.is_empty());
    assert_eq!(initial.effective.len(), 6);
    assert!(has_rule(&initial, SIDEBAR_ACTION, SIDEBAR_PRIMARY_CHORD));
    assert!(has_rule(&initial, "work_panel_show_hide", "primary+alt+b"));
    assert!(has_rule(&initial, "close_panel_tab", "primary+w"));
    assert!(has_rule(&initial, "stop_work", "escape"));
    assert!(has_rule(&initial, THREAD_ACTION, PRIMARY_CHORD));
    assert!(has_rule(&initial, THREAD_ACTION, SECONDARY_CHORD));
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn second_session_reads_saved_settings_and_effective_bindings() {
    let rig = spawn_rig("environment-parts").await;
    let store = rig.system.store_handle();
    let first_session = session_token(rig.port);
    let saved = send_command(
        rig.port,
        &first_session,
        "cmd-1",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": "  Work Desk  "}),
    );
    assert_eq!(saved.status, 200);
    assert_eq!(
        saved.json()["payload"],
        json!({"cursor": 1, "settings": {"display_name": "Work Desk"}})
    );
    let binding = save_binding(
        &rig,
        &first_session,
        "cmd-2",
        rule(THREAD_ACTION, OTHER_CHORD, Some(THREAD_CONDITION)),
        Some(rule(THREAD_ACTION, PRIMARY_CHORD, Some(THREAD_CONDITION))),
    );
    assert_eq!(binding.status, 200);
    let second_session = session_token(rig.port);
    assert_ne!(first_session, second_session);
    let settings = read_server_settings(&store).await.expect("saved settings");
    assert_eq!(settings.display_name, "Work Desk");
    let active = read_keyboard_bindings(&store)
        .await
        .expect("saved bindings");
    assert!(active.problems.is_empty());
    assert!(has_rule(&active, THREAD_ACTION, OTHER_CHORD));
    assert!(has_rule(&active, THREAD_ACTION, SECONDARY_CHORD));
    assert!(!has_rule(&active, THREAD_ACTION, PRIMARY_CHORD));
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_keyboard_bindings_tracks_reset_effective_list() {
    let rig = spawn_rig("environment-parts-reset").await;
    let session = session_token(rig.port);
    let saved = save_binding(
        &rig,
        &session,
        "cmd-1",
        rule(THREAD_ACTION, OTHER_CHORD, Some(THREAD_CONDITION)),
        Some(rule(THREAD_ACTION, PRIMARY_CHORD, Some(THREAD_CONDITION))),
    );
    assert_eq!(saved.status, 200);
    let response = reset_binding(
        &rig,
        &session,
        "cmd-2",
        rule(THREAD_ACTION, PRIMARY_CHORD, Some(THREAD_CONDITION)),
        rule(THREAD_ACTION, OTHER_CHORD, Some(THREAD_CONDITION)),
    );
    assert_eq!(response.status, 200);
    assert_eq!(response.json()["payload"]["cursor"], 2);
    let active = read_keyboard_bindings(&rig.system.store_handle())
        .await
        .expect("reset bindings");
    assert!(active.problems.is_empty());
    assert!(has_rule(&active, THREAD_ACTION, PRIMARY_CHORD));
    assert!(has_rule(&active, THREAD_ACTION, SECONDARY_CHORD));
    assert!(!has_rule(&active, THREAD_ACTION, OTHER_CHORD));
    let reset = rule_record(PRIMARY_CHORD);
    assert_eq!(active.effective.last(), Some(&reset));
    rig.shutdown().await;
}

fn assert_unreadable_rule_problems(active: &KeyboardBindingsRecord) {
    assert_eq!(active.problems.len(), 2);
    assert_eq!(
        active
            .problems
            .iter()
            .map(|problem| (problem.place, problem.kind.as_str()))
            .collect::<Vec<_>>(),
        vec![(0, "unreadable-rule"), (1, "unreadable-rule")]
    );
    assert!(active.problems[0].message.contains("stop_work"));
    assert!(active.problems[0].message.contains("primary+n+o"));
    assert!(active.problems[0].message.contains("chord"));
    assert!(active.problems[1].message.contains("work_panel_show_hide"));
    assert!(active.problems[1].message.contains("primary+y"));
    assert!(active.problems[1].message.contains("condition"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_keyboard_bindings_reports_unreadable_rule_problems() {
    let rig = spawn_rig("environment-parts-unreadable").await;
    let session = session_token(rig.port);
    let bad_chord = save_binding(
        &rig,
        &session,
        "cmd-1",
        rule("stop_work", "primary+n+o", None),
        None,
    );
    assert_eq!(bad_chord.status, 200);
    let bad_condition = save_binding(
        &rig,
        &session,
        "cmd-2",
        rule("work_panel_show_hide", "primary+y", Some("not (alpha")),
        None,
    );
    assert_eq!(bad_condition.status, 200);
    let active = read_keyboard_bindings(&rig.system.store_handle())
        .await
        .expect("read bindings");
    assert_unreadable_rule_problems(&active);
    assert!(has_rule(&active, "stop_work", "escape"));
    assert!(has_rule(&active, "work_panel_show_hide", "primary+alt+b"));
    assert!(!has_rule(&active, "stop_work", "primary+n+o"));
    assert!(!has_rule(&active, "work_panel_show_hide", "primary+y"));
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn issue_164_saves_keep_distinct_rows_and_effective_list() {
    let rig = spawn_rig("environment-parts-164").await;
    let session = session_token(rig.port);
    let b = rule(SIDEBAR_ACTION, SIDEBAR_OTHER_CHORD, None);
    let d = rule(SIDEBAR_ACTION, SIDEBAR_PRIMARY_CHORD, None);
    let first = save_binding(&rig, &session, "cmd-b", b.clone(), Some(d.clone()));
    assert_eq!(first.status, 200);
    let state = rig.system.handle().decision_state().await.expect("state");
    assert_eq!(stored_rules(&rig).await, state.saved_binding_rules());
    let second = save_binding(&rig, &session, "cmd-d", d.clone(), None);
    assert_eq!(second.status, 200);
    let state = rig.system.handle().decision_state().await.expect("state");
    assert_eq!(state.saved_binding_rules().len(), 2);
    assert_eq!(stored_rules(&rig).await, state.saved_binding_rules());
    let rows = rig
        .system
        .store_handle()
        .read_model_rows(BINDING_RULE_KIND)
        .await
        .expect("rows");
    assert_ne!(rows[0].key, rows[1].key);
    let active = read_keyboard_bindings(&rig.system.store_handle())
        .await
        .expect("read");
    assert!(active.problems.is_empty());
    assert!(has_rule(&active, SIDEBAR_ACTION, SIDEBAR_OTHER_CHORD));
    assert!(has_rule(&active, SIDEBAR_ACTION, SIDEBAR_PRIMARY_CHORD));
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn issue_164_reset_keeps_rows_and_state_agree() {
    let rig = spawn_rig("environment-parts-164-reset").await;
    let session = session_token(rig.port);
    let b = rule(SIDEBAR_ACTION, SIDEBAR_OTHER_CHORD, None);
    let d = rule(SIDEBAR_ACTION, SIDEBAR_PRIMARY_CHORD, None);
    assert_eq!(
        save_binding(&rig, &session, "cmd-b", b.clone(), Some(d.clone())).status,
        200
    );
    assert_eq!(
        save_binding(&rig, &session, "cmd-d", d.clone(), None).status,
        200
    );
    let reset = reset_binding(&rig, &session, "cmd-reset", d.clone(), b.clone());
    assert_eq!(reset.status, 200);
    let state = rig.system.handle().decision_state().await.expect("state");
    assert_eq!(state.saved_binding_rules().len(), 1);
    assert_eq!(state.saved_binding_rules()[0].chord, SIDEBAR_PRIMARY_CHORD);
    assert_eq!(stored_rules(&rig).await, state.saved_binding_rules());
    let rows = rig
        .system
        .store_handle()
        .read_model_rows(BINDING_RULE_KIND)
        .await
        .expect("rows");
    assert_eq!(rows.len(), 1);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b162_b163_local_agent_settings_read_redacts_sensitive_values() {
    let rig = spawn_rig("environment-parts-agent-settings").await;
    let store = rig.system.store_handle();
    let initial = local_agent_settings(&store)
        .await
        .expect("default settings");
    assert!(initial.is_empty());
    let settings = LocalAgentSettings {
        enabled: true,
        display_name: None,
        executable: "  agent  ".to_string(),
        arguments: vec!["--models".to_string(), "a=Alpha".to_string()],
        environment: vec![
            LocalAgentEnvironmentVariable {
                name: "PLAIN".to_string(),
                value: "visible".to_string(),
                sensitive: false,
                redacted: false,
            },
            LocalAgentEnvironmentVariable {
                name: "SECRET".to_string(),
                value: "hidden".to_string(),
                sensitive: true,
                redacted: false,
            },
        ],
    };
    let text = encode_local_agent_settings_record(&settings).expect("encode settings");
    let connection =
        rusqlite::Connection::open(state_home::database_path(&rig.home.path)).expect("raw db");
    connection
        .busy_timeout(Duration::from_secs(10))
        .expect("busy timeout");
    connection
        .execute(
            "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text",
            rusqlite::params![LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, text],
        )
        .expect("seed local agent settings");
    drop(connection);
    let saved = local_agent_settings(&store)
        .await
        .expect("saved local agent settings");
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].provider_id, LOCAL_PROVIDER_ID);
    assert!(saved[0].enabled);
    assert_eq!(saved[0].executable, "agent");
    assert_eq!(saved[0].arguments, vec!["--models", "a=Alpha"]);
    assert_eq!(saved[0].environment_variables.len(), 2);
    assert_eq!(saved[0].environment_variables[0].name, "PLAIN");
    assert_eq!(
        saved[0].environment_variables[0].value.as_deref(),
        Some("visible")
    );
    assert!(!saved[0].environment_variables[0].sensitive);
    assert!(!saved[0].environment_variables[0].redacted);
    assert_eq!(saved[0].environment_variables[1].name, "SECRET");
    assert_eq!(saved[0].environment_variables[1].value, None);
    assert!(saved[0].environment_variables[1].sensitive);
    assert!(!saved[0].environment_variables[1].redacted);
    rig.shutdown().await;
}
