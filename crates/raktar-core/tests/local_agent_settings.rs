use raktar_core::{
    ACP_DRIVER_NAME, CoreError, DecisionState, LOCAL_AGENT_SETTINGS_KIND,
    LOCAL_AGENT_SETTINGS_SAVED_EVENT, LOCAL_PROVIDER_ID, PROVIDER_DRIVER_MAX_CHARS,
    SaveLocalAgentSettings, StoredProviderSettings, ValueRecordChange, apply,
    decide_save_local_agent_settings, decode_local_agent_settings, decode_stored_provider_settings,
    encode_local_agent_settings_record, is_valid_provider_driver, normalize_environment_name,
    normalize_provider_driver, rebuild, reject_settings_file,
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
            "driver".to_string(),
            Value::Text(ACP_DRIVER_NAME.to_string()),
        ),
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
    let missing_driver = Value::Record(vec![(
        "executable".to_string(),
        Value::Text("agent".to_string()),
    )]);
    let missing_driver_text = write(&missing_driver, VALUE_VERSION).expect("write missing driver");
    assert!(decode_stored_provider_settings(&missing_driver_text).is_err());
    let missing_name = Value::Record(vec![
        (
            "driver".to_string(),
            Value::Text(ACP_DRIVER_NAME.to_string()),
        ),
        (
            "environment".to_string(),
            Value::List(vec![Value::Record(vec![(
                "value".to_string(),
                Value::Text("x".to_string()),
            )])]),
        ),
    ]);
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

#[test]
fn b152_b159_provider_driver_bounds_and_characters() {
    let at_limit = format!("a{}", "b".repeat(PROVIDER_DRIVER_MAX_CHARS - 1));
    assert!(is_valid_provider_driver(&at_limit));
    assert_eq!(
        normalize_provider_driver(&format!("  {at_limit}  ")).expect("at limit"),
        at_limit
    );
    let over_limit = format!("a{}", "b".repeat(PROVIDER_DRIVER_MAX_CHARS));
    assert!(!is_valid_provider_driver(&over_limit));
    assert_eq!(
        normalize_provider_driver(&over_limit),
        Err(CoreError::InvalidLocalAgentSettings)
    );
    for bad in ["", "   ", "1acp", "_acp", "-acp", "acp bad", "acp/1", "écp"] {
        assert!(
            normalize_provider_driver(bad).is_err(),
            "driver {bad:?} must fail"
        );
    }
    for good in ["acp", "A_1-b", "  acp  "] {
        assert!(normalize_provider_driver(good).is_ok());
    }
}

#[test]
fn b159_b166_b167_b170_decode_stored_provider_settings_splits_file_and_provider_errors() {
    let blank_accent = write(
        &Value::Record(vec![
            (
                "driver".to_string(),
                Value::Text(ACP_DRIVER_NAME.to_string()),
            ),
            ("accent_color".to_string(), Value::Text(" \t ".to_string())),
        ]),
        VALUE_VERSION,
    )
    .expect("encode blank accent");
    assert!(decode_stored_provider_settings(&blank_accent).is_err());

    let numeric_exec = write(
        &Value::Record(vec![
            (
                "driver".to_string(),
                Value::Text(ACP_DRIVER_NAME.to_string()),
            ),
            ("executable".to_string(), Value::I64(7)),
        ]),
        VALUE_VERSION,
    )
    .expect("encode numeric exec");
    let StoredProviderSettings::Unavailable { error, .. } =
        decode_stored_provider_settings(&numeric_exec).expect("must not reject file")
    else {
        panic!("numeric executable must mark provider unavailable");
    };
    assert!(error.contains("executable"));
    assert!(error.contains("7"));

    let unknown_driver = write(
        &Value::Record(vec![(
            "driver".to_string(),
            Value::Text("custom_driver-9".to_string()),
        )]),
        VALUE_VERSION,
    )
    .expect("encode unknown driver");
    let StoredProviderSettings::Unavailable { error, .. } =
        decode_stored_provider_settings(&unknown_driver).expect("must not reject file")
    else {
        panic!("unknown driver must mark provider unavailable");
    };
    assert!(error.contains("custom_driver-9"));
}

#[test]
fn b159_b170_driver_config_accepts_valid_source_and_distribution() {
    for source in ["registry", "local", "local_command", "local-command"] {
        for pref in ["automatic", "binary", "npx", "uvx"] {
            let text = write(
                &Value::Record(vec![
                    (
                        "driver".to_string(),
                        Value::Text(ACP_DRIVER_NAME.to_string()),
                    ),
                    (
                        "driver_config".to_string(),
                        Value::Record(vec![
                            ("source".to_string(), Value::Text(format!(" {source} "))),
                            (
                                "distribution_preference".to_string(),
                                Value::Text(format!(" {pref} ")),
                            ),
                            (
                                "agent_id".to_string(),
                                Value::Text("  my-agent  ".to_string()),
                            ),
                            (
                                "auth_method_id".to_string(),
                                Value::Text("  oauth  ".to_string()),
                            ),
                        ]),
                    ),
                ]),
                VALUE_VERSION,
            )
            .expect("encode valid driver config");
            assert!(matches!(
                decode_stored_provider_settings(&text),
                Ok(StoredProviderSettings::Valid(_))
            ));
        }
    }
}

fn encode_driver_config_record(field: &str, value: &str) -> String {
    write(
        &Value::Record(vec![
            (
                "driver".to_string(),
                Value::Text(ACP_DRIVER_NAME.to_string()),
            ),
            (
                "driver_config".to_string(),
                Value::Record(vec![(field.to_string(), Value::Text(value.to_string()))]),
            ),
        ]),
        VALUE_VERSION,
    )
    .expect("encode driver config")
}

#[test]
fn b159_b170_driver_config_marks_bad_source_and_distribution_unavailable() {
    for (field, bad) in [("source", "remote"), ("distribution_preference", "cargo")] {
        let text = encode_driver_config_record(field, bad);
        let StoredProviderSettings::Unavailable { error, .. } =
            decode_stored_provider_settings(&text).expect("must not reject file")
        else {
            panic!("bad {field} must mark provider unavailable");
        };
        assert!(error.contains(field));
        assert!(error.contains(bad));
    }
}

#[test]
fn r4_2_b159_b170_token_and_credential_url_values_never_echo_in_errors() {
    let secrets = [
        ("source", "ghp_AbCdEf1234567890GhIjKlMnOpQrStUvWx", "ghp_"),
        ("source", "sk_live_Secret99", "sk_live"),
        (
            "source",
            "https://alice:hunter2@proxy.example.com/agent",
            "hunter2",
        ),
        (
            "distribution_preference",
            "ghp_AbCdEf1234567890GhIjKlMnOpQrStUvWx",
            "ghp_",
        ),
        (
            "distribution_preference",
            "https://alice:hunter2@proxy.example.com/pkg",
            "hunter2",
        ),
    ];
    for (field, secret_value, marker) in secrets {
        let text = encode_driver_config_record(field, secret_value);
        let StoredProviderSettings::Unavailable { error, .. } =
            decode_stored_provider_settings(&text).expect("must not reject file")
        else {
            panic!("bad {field} must mark provider unavailable");
        };
        assert!(error.contains(field), "error must name {field}: {error}");
        assert!(
            !error.contains(marker) && !error.contains(secret_value),
            "error must not echo secret value: {error}"
        );
    }
}
