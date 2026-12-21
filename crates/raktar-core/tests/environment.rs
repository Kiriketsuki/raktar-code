use raktar_core::{
    Command, CoreError, DISPLAY_NAME_KEY, DISPLAY_NAME_LIMIT, DISPLAY_NAME_SET_EVENT,
    DecisionState, ENVIRONMENT_SETTING_KIND, Reply, SetDisplayName, apply, decide, rebuild,
};
use raktar_messages::{Event, ReadModelChange, VALUE_VERSION, Value, to_text, write};

fn set_display_name(command_id: &str, event_id: &str, display_name: &str) -> Command {
    Command::SetDisplayName(SetDisplayName {
        command_id: command_id.to_string(),
        event_id: event_id.to_string(),
        stream: "environment:env-1".to_string(),
        occurred_at: "2026-12-21T16:00:00Z".to_string(),
        display_name: display_name.to_string(),
    })
}

fn display_name_payload(display_name: &str) -> Value {
    Value::Record(vec![(
        "display_name".to_string(),
        Value::Text(display_name.to_string()),
    )])
}

#[test]
fn a21_set_display_name_trims_spaces_and_stores_trimmed_value() {
    let state = DecisionState::default();
    let decision = decide(&state, &set_display_name("cmd-1", "evt-1", "  Work Desk  "))
        .expect("accept valid display name");

    assert_eq!(
        decision.reply,
        Reply::DisplayNameSet {
            display_name: "Work Desk".to_string(),
        }
    );
    assert_eq!(decision.events.len(), 1);
    assert_eq!(decision.read_model_changes.len(), 1);
    let event = &decision.events[0];
    assert_eq!(event.event_sequence, 0);
    assert_eq!(event.event_id, "evt-1");
    assert_eq!(event.command_id.as_deref(), Some("cmd-1"));
    assert_eq!(event.stream, "environment:env-1");
    assert_eq!(event.stream_position, 1);
    assert_eq!(event.event_type, DISPLAY_NAME_SET_EVENT);
    assert_eq!(event.occurred_at, "2026-12-21T16:00:00Z");
    assert_eq!(event.run_id, None);
    assert_eq!(event.turn_step_id, None);
    assert_eq!(event.payload, display_name_payload("Work Desk"));

    let expected_record = write(&display_name_payload("Work Desk"), VALUE_VERSION)
        .expect("encode display name record");
    assert_eq!(
        decision.read_model_changes[0],
        ReadModelChange::Put {
            kind: ENVIRONMENT_SETTING_KIND.to_string(),
            key: DISPLAY_NAME_KEY.to_string(),
            record_text: expected_record,
        }
    );
}

#[test]
fn a21_empty_and_space_only_names_are_accepted_as_empty() {
    for input in ["", "  \t\n"] {
        let state = DecisionState::default();
        let decision =
            decide(&state, &set_display_name("cmd-1", "evt-1", input)).expect("empty allowed");
        assert_eq!(
            decision.reply,
            Reply::DisplayNameSet {
                display_name: String::new(),
            }
        );
        assert_eq!(decision.events[0].payload, display_name_payload(""));
        let expected_record =
            write(&display_name_payload(""), VALUE_VERSION).expect("encode empty record");
        assert_eq!(
            decision.read_model_changes[0],
            ReadModelChange::Put {
                kind: ENVIRONMENT_SETTING_KIND.to_string(),
                key: DISPLAY_NAME_KEY.to_string(),
                record_text: expected_record,
            }
        );
    }
}

#[test]
fn a21_display_name_limit_counts_utf16_code_units() {
    let state = DecisionState::default();
    let over = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    let error = decide(&state, &set_display_name("cmd-1", "evt-1", &over))
        .expect_err("reject over limit display name");
    assert_eq!(
        error,
        CoreError::DisplayNameTooLong {
            units: DISPLAY_NAME_LIMIT + 1,
            limit: DISPLAY_NAME_LIMIT,
        }
    );

    let at_limit = "a".repeat(DISPLAY_NAME_LIMIT);
    let padded = format!("  {at_limit}  ");
    let decision =
        decide(&state, &set_display_name("cmd-1", "evt-1", &padded)).expect("code unit limit");
    assert_eq!(
        decision.reply,
        Reply::DisplayNameSet {
            display_name: at_limit.clone(),
        }
    );

    let astral = "\u{1F600}";
    assert_eq!(astral.encode_utf16().count(), 2);
    let astral_at_limit = astral.repeat(DISPLAY_NAME_LIMIT / 2);
    let decision = decide(
        &state,
        &set_display_name("cmd-1", "evt-1", &astral_at_limit),
    )
    .expect("astral characters count as two units");
    assert_eq!(
        decision.reply,
        Reply::DisplayNameSet {
            display_name: astral_at_limit.clone(),
        }
    );
    let astral_over = format!("{astral_at_limit}a");
    let error = decide(&state, &set_display_name("cmd-1", "evt-1", &astral_over))
        .expect_err("reject over limit astral display name");
    assert_eq!(
        error,
        CoreError::DisplayNameTooLong {
            units: DISPLAY_NAME_LIMIT + 1,
            limit: DISPLAY_NAME_LIMIT,
        }
    );
}

#[test]
fn rebuild_from_event_text_equals_incremental_apply() {
    let mut incremental = DecisionState::default();
    let mut event_texts = Vec::new();

    let first = decide(
        &incremental,
        &set_display_name("cmd-1", "evt-1", "Work Desk"),
    )
    .expect("first command");
    incremental = apply(incremental, &first.events[0]).expect("apply first event");
    event_texts.push(to_text(&first.events[0]).expect("encode first event"));

    let second = decide(
        &incremental,
        &set_display_name("cmd-2", "evt-2", "Home Desk"),
    )
    .expect("second command");
    assert_eq!(second.events[0].stream_position, 2);
    incremental = apply(incremental, &second.events[0]).expect("apply second event");
    event_texts.push(to_text(&second.events[0]).expect("encode second event"));

    let third = decide(
        &incremental,
        &set_display_name("cmd-3", "evt-3", "Studio Desk"),
    )
    .expect("third command");
    assert_eq!(third.events[0].stream_position, 3);
    incremental = apply(incremental, &third.events[0]).expect("apply third event");
    event_texts.push(to_text(&third.events[0]).expect("encode third event"));

    let rebuilt = rebuild(&event_texts).expect("rebuild state");
    assert_eq!(rebuilt, incremental);
    assert_eq!(rebuilt.display_name(), Some("Studio Desk"));
    assert_eq!(rebuilt.environment_stream_position(), 3);
    assert_eq!(incremental.display_name(), Some("Studio Desk"));
    assert_eq!(incremental.environment_stream_position(), 3);
}

#[test]
fn apply_and_rebuild_return_errors_as_values() {
    let state = DecisionState::default();
    let event = Event {
        event_sequence: 0,
        event_id: "evt-1".to_string(),
        command_id: Some("cmd-1".to_string()),
        stream: "environment:env-1".to_string(),
        stream_position: 1,
        event_type: "environment.unknown".to_string(),
        occurred_at: "2026-12-21T16:00:00Z".to_string(),
        run_id: None,
        turn_step_id: None,
        payload: Value::Record(Vec::new()),
    };
    assert_eq!(
        apply(state.clone(), &event),
        Err(CoreError::UnknownEventType(
            "environment.unknown".to_string()
        ))
    );
    assert_eq!(state, DecisionState::default());

    let error = rebuild(&["not a message".to_string()]).expect_err("bad event text");
    assert!(matches!(error, CoreError::Message(_)));
}
