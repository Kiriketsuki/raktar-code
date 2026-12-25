mod local_agent_settings_support;

use local_agent_settings_support::{STREAM, TIME, named_settings, settings, variable};
use raktar_core::{
    ACP_DRIVER_NAME, CoreError, LOCAL_AGENT_SETTINGS_SAVED_EVENT, LOCAL_PROVIDER_ID,
    PROVIDER_DRIVER_MAX_CHARS, StoredProviderSettings, decode_local_agent_settings,
    decode_stored_provider_settings, is_valid_provider_driver, normalize_environment_name,
    normalize_provider_driver, rebuild,
};
use raktar_messages::{
    Event, LocalAgentSettingsSaved, ToValue, VALUE_VERSION, Value, to_text, write,
};

fn encode_record(fields: Vec<(&str, Value)>) -> String {
    let record = fields
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect();
    write(&Value::Record(record), VALUE_VERSION).expect("encode record")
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

fn encode_driver_config_record(field: &str, value: &str) -> String {
    encode_record(vec![
        ("driver", Value::Text(ACP_DRIVER_NAME.to_string())),
        (
            "driver_config",
            Value::Record(vec![(field.to_string(), Value::Text(value.to_string()))]),
        ),
    ])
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
    let text = encode_record(vec![
        ("driver", Value::Text(ACP_DRIVER_NAME.to_string())),
        ("executable", Value::Text("  agent  ".to_string())),
        ("unknown", Value::Bool(true)),
        (
            "environment",
            Value::List(vec![Value::Record(vec![(
                "name".to_string(),
                Value::Text("TOKEN".to_string()),
            )])]),
        ),
    ]);
    let decoded = decode_local_agent_settings(&text).expect("decode settings");
    assert!(decoded.enabled);
    assert_eq!(decoded.display_name, None);
    assert_eq!(decoded.executable, "agent");
    assert!(decoded.arguments.is_empty());
    assert_eq!(decoded.environment, vec![variable("TOKEN", "", false)]);
    let missing_driver_text = encode_record(vec![("executable", Value::Text("agent".to_string()))]);
    assert!(decode_stored_provider_settings(&missing_driver_text).is_err());
    let missing_name_text = encode_record(vec![
        ("driver", Value::Text(ACP_DRIVER_NAME.to_string())),
        (
            "environment",
            Value::List(vec![Value::Record(vec![(
                "value".to_string(),
                Value::Text("x".to_string()),
            )])]),
        ),
    ]);
    assert!(decode_local_agent_settings(&missing_name_text).is_err());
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
    let blank_accent = encode_record(vec![
        ("driver", Value::Text(ACP_DRIVER_NAME.to_string())),
        ("accent_color", Value::Text(" \t ".to_string())),
    ]);
    assert!(decode_stored_provider_settings(&blank_accent).is_err());

    let numeric_exec = encode_record(vec![
        ("driver", Value::Text(ACP_DRIVER_NAME.to_string())),
        ("executable", Value::I64(7)),
    ]);
    let StoredProviderSettings::Unavailable { error, .. } =
        decode_stored_provider_settings(&numeric_exec).expect("must not reject file")
    else {
        panic!("numeric executable must mark provider unavailable");
    };
    assert!(error.contains("executable"));
    assert!(error.contains("7"));

    let unknown_driver =
        encode_record(vec![("driver", Value::Text("custom_driver-9".to_string()))]);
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
            let text = encode_record(vec![
                ("driver", Value::Text(ACP_DRIVER_NAME.to_string())),
                (
                    "driver_config",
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
            ]);
            assert!(matches!(
                decode_stored_provider_settings(&text),
                Ok(StoredProviderSettings::Valid(_))
            ));
        }
    }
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
