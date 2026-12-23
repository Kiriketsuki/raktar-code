use raktar_core::{
    CoreError, DecisionState, LOCAL_AGENT_SETTINGS_KIND, LOCAL_AGENT_SETTINGS_SAVED_EVENT,
    LOCAL_PROVIDER_ID, SaveLocalAgentSettings, ValueRecordChange, apply,
    decide_save_local_agent_settings, decode_local_agent_settings, normalize_environment_name,
    rebuild, reject_settings_file,
};
use raktar_messages::{
    Event, LocalAgentEnvironmentVariable, LocalAgentSettings, LocalAgentSettingsSaved, ToValue,
    VALUE_VERSION, Value, to_text, write,
};

const STREAM: &str = "environment:env-1";
const TIME: &str = "2026-12-21T16:00:00Z";

fn variable(name: &str, value: &str, sensitive: bool) -> LocalAgentEnvironmentVariable {
    LocalAgentEnvironmentVariable {
        name: name.to_string(),
        value: value.to_string(),
        sensitive,
        redacted: false,
    }
}

fn settings(environment: Vec<LocalAgentEnvironmentVariable>) -> LocalAgentSettings {
    LocalAgentSettings {
        enabled: true,
        display_name: None,
        executable: "  agent  ".to_string(),
        arguments: vec!["--models".to_string(), "a=Model A".to_string()],
        environment,
    }
}

fn named_settings(display_name: Option<&str>) -> LocalAgentSettings {
    let mut settings = settings(Vec::new());
    settings.display_name = display_name.map(str::to_string);
    settings
}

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

#[test]
fn a15_b40_e11_environment_names_trim_then_check_length_and_characters() {
    let at_limit = "A".repeat(128);
    assert_eq!(
        normalize_environment_name(&format!("  {at_limit}  ")).expect("at limit"),
        at_limit
    );
    let over_limit = "A".repeat(129);
    assert_eq!(
        normalize_environment_name(&over_limit),
        Err(CoreError::InvalidLocalAgentSettings)
    );
    for bad in ["", "   ", "1ABC", "BAD-NAME", "BAD NAME", "ÉNAME"] {
        assert!(
            normalize_environment_name(bad).is_err(),
            "name {bad:?} must fail"
        );
    }
    for good in ["_A", "a1_B2", "PATH"] {
        assert_eq!(normalize_environment_name(good).expect("valid name"), good);
    }
}

#[test]
fn b168_decode_local_agent_settings_applies_defaults_and_ignores_unknown_fields() {
    let value = Value::Record(vec![
        (
            "executable".to_string(),
            Value::Text("  agent  ".to_string()),
        ),
        ("unknown".to_string(), Value::Bool(true)),
        (
            "environment".to_string(),
            Value::List(vec![Value::Record(vec![(
                "name".to_string(),
                Value::Text("TOKEN".to_string()),
            )])]),
        ),
    ]);
    let text = write(&value, VALUE_VERSION).expect("write settings");
    let decoded = decode_local_agent_settings(&text).expect("decode settings");
    assert!(decoded.enabled);
    assert_eq!(decoded.display_name, None);
    assert_eq!(decoded.executable, "agent");
    assert!(decoded.arguments.is_empty());
    assert_eq!(decoded.environment, vec![variable("TOKEN", "", false)]);
    let number_executable = Value::Record(vec![("executable".to_string(), Value::I64(7))]);
    let bad_text = write(&number_executable, VALUE_VERSION).expect("write bad");
    assert!(decode_local_agent_settings(&bad_text).is_err());
    let missing_name = Value::Record(vec![(
        "environment".to_string(),
        Value::List(vec![Value::Record(vec![(
            "value".to_string(),
            Value::Text("x".to_string()),
        )])]),
    )]);
    let missing_name_text = write(&missing_name, VALUE_VERSION).expect("write bad env");
    assert!(decode_local_agent_settings(&missing_name_text).is_err());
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
    let text = to_text(&second.settings).expect("encode settings");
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
    let raktar_messages::ReadModelChange::Put {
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
    let sensitive = LocalAgentEnvironmentVariable {
        name: "SECRET".to_string(),
        value: "first-value".to_string(),
        sensitive: true,
        redacted: false,
    };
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
    let raktar_messages::ReadModelChange::Put { record_text, .. } =
        decision.read_model_change.clone()
    else {
        panic!("local agent settings row must be put");
    };
    assert!(!record_text.contains("first-value"));
    let next = apply(state, &decision.event).expect("apply");
    let redacted = LocalAgentEnvironmentVariable {
        name: "SECRET".to_string(),
        value: "ignored-beside-flag".to_string(),
        sensitive: true,
        redacted: true,
    };
    let kept = decide_save_local_agent_settings(&next, &save_input(2, settings(vec![redacted])))
        .expect("save redacted");
    assert!(kept.value_record_changes.is_empty());
    assert_eq!(kept.settings.environment[0].value, "");
    assert!(kept.settings.environment[0].redacted);
    let plain = decide_save_local_agent_settings(
        &next,
        &save_input(
            3,
            settings(vec![LocalAgentEnvironmentVariable {
                name: "SECRET".to_string(),
                value: "plain-value".to_string(),
                sensitive: false,
                redacted: true,
            }]),
        ),
    )
    .expect("save plain");
    assert_eq!(
        plain.value_record_changes,
        vec![ValueRecordChange::Delete {
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            variable: "SECRET".to_string(),
        }]
    );
    assert_eq!(plain.settings.environment[0].value, "plain-value");
    assert!(!plain.settings.environment[0].redacted);
    let empty = decide_save_local_agent_settings(
        &next,
        &save_input(
            4,
            settings(vec![LocalAgentEnvironmentVariable {
                name: "SECRET".to_string(),
                value: String::new(),
                sensitive: true,
                redacted: false,
            }]),
        ),
    )
    .expect("save empty");
    assert_eq!(
        empty.value_record_changes,
        vec![ValueRecordChange::Delete {
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            variable: "SECRET".to_string(),
        }]
    );
    assert!(!empty.settings.environment[0].redacted);
}

#[test]
fn f4_b193_redacted_flag_without_previous_record_plans_delete() {
    let state = DecisionState::default();
    let request = LocalAgentEnvironmentVariable {
        name: "SECRET".to_string(),
        value: String::new(),
        sensitive: true,
        redacted: true,
    };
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
        &save_input(
            2,
            settings(vec![LocalAgentEnvironmentVariable {
                name: "SECRET".to_string(),
                value: String::new(),
                sensitive: true,
                redacted: true,
            }]),
        ),
    )
    .expect("second redacted save");
    assert!(second.value_record_changes.is_empty());
}

#[test]
fn f6_debug_forms_hide_sensitive_values() {
    let variable = LocalAgentEnvironmentVariable {
        name: "SECRET".to_string(),
        value: "clear-secret-value".to_string(),
        sensitive: true,
        redacted: false,
    };
    assert!(!format!("{variable:?}").contains("clear-secret-value"));
    assert!(!format!("{:?}", settings(vec![variable])).contains("clear-secret-value"));
    let change = ValueRecordChange::Put {
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        variable: "SECRET".to_string(),
        value: "clear-secret-value".to_string(),
    };
    assert!(!format!("{change:?}").contains("clear-secret-value"));
}

fn bad_settings_event(position: u64) -> String {
    let payload = LocalAgentSettingsSaved {
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        settings: settings(vec![variable("1BAD", "value", false)]),
    };
    let event = Event {
        event_sequence: 0,
        event_id: format!("evt-{position}"),
        command_id: Some(format!("cmd-{position}")),
        stream: STREAM.to_string(),
        stream_position: position,
        event_type: LOCAL_AGENT_SETTINGS_SAVED_EVENT.to_string(),
        occurred_at: TIME.to_string(),
        run_id: None,
        turn_step_id: None,
        payload: payload.to_value(),
    };
    to_text(&event).expect("encode event")
}

#[test]
fn b166_b174_bad_last_local_agent_event_rejects_the_file() {
    let text = bad_settings_event(1);
    let state = rebuild(&[text]).expect("rebuild");
    assert!(state.settings_file_rejected());
    assert!(state.local_agent_settings(LOCAL_PROVIDER_ID).is_none());
}

#[test]
fn b166_b174_bad_last_display_name_event_rejects_the_file() {
    let mut settings = named_settings(Some("   "));
    settings.environment = vec![variable("GOOD", "value", false)];
    let payload = LocalAgentSettingsSaved {
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        settings,
    };
    let event = Event {
        event_sequence: 0,
        event_id: "evt-blank-name".to_string(),
        command_id: Some("cmd-blank-name".to_string()),
        stream: STREAM.to_string(),
        stream_position: 1,
        event_type: LOCAL_AGENT_SETTINGS_SAVED_EVENT.to_string(),
        occurred_at: TIME.to_string(),
        run_id: None,
        turn_step_id: None,
        payload: payload.to_value(),
    };
    let text = to_text(&event).expect("encode event");
    let state = rebuild(&[text]).expect("rebuild");
    assert!(state.settings_file_rejected());
    assert!(state.local_agent_settings(LOCAL_PROVIDER_ID).is_none());
}
