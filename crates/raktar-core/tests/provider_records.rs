mod common;

use common::{
    OTHER_PROVIDER_ID, PROVIDER_ID, STREAM, TIME_1, TIME_2, assert_default_only, entry, input,
    list, model, run, success, success_with_optional_version,
};
use raktar_core::{
    DEFAULT_MODEL_ID, DecisionState, PROVIDER_CHECK_FAILED_MESSAGE, PROVIDER_DISABLED_MESSAGE,
    PROVIDER_NOT_CONFIGURED_MESSAGE, PROVIDER_NOT_FOUND_MESSAGE, PROVIDER_RECORD_KIND,
    PROVIDER_RECORD_SAVED_EVENT, PROVIDER_SIGN_IN_REQUIRED_MESSAGE, PROVIDER_TIMEOUT_MESSAGE,
    ProviderCheckResult, apply, rebuild, record_provider_check,
};
use raktar_messages::{
    Event, ModelEntry, ProviderRecord, ProviderRecordChanged, ProviderStatus, ReadModelChange,
    SignInStatus, ToValue, to_text,
};

fn sign_in_result(methods: &[&str]) -> ProviderCheckResult {
    ProviderCheckResult::SignInRequired {
        methods: methods.iter().map(|method| method.to_string()).collect(),
    }
}

fn expected_sign_in_models() -> Vec<ModelEntry> {
    vec![
        entry(DEFAULT_MODEL_ID, DEFAULT_MODEL_ID, true),
        entry("a", "Alpha", true),
        entry("b", "Beta", false),
    ]
}

fn assert_sign_in_record(record: &ProviderRecord, message: &str, expected_models: &[ModelEntry]) {
    assert_eq!(record.status, ProviderStatus::Warning);
    assert!(record.found);
    assert_eq!(record.version.as_deref(), Some("1.0.0"));
    assert_eq!(record.sign_in_status, SignInStatus::Unauthenticated);
    assert_eq!(record.message.as_deref(), Some(message));
    assert_eq!(record.checked_at, TIME_2);
    assert_eq!(record.models.as_slice(), expected_models);
}

fn rebuild_sequence() -> [(&'static str, ProviderCheckResult, &'static str); 5] {
    [
        (
            PROVIDER_ID,
            success(
                "1.0.0",
                Some(list(
                    vec![model("a", "Alpha"), model("b", "Beta")],
                    Some("a"),
                )),
            ),
            TIME_1,
        ),
        (PROVIDER_ID, ProviderCheckResult::CheckFailed, TIME_2),
        (
            PROVIDER_ID,
            ProviderCheckResult::SignInRequired {
                methods: vec!["browser".to_string()],
            },
            TIME_2,
        ),
        (
            OTHER_PROVIDER_ID,
            success("3.0.0", Some(list(vec![model("z", "Zed")], Some("z")))),
            TIME_2,
        ),
        (PROVIDER_ID, ProviderCheckResult::Timeout, TIME_2),
    ]
}

fn assert_rebuilt_records(rebuilt: &DecisionState) {
    let record = rebuilt
        .provider_record(PROVIDER_ID)
        .expect("provider record");
    assert_eq!(
        record.models,
        vec![
            entry(DEFAULT_MODEL_ID, DEFAULT_MODEL_ID, true),
            entry("a", "Alpha", true),
            entry("b", "Beta", false),
        ]
    );
    let other = rebuilt
        .provider_record(OTHER_PROVIDER_ID)
        .expect("other provider");
    assert_eq!(other.version.as_deref(), Some("3.0.0"));
}

#[test]
fn a1_b7_e1_not_configured_record_and_default_entry() {
    let state = DecisionState::default();
    let command = input(PROVIDER_ID, ProviderCheckResult::NotConfigured, TIME_1, 1);
    let decision = record_provider_check(&state, &command).expect("record not configured");
    let record = &decision.record;
    assert_eq!(record.status, ProviderStatus::Warning);
    assert!(!record.found);
    assert_eq!(record.version, None);
    assert_eq!(record.sign_in_status, SignInStatus::Unknown);
    assert_eq!(
        record.message.as_deref(),
        Some(PROVIDER_NOT_CONFIGURED_MESSAGE)
    );
    assert_eq!(record.checked_at, TIME_1);
    assert_default_only(&record.models);
    let event = &decision.event;
    assert_eq!(event.event_type, PROVIDER_RECORD_SAVED_EVENT);
    assert_eq!(event.stream_position, 1);
    assert_eq!(event.event_id, "evt-1");
    assert_eq!(event.command_id.as_deref(), Some("cmd-1"));
    assert_eq!(event.stream, STREAM);
    assert_eq!(event.occurred_at, TIME_1);
    assert_eq!(event.run_id, None);
    assert_eq!(event.turn_step_id, None);
    let payload = ProviderRecordChanged {
        provider_id: PROVIDER_ID.to_string(),
        record: record.clone(),
    };
    assert_eq!(event.payload, payload.to_value());
    assert_eq!(
        decision.read_model_change,
        ReadModelChange::Put {
            kind: PROVIDER_RECORD_KIND.to_string(),
            key: PROVIDER_ID.to_string(),
            record_text: to_text(record).expect("encode record"),
            thread_id: None,
            place: None,
        }
    );
    let next = apply(state, event).expect("apply event");
    assert_eq!(next.provider_record(PROVIDER_ID), Some(record));
    assert_eq!(next.environment_stream_position(), 1);
}

#[test]
fn a3_b9_disabled_record_keeps_version_and_default_entry() {
    let models = Some(list(
        vec![model("a", "Alpha"), model("b", "Beta")],
        Some("a"),
    ));
    let (state, _) = run(
        DecisionState::default(),
        success("1.2.3", models),
        TIME_1,
        1,
    );
    let (state, decision) = run(state, ProviderCheckResult::Disabled, TIME_2, 2);
    let record = &decision.record;
    assert_eq!(record.status, ProviderStatus::Disabled);
    assert!(!record.found);
    assert_eq!(record.version.as_deref(), Some("1.2.3"));
    assert_eq!(record.sign_in_status, SignInStatus::Unknown);
    assert_eq!(record.message.as_deref(), Some(PROVIDER_DISABLED_MESSAGE));
    assert_eq!(record.checked_at, TIME_2);
    assert_default_only(&record.models);
    assert_eq!(state.provider_record(PROVIDER_ID), Some(record));
    assert_eq!(decision.event.stream_position, 2);
}

#[test]
fn a2_b8_e2_not_found_record_has_error_status_and_path_message() {
    let (_, decision) = run(
        DecisionState::default(),
        ProviderCheckResult::NotFound,
        TIME_1,
        1,
    );
    let record = &decision.record;
    assert_eq!(record.status, ProviderStatus::Error);
    assert!(!record.found);
    assert_eq!(record.version, None);
    assert_eq!(record.sign_in_status, SignInStatus::Unknown);
    assert_eq!(record.message.as_deref(), Some(PROVIDER_NOT_FOUND_MESSAGE));
    assert_eq!(record.checked_at, TIME_1);
    assert_default_only(&record.models);
}

#[test]
fn a6_b18_b19_check_success_sets_ready_version_and_unknown_sign_in() {
    let models = list(vec![model("a", "Alpha"), model("b", "Beta")], Some("b"));
    let (state, decision) = run(
        DecisionState::default(),
        success("2.0.0", Some(models)),
        TIME_1,
        1,
    );
    let record = &decision.record;
    assert_eq!(record.status, ProviderStatus::Ready);
    assert!(record.found);
    assert_eq!(record.version.as_deref(), Some("2.0.0"));
    assert_eq!(record.sign_in_status, SignInStatus::Unknown);
    assert_eq!(record.message, None);
    assert_eq!(record.checked_at, TIME_1);
    assert_eq!(
        record.models,
        vec![entry("a", "Alpha", false), entry("b", "Beta", true)]
    );
    assert_eq!(state.provider_record(PROVIDER_ID), Some(record));
}

#[test]
fn b18_check_success_without_version_keeps_the_earlier_version() {
    let models = Some(list(
        vec![model("a", "Alpha"), model("b", "Beta")],
        Some("a"),
    ));
    let (state, _) = run(
        DecisionState::default(),
        success("1.4.0", models.clone()),
        TIME_1,
        1,
    );
    let (state, decision) = run(
        state,
        success_with_optional_version(None, models),
        TIME_2,
        2,
    );
    assert_eq!(decision.record.status, ProviderStatus::Ready);
    assert_eq!(decision.record.version.as_deref(), Some("1.4.0"));
    assert_eq!(state.provider_record(PROVIDER_ID), Some(&decision.record));
    let (_, first) = run(
        DecisionState::default(),
        success_with_optional_version(None, None),
        TIME_1,
        1,
    );
    assert_eq!(first.record.version, None);
}

#[test]
fn state_checking_has_warning_not_found_and_unknown_sign_in() {
    let (_, decision) = run(
        DecisionState::default(),
        ProviderCheckResult::Checking,
        TIME_1,
        1,
    );
    assert_eq!(decision.record.status, ProviderStatus::Warning);
    assert!(!decision.record.found);
    assert_eq!(decision.record.sign_in_status, SignInStatus::Unknown);
    assert_eq!(decision.record.checked_at, TIME_1);
    assert_default_only(&decision.record.models);
}

#[test]
fn a6_b22_e3_broken_detection_and_test_session_failures() {
    let models = Some(list(
        vec![model("a", "Alpha"), model("b", "Beta")],
        Some("a"),
    ));
    let (state, _) = run(
        DecisionState::default(),
        success("1.0.0", models),
        TIME_1,
        1,
    );
    let (state, failed) = run(state, ProviderCheckResult::CheckFailed, TIME_2, 2);
    let record = &failed.record;
    assert_eq!(record.status, ProviderStatus::Warning);
    assert!(record.found);
    assert_eq!(record.version.as_deref(), Some("1.0.0"));
    assert_eq!(record.sign_in_status, SignInStatus::Unknown);
    assert_eq!(
        record.message.as_deref(),
        Some(PROVIDER_CHECK_FAILED_MESSAGE)
    );
    assert_eq!(
        record.models,
        vec![entry("a", "Alpha", true), entry("b", "Beta", false)]
    );
    let detection = ProviderCheckResult::DetectionError {
        message: "permission denied".to_string(),
    };
    let (state, detection) = run(state, detection, TIME_2, 3);
    let record = &detection.record;
    assert_eq!(record.status, ProviderStatus::Error);
    assert!(!record.found);
    assert_eq!(record.version.as_deref(), Some("1.0.0"));
    assert_eq!(record.sign_in_status, SignInStatus::Unknown);
    assert_eq!(record.message.as_deref(), Some("permission denied"));
    assert_default_only(&record.models);
    assert_eq!(state.provider_record(PROVIDER_ID), Some(record));
}

#[test]
fn a6_e5_timeout_record_mentions_retry_and_keeps_models() {
    let models = Some(list(
        vec![model("a", "Alpha"), model("b", "Beta")],
        Some("a"),
    ));
    let (state, _) = run(
        DecisionState::default(),
        success("1.0.0", models),
        TIME_1,
        1,
    );
    let (state, decision) = run(state, ProviderCheckResult::Timeout, TIME_2, 2);
    let record = &decision.record;
    assert_eq!(record.status, ProviderStatus::Warning);
    assert!(record.found);
    assert_eq!(record.version.as_deref(), Some("1.0.0"));
    assert_eq!(record.sign_in_status, SignInStatus::Unknown);
    assert_eq!(record.message.as_deref(), Some(PROVIDER_TIMEOUT_MESSAGE));
    assert_eq!(
        record.models,
        vec![entry("a", "Alpha", true), entry("b", "Beta", false)]
    );
    assert_eq!(state.provider_record(PROVIDER_ID), Some(record));
}

#[test]
fn a7_b20_e4_sign_in_failure_names_method_and_keeps_models_beside_default() {
    let models = Some(list(
        vec![model("a", "Alpha"), model("b", "Beta")],
        Some("a"),
    ));
    let (state, _) = run(
        DecisionState::default(),
        success("1.0.0", models),
        TIME_1,
        1,
    );
    let (state, decision) = run(state, sign_in_result(&["browser", "device"]), TIME_2, 2);
    let expected_models = expected_sign_in_models();
    assert_sign_in_record(
        &decision.record,
        "Sign-in is required with browser.",
        &expected_models,
    );
    let no_method = sign_in_result(&[]);
    let (_state, no_method) = run(state, no_method, TIME_2, 3);
    assert_eq!(
        no_method.record.message.as_deref(),
        Some(PROVIDER_SIGN_IN_REQUIRED_MESSAGE)
    );
    assert_eq!(no_method.record.models, expected_models);
    let (state, first) = run(DecisionState::default(), sign_in_result(&[]), TIME_1, 1);
    assert_default_only(&first.record.models);
    assert_eq!(state.provider_record(PROVIDER_ID), Some(&first.record));
}

#[test]
fn a7_b21_other_failure_keeps_only_accepted_list() {
    let accepted = Some(list(
        vec![model("a", "Alpha"), model("b", "Beta")],
        Some("b"),
    ));
    let (state, _) = run(
        DecisionState::default(),
        success("1.0.0", accepted),
        TIME_1,
        1,
    );
    let (state, failed) = run(state, ProviderCheckResult::CheckFailed, TIME_2, 2);
    assert_eq!(failed.record.status, ProviderStatus::Warning);
    assert!(failed.record.found);
    assert_eq!(failed.record.sign_in_status, SignInStatus::Unknown);
    assert_eq!(
        failed.record.message.as_deref(),
        Some(PROVIDER_CHECK_FAILED_MESSAGE)
    );
    assert_eq!(
        failed.record.models,
        vec![entry("a", "Alpha", false), entry("b", "Beta", true)]
    );
    let single = Some(list(vec![model("solo", "Solo")], Some("solo")));
    let (single_state, _) = run(
        DecisionState::default(),
        success("1.0.0", single),
        TIME_1,
        1,
    );
    let (single_state, failed_single) =
        run(single_state, ProviderCheckResult::CheckFailed, TIME_2, 2);
    assert_default_only(&failed_single.record.models);
    let (empty_state, failed_empty) = run(
        DecisionState::default(),
        ProviderCheckResult::CheckFailed,
        TIME_1,
        1,
    );
    assert_default_only(&failed_empty.record.models);
    assert_eq!(state.provider_record(PROVIDER_ID), Some(&failed.record));
    assert_eq!(
        single_state.provider_record(PROVIDER_ID),
        Some(&failed_single.record)
    );
    assert_eq!(
        empty_state.provider_record(PROVIDER_ID),
        Some(&failed_empty.record)
    );
}

#[test]
fn a13_b36_e8_rebuild_from_event_text_equals_incremental_state() {
    let mut incremental = DecisionState::default();
    let mut event_texts = Vec::new();
    for (index, (provider, result, time)) in rebuild_sequence().into_iter().enumerate() {
        let seq = u32::try_from(index + 1).expect("sequence");
        let command = input(provider, result, time, seq);
        let decision = record_provider_check(&incremental, &command).expect("record check");
        incremental = apply(incremental, &decision.event).expect("apply event");
        event_texts.push(to_text(&decision.event).expect("encode event"));
    }
    let rebuilt = rebuild(&event_texts).expect("rebuild state");
    assert_eq!(rebuilt, incremental);
    assert_eq!(rebuilt.environment_stream_position(), 5);
    assert_rebuilt_records(&rebuilt);
    assert_eq!(
        incremental.provider_record(PROVIDER_ID),
        rebuilt.provider_record(PROVIDER_ID)
    );
}

fn stored_record_event(position: u64, provider_id: &str, record: ProviderRecord) -> String {
    let payload = ProviderRecordChanged {
        provider_id: provider_id.to_string(),
        record,
    };
    let event = Event {
        event_sequence: 0,
        event_id: format!("evt-{position}"),
        command_id: Some(format!("cmd-{position}")),
        stream: STREAM.to_string(),
        stream_position: position,
        event_type: PROVIDER_RECORD_SAVED_EVENT.to_string(),
        occurred_at: TIME_1.to_string(),
        run_id: None,
        turn_step_id: None,
        payload: payload.to_value(),
    };
    to_text(&event).expect("encode event")
}

fn good_record() -> ProviderRecord {
    ProviderRecord {
        status: ProviderStatus::Ready,
        found: true,
        version: Some("1.0.0".to_string()),
        sign_in_status: SignInStatus::Unknown,
        message: None,
        checked_at: TIME_1.to_string(),
        models: vec![entry(DEFAULT_MODEL_ID, DEFAULT_MODEL_ID, true)],
        permission_modes: Vec::new(),
    }
}

fn bad_record() -> ProviderRecord {
    ProviderRecord {
        models: Vec::new(),
        ..good_record()
    }
}

#[test]
fn b174_e8_provider_setting_key_counts_the_last_event_per_provider() {
    let bad_old_a = stored_record_event(1, PROVIDER_ID, bad_record());
    let good_b = stored_record_event(2, OTHER_PROVIDER_ID, good_record());
    let ignored = rebuild(&[bad_old_a.clone(), good_b.clone()]).expect("rebuild");
    assert!(!ignored.settings_file_rejected());
    assert!(ignored.provider_record(PROVIDER_ID).is_none());
    assert!(ignored.provider_record(OTHER_PROVIDER_ID).is_some());
    assert_eq!(ignored.environment_stream_position(), 2);
    let good_a = stored_record_event(3, PROVIDER_ID, good_record());
    let valid = rebuild(&[bad_old_a, good_b, good_a]).expect("rebuild");
    assert!(!valid.settings_file_rejected());
    assert!(valid.provider_record(PROVIDER_ID).is_some());
    assert!(valid.provider_record(OTHER_PROVIDER_ID).is_some());
    assert_eq!(valid.environment_stream_position(), 3);
}

fn provider_results() -> Vec<ProviderCheckResult> {
    vec![
        ProviderCheckResult::Checking,
        ProviderCheckResult::Disabled,
        ProviderCheckResult::NotConfigured,
        ProviderCheckResult::NotFound,
        ProviderCheckResult::DetectionError {
            message: "failed".to_string(),
        },
        ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
        ProviderCheckResult::SignInRequired {
            methods: vec!["browser".to_string()],
        },
        ProviderCheckResult::CheckFailed,
        ProviderCheckResult::Timeout,
    ]
}

#[test]
fn b52_b196_local_agent_record_lists_supported_permission_modes_in_order() {
    let expected = vec![
        raktar_core::PERMISSION_MODE_ASK_FIRST.to_string(),
        raktar_core::PERMISSION_MODE_ACCEPT_EDITS.to_string(),
        raktar_core::PERMISSION_MODE_UNRESTRICTED.to_string(),
    ];
    for (index, result) in provider_results().into_iter().enumerate() {
        let seq = u32::try_from(index + 1).expect("seq");
        let command = input(PROVIDER_ID, result, TIME_1, seq);
        let decision =
            record_provider_check(&DecisionState::default(), &command).expect("record check");
        assert_eq!(decision.record.permission_modes, expected, "case {index}");
    }
}

#[test]
fn b52_b196_other_provider_record_lists_no_permission_modes() {
    for (index, result) in provider_results().into_iter().enumerate() {
        let seq = u32::try_from(index + 1).expect("seq");
        let command = input(OTHER_PROVIDER_ID, result, TIME_1, seq);
        let decision =
            record_provider_check(&DecisionState::default(), &command).expect("record check");
        assert!(decision.record.permission_modes.is_empty(), "case {index}");
    }
}
