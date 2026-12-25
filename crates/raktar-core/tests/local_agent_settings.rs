mod local_agent_settings_support;

use local_agent_settings_support::{STREAM, TIME, named_settings, settings, variable};
use raktar_core::{
    CoreError, DecisionState, LOCAL_AGENT_SETTINGS_KIND, LOCAL_AGENT_SETTINGS_SAVED_EVENT,
    LOCAL_PROVIDER_ID, SaveLocalAgentSettings, ValueRecordChange, apply,
    decide_save_local_agent_settings, decode_local_agent_settings,
    encode_local_agent_settings_record, rebuild, reject_settings_file,
};
use raktar_messages::{
    LocalAgentEnvironmentVariable, LocalAgentSettings, ReadModelChange, to_text,
};

fn save_input(seq: u32, settings: LocalAgentSettings) -> SaveLocalAgentSettings {
    SaveLocalAgentSettings {
        command_id: format!("cmd-{seq}"),
        event_id: format!("evt-{seq}"),
        stream: STREAM.to_string(),
        occurred_at: TIME.to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        settings,
    }
}

fn secret_variable(value: &str, sensitive: bool, redacted: bool) -> LocalAgentEnvironmentVariable {
    LocalAgentEnvironmentVariable {
        name: "SECRET".to_string(),
        value: value.to_string(),
        sensitive,
        redacted,
    }
}

fn assert_redacted_save_keeps_secret(state: &DecisionState) {
    let redacted = secret_variable("ignored-beside-flag", true, true);
    let kept = decide_save_local_agent_settings(state, &save_input(2, settings(vec![redacted])))
        .expect("save redacted");
    assert!(kept.value_record_changes.is_empty());
    assert_eq!(kept.settings.environment[0].value, "");
    assert!(kept.settings.environment[0].redacted);
}

fn assert_plain_save_deletes_secret(state: &DecisionState) {
    let plain = secret_variable("plain-value", false, true);
    let saved = decide_save_local_agent_settings(state, &save_input(3, settings(vec![plain])))
        .expect("save plain");
    assert_eq!(
        saved.value_record_changes,
        vec![ValueRecordChange::Delete {
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            variable: "SECRET".to_string(),
        }]
    );
    assert_eq!(saved.settings.environment[0].value, "plain-value");
    assert!(!saved.settings.environment[0].redacted);
}

fn assert_empty_sensitive_save_deletes_secret(state: &DecisionState) {
    let empty = secret_variable("", true, false);
    let saved = decide_save_local_agent_settings(state, &save_input(4, settings(vec![empty])))
        .expect("save empty");
    assert_eq!(
        saved.value_record_changes,
        vec![ValueRecordChange::Delete {
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            variable: "SECRET".to_string(),
        }]
    );
    assert!(!saved.settings.environment[0].redacted);
}

#[test]
fn b159_save_local_agent_display_name_trims_and_rebuilds() {
    let state = DecisionState::default();
    let command = save_input(1, named_settings(Some("  Work Agent \t")));
    let decision = decide_save_local_agent_settings(&state, &command).expect("save name");
    assert_eq!(
        decision.settings.display_name.as_deref(),
        Some("Work Agent")
    );
    let next = apply(state, &decision.event).expect("apply event");
    assert_eq!(
        next.local_agent_settings(LOCAL_PROVIDER_ID)
            .and_then(|saved| saved.display_name.as_deref()),
        Some("Work Agent")
    );
    let rebuilt = rebuild(&[to_text(&decision.event).expect("encode event")]).expect("rebuild");
    assert_eq!(rebuilt, next);
}

#[test]
fn b159_display_name_blank_after_trim_is_rejected() {
    let state = DecisionState::default();
    for (index, blank) in ["", " \t\n", "\u{00A0}\u{FEFF}"].iter().enumerate() {
        let command = save_input(index as u32, named_settings(Some(blank)));
        let error = decide_save_local_agent_settings(&state, &command)
            .expect_err("blank display name must fail");
        assert_eq!(error, CoreError::InvalidLocalAgentSettings);
    }
}

#[test]
fn b159_display_name_has_no_maximum_length() {
    let state = DecisionState::default();
    let long = "A".repeat(4_096);
    let command = save_input(1, named_settings(Some(&long)));
    let decision = decide_save_local_agent_settings(&state, &command).expect("long name");
    assert_eq!(
        decision.settings.display_name.as_deref(),
        Some(long.as_str())
    );
}

#[test]
fn b168_absent_display_name_is_valid_and_removes_stored_name() {
    let state = DecisionState::default();
    let first =
        decide_save_local_agent_settings(&state, &save_input(1, named_settings(Some("Old"))))
            .expect("save name");
    let named = apply(state, &first.event).expect("apply name");
    assert_eq!(
        named
            .local_agent_settings(LOCAL_PROVIDER_ID)
            .and_then(|saved| saved.display_name.as_deref()),
        Some("Old")
    );
    let second = decide_save_local_agent_settings(&named, &save_input(2, named_settings(None)))
        .expect("remove name");
    assert_eq!(second.settings.display_name, None);
    let removed = apply(named, &second.event).expect("apply removal");
    assert_eq!(
        removed
            .local_agent_settings(LOCAL_PROVIDER_ID)
            .expect("settings")
            .display_name,
        None
    );
    let text = encode_local_agent_settings_record(&second.settings).expect("encode settings");
    assert_eq!(
        decode_local_agent_settings(&text)
            .expect("decode settings")
            .display_name,
        None
    );
}

#[test]
fn b2_b37_save_local_agent_settings_commits_event_and_read_model_row() {
    let state = DecisionState::default();
    let command = save_input(1, settings(vec![variable(" SECRET ", "value", true)]));
    let decision = decide_save_local_agent_settings(&state, &command).expect("save settings");
    assert_eq!(decision.event.event_type, LOCAL_AGENT_SETTINGS_SAVED_EVENT);
    assert_eq!(decision.event.stream_position, 1);
    assert_eq!(decision.settings.executable, "agent");
    assert_eq!(decision.settings.environment[0].name, "SECRET");
    let ReadModelChange::Put {
        kind,
        key,
        record_text,
        ..
    } = decision.read_model_change.clone()
    else {
        panic!("local agent settings row must be put");
    };
    assert_eq!(kind, LOCAL_AGENT_SETTINGS_KIND);
    assert_eq!(key, LOCAL_PROVIDER_ID);
    let stored = decode_local_agent_settings(&record_text).expect("decode stored");
    assert_eq!(stored, decision.settings);
    let next = apply(state, &decision.event).expect("apply event");
    assert_eq!(
        next.local_agent_settings(LOCAL_PROVIDER_ID),
        Some(&decision.settings)
    );
    let rebuilt = rebuild(&[to_text(&decision.event).expect("encode event")]).expect("rebuild");
    assert_eq!(rebuilt, next);
}

#[test]
fn b170_e24_guard_rejects_local_agent_save_on_rejected_file() {
    let state = reject_settings_file(DecisionState::default());
    let error = decide_save_local_agent_settings(&state, &save_input(1, settings(Vec::new())))
        .expect_err("rejected file must fail save");
    assert!(matches!(error, CoreError::SettingsFileRejected(_)));
}

#[test]
fn b192_b193_b196_save_sanitizes_settings_and_plans_value_records() {
    let state = DecisionState::default();
    let sensitive = secret_variable("first-value", true, false);
    let decision =
        decide_save_local_agent_settings(&state, &save_input(1, settings(vec![sensitive])))
            .expect("save sensitive");
    assert_eq!(decision.settings.environment[0].value, "");
    assert!(decision.settings.environment[0].redacted);
    assert_eq!(
        decision.value_record_changes,
        vec![ValueRecordChange::Put {
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            variable: "SECRET".to_string(),
            value: "first-value".to_string(),
        }]
    );
    let event_text = to_text(&decision.event).expect("encode event");
    assert!(!event_text.contains("first-value"));
    let ReadModelChange::Put { record_text, .. } = decision.read_model_change.clone() else {
        panic!("local agent settings row must be put");
    };
    assert!(!record_text.contains("first-value"));
    let next = apply(state, &decision.event).expect("apply");
    assert_redacted_save_keeps_secret(&next);
    assert_plain_save_deletes_secret(&next);
    assert_empty_sensitive_save_deletes_secret(&next);
}

#[test]
fn f4_b193_redacted_flag_without_previous_record_plans_delete() {
    let state = DecisionState::default();
    let request = secret_variable("", true, true);
    let first = decide_save_local_agent_settings(&state, &save_input(1, settings(vec![request])))
        .expect("redacted on absent record");
    assert_eq!(
        first.value_record_changes,
        vec![ValueRecordChange::Delete {
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            variable: "SECRET".to_string(),
        }]
    );
    assert!(first.settings.environment[0].redacted);
    let next = apply(state, &first.event).expect("apply");
    let second = decide_save_local_agent_settings(
        &next,
        &save_input(2, settings(vec![secret_variable("", true, true)])),
    )
    .expect("second redacted save");
    assert!(second.value_record_changes.is_empty());
}

#[test]
fn f6_debug_forms_hide_sensitive_values() {
    let variable = secret_variable("clear-secret-value", true, false);
    assert!(!format!("{variable:?}").contains("clear-secret-value"));
    assert!(!format!("{:?}", settings(vec![variable])).contains("clear-secret-value"));
    let change = ValueRecordChange::Put {
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        variable: "SECRET".to_string(),
        value: "clear-secret-value".to_string(),
    };
    assert!(!format!("{change:?}").contains("clear-secret-value"));
}
