use raktar_core::binding_rules::{BindingRule, SaveBindingRule};
use raktar_core::{
    Command, CoreError, DISPLAY_NAME_KEY, DISPLAY_NAME_LIMIT, DISPLAY_NAME_SET_EVENT,
    DecisionState, ENVIRONMENT_SETTING_KIND, Reply, ResetServerSettings, SETTING_EVENT_PREFIX,
    SETTINGS_FILE_RESET_EVENT, SaveServerSettings, SettingsFileRejected, apply, cut_utf16, decide,
    rebuild, reject_settings_file, settings_file_guard, trim_white_space, utf16_length,
};
use raktar_messages::{Event, ReadModelChange, VALUE_VERSION, Value, to_text, write};

fn save_server_settings(command_id: &str, event_id: &str, display_name: &str) -> Command {
    Command::SaveServerSettings(SaveServerSettings {
        command_id: command_id.to_string(),
        event_id: event_id.to_string(),
        stream: "environment:env-1".to_string(),
        occurred_at: "2026-12-21T16:00:00Z".to_string(),
        display_name: Some(display_name.to_string()),
    })
}

fn save_without_display_name(command_id: &str, event_id: &str) -> Command {
    Command::SaveServerSettings(SaveServerSettings {
        command_id: command_id.to_string(),
        event_id: event_id.to_string(),
        stream: "environment:env-1".to_string(),
        occurred_at: "2026-12-21T16:00:00Z".to_string(),
        display_name: None,
    })
}

fn save_new_thread_binding(command_id: &str, event_id: &str, chord: &str) -> Command {
    Command::SaveBindingRule(SaveBindingRule {
        command_id: command_id.to_string(),
        event_id: event_id.to_string(),
        stream: "environment:env-1".to_string(),
        occurred_at: "2026-12-21T16:00:00Z".to_string(),
        binding: BindingRule {
            action: "new_thread".to_string(),
            chord: chord.to_string(),
            condition: Some("terminal_not_focused".to_string()),
        },
        replaced_binding: None,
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
    let decision = decide(
        &state,
        &save_server_settings("cmd-1", "evt-1", "  Work Desk  "),
    )
    .expect("accept valid display name");

    assert_eq!(
        decision.reply,
        Reply::ServerSettingsSaved {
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
            thread_id: None,
            place: None,
        }
    );
}

#[test]
fn a21_empty_and_space_only_names_are_accepted_as_empty() {
    for input in ["", "  \t\n"] {
        let state = DecisionState::default();
        let decision =
            decide(&state, &save_server_settings("cmd-1", "evt-1", input)).expect("empty allowed");
        assert_eq!(
            decision.reply,
            Reply::ServerSettingsSaved {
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
                thread_id: None,
                place: None,
            }
        );
    }
}

#[test]
fn a21_display_name_limit_counts_utf16_code_units() {
    let state = DecisionState::default();
    let over = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    let error = decide(&state, &save_server_settings("cmd-1", "evt-1", &over))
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
        decide(&state, &save_server_settings("cmd-1", "evt-1", &padded)).expect("code unit limit");
    assert_eq!(
        decision.reply,
        Reply::ServerSettingsSaved {
            display_name: at_limit.clone(),
        }
    );

    let astral = "\u{1F600}";
    assert_eq!(astral.encode_utf16().count(), 2);
    let astral_at_limit = astral.repeat(DISPLAY_NAME_LIMIT / 2);
    let decision = decide(
        &state,
        &save_server_settings("cmd-1", "evt-1", &astral_at_limit),
    )
    .expect("astral characters count as two units");
    assert_eq!(
        decision.reply,
        Reply::ServerSettingsSaved {
            display_name: astral_at_limit.clone(),
        }
    );
    let astral_over = format!("{astral_at_limit}a");
    let error = decide(
        &state,
        &save_server_settings("cmd-1", "evt-1", &astral_over),
    )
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
        &save_server_settings("cmd-1", "evt-1", "Work Desk"),
    )
    .expect("first command");
    incremental = apply(incremental, &first.events[0]).expect("apply first event");
    event_texts.push(to_text(&first.events[0]).expect("encode first event"));

    let second = decide(
        &incremental,
        &save_server_settings("cmd-2", "evt-2", "Home Desk"),
    )
    .expect("second command");
    assert_eq!(second.events[0].stream_position, 2);
    incremental = apply(incremental, &second.events[0]).expect("apply second event");
    event_texts.push(to_text(&second.events[0]).expect("encode second event"));

    let third = decide(
        &incremental,
        &save_server_settings("cmd-3", "evt-3", "Studio Desk"),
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
fn display_name_then_binding_share_one_stream_position_across_rebuild() {
    let state = DecisionState::default();
    let display = decide(&state, &save_server_settings("cmd-1", "evt-1", "Work Desk"))
        .expect("save display name");
    assert_eq!(display.events[0].stream_position, 1);
    let state = apply(state, &display.events[0]).expect("apply display event");
    let binding = decide(
        &state,
        &save_new_thread_binding("cmd-2", "evt-2", "primary+k"),
    )
    .expect("save binding rule");
    assert_eq!(binding.events[0].stream_position, 2);
    let Reply::BindingRuleSaved { effective, .. } = &binding.reply else {
        panic!("binding save reply expected");
    };
    assert!(effective.iter().any(|rule| rule.chord == "primary+k"));
    let state = apply(state, &binding.events[0]).expect("apply binding event");
    assert_eq!(state.environment_stream_position(), 2);
    assert_eq!(state.display_name(), Some("Work Desk"));
    assert_eq!(state.saved_binding_rules().len(), 3);
    let event_texts = vec![
        to_text(&display.events[0]).expect("display event text"),
        to_text(&binding.events[0]).expect("binding event text"),
    ];
    let rebuilt = rebuild(&event_texts).expect("rebuild environment state");
    assert_eq!(rebuilt, state);
    assert_eq!(rebuilt.environment_stream_position(), 2);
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

#[test]
fn b42_display_name_trim_set_keeps_u0085_and_removes_ufeff() {
    let trimmed = [
        '\u{0009}', '\u{000A}', '\u{000B}', '\u{000C}', '\u{000D}', '\u{0020}', '\u{00A0}',
        '\u{1680}', '\u{2000}', '\u{200A}', '\u{2028}', '\u{2029}', '\u{202F}', '\u{205F}',
        '\u{3000}', '\u{FEFF}',
    ];
    for character in trimmed {
        let input = format!("{character}Desk{character}");
        assert_eq!(trim_white_space(&input), "Desk", "character {character:?}");
        let state = DecisionState::default();
        let decision = decide(&state, &save_server_settings("cmd-1", "evt-1", &input))
            .expect("accept trimmed display name");
        assert_eq!(
            decision.reply,
            Reply::ServerSettingsSaved {
                display_name: "Desk".to_string(),
            },
            "character {character:?}"
        );
    }

    let kept = "\u{0085}Desk\u{0085}";
    assert_eq!(trim_white_space(kept), kept);
    let state = DecisionState::default();
    let decision = decide(&state, &save_server_settings("cmd-1", "evt-1", kept))
        .expect("keep u0085 at both ends");
    assert_eq!(
        decision.reply,
        Reply::ServerSettingsSaved {
            display_name: kept.to_string(),
        }
    );
}

#[test]
fn utf16_length_counts_a_character_outside_the_basic_plane_as_two() {
    let astral = "\u{1F600}";
    assert_eq!(astral.encode_utf16().count(), 2);
    assert_eq!(utf16_length(astral), 2);
    assert_eq!(utf16_length("Desk"), 4);
    assert_eq!(utf16_length("\u{0085}"), 1);
}

#[test]
fn cut_utf16_keeps_a_prefix_that_fits() {
    assert_eq!(cut_utf16("Desk", 0), "");
    assert_eq!(cut_utf16("Desk", 2), "De");
    assert_eq!(cut_utf16("Desk", 4), "Desk");
    assert_eq!(cut_utf16("Desk", 10), "Desk");
    assert_eq!(cut_utf16("", 4), "");
    let astral = "\u{1F600}";
    let pair = format!("{astral}{astral}");
    assert_eq!(cut_utf16(&pair, 4), pair);
    assert_eq!(cut_utf16(&pair, 3), astral);
}

#[test]
fn cut_utf16_drops_a_whole_character_when_the_cut_falls_inside_its_pair() {
    let astral = "\u{1F600}";
    let with_leading = format!("a{astral}b");
    assert_eq!(cut_utf16(&with_leading, 2), "a");
    assert_eq!(cut_utf16(&with_leading, 3), format!("a{astral}"));
    let pair = format!("{astral}{astral}");
    assert_eq!(cut_utf16(&pair, 1), "");
    assert_eq!(cut_utf16(&pair, 3), astral);
    assert_eq!(cut_utf16(&format!("a{astral}"), 2), "a");
}

#[test]
fn a22_server_settings_save_omitting_display_name_keeps_saved_value() {
    let state = DecisionState::default();
    let omitted_default =
        decide(&state, &save_without_display_name("cmd-0", "evt-0")).expect("default save");
    assert_eq!(
        omitted_default.reply,
        Reply::ServerSettingsSaved {
            display_name: String::new(),
        }
    );
    assert!(omitted_default.events.is_empty());
    assert!(omitted_default.read_model_changes.is_empty());

    let saved = decide(&state, &save_server_settings("cmd-1", "evt-1", "Work Desk"))
        .expect("save display name");
    let state = apply(state, &saved.events[0]).expect("apply display name");
    let omitted = decide(&state, &save_without_display_name("cmd-2", "evt-2"))
        .expect("omitted setting keeps saved value");
    assert_eq!(
        omitted.reply,
        Reply::ServerSettingsSaved {
            display_name: "Work Desk".to_string(),
        }
    );
    assert!(omitted.events.is_empty());
    assert!(omitted.read_model_changes.is_empty());
}

fn rejected_state_with_saved_name() -> DecisionState {
    let state = DecisionState::default();
    assert_eq!(settings_file_guard(&state), Ok(()));
    let saved = decide(&state, &save_server_settings("cmd-1", "evt-1", "Work Desk"))
        .expect("save display name");
    let state = apply(state, &saved.events[0]).expect("apply display name");
    reject_settings_file(state)
}

#[test]
fn a45_reject_settings_file_resets_defaults_and_guard_rejects_saves() {
    let state = rejected_state_with_saved_name();
    assert!(state.settings_file_rejected());
    assert_eq!(state.display_name(), None);
    assert_eq!(settings_file_guard(&state), Err(SettingsFileRejected));
    let over_limit = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    for command in [
        save_server_settings("cmd-2", "evt-2", "Other Desk"),
        save_server_settings("cmd-3", "evt-3", &over_limit),
        save_without_display_name("cmd-4", "evt-4"),
    ] {
        assert!(matches!(
            decide(&state, &command),
            Err(CoreError::SettingsFileRejected(SettingsFileRejected))
        ));
    }
}

#[test]
fn a45_rejected_settings_file_still_allows_keyboard_binding_saves() {
    let state = rejected_state_with_saved_name();
    let decision = decide(
        &state,
        &save_new_thread_binding("cmd-k", "evt-k", "primary+m"),
    )
    .expect("keyboard binding save is not a settings file save");
    assert_eq!(decision.events.len(), 1);
    let next = apply(state, &decision.events[0]).expect("apply keyboard binding");
    assert!(next.settings_file_rejected());
}

fn display_name_event_text(name: &str, stream_position: u64) -> String {
    let event = Event {
        event_sequence: 0,
        event_id: format!("evt-{stream_position}"),
        command_id: Some(format!("cmd-{stream_position}")),
        stream: "environment:env-1".to_string(),
        stream_position,
        event_type: DISPLAY_NAME_SET_EVENT.to_string(),
        occurred_at: "2026-12-21T16:00:00Z".to_string(),
        run_id: None,
        turn_step_id: None,
        payload: display_name_payload(name),
    };
    to_text(&event).expect("encode display name event")
}

fn binding_event_text(chord: &str, stream_position: u64) -> String {
    let decision = decide(
        &DecisionState::default(),
        &save_new_thread_binding("cmd-binding", "evt-binding", chord),
    )
    .expect("save binding decision");
    let mut event = decision.events[0].clone();
    event.stream_position = stream_position;
    to_text(&event).expect("encode binding event")
}

fn raw_event_text(event_type: &str, stream_position: u64) -> String {
    let event = Event {
        event_sequence: 0,
        event_id: "evt-unknown".to_string(),
        command_id: None,
        stream: "environment:env-1".to_string(),
        stream_position,
        event_type: event_type.to_string(),
        occurred_at: "2026-12-21T16:00:00Z".to_string(),
        run_id: None,
        turn_step_id: None,
        payload: Value::Record(Vec::new()),
    };
    to_text(&event).expect("encode raw event")
}

#[test]
fn a47_b160_b166_b174_rebuild_rejects_bad_last_display_name_event_and_replays_later_events() {
    let over_limit = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    let texts = vec![
        display_name_event_text(&over_limit, 1),
        binding_event_text("primary+k", 2),
    ];
    let state = rebuild(&texts).expect("replay continues after settings failure");
    assert!(state.settings_file_rejected());
    assert_eq!(state.display_name(), None);
    assert_eq!(state.environment_stream_position(), 2);
    assert!(
        state
            .saved_binding_rules()
            .iter()
            .any(|rule| rule.chord == "primary+k")
    );
}

#[test]
fn a47_b174_rebuild_uses_last_display_name_event_when_late_value_is_good() {
    let over_limit = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    let texts = vec![
        display_name_event_text(&over_limit, 1),
        display_name_event_text("Work Desk", 2),
    ];
    let state = rebuild(&texts).expect("replay uses the last display name value");
    assert!(!state.settings_file_rejected());
    assert_eq!(state.display_name(), Some("Work Desk"));
    assert_eq!(state.environment_stream_position(), 2);
}

#[test]
fn a47_b160_b166_b174_rebuild_rejects_file_when_last_display_name_event_is_bad() {
    let over_limit = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    let texts = vec![
        display_name_event_text("Work Desk", 1),
        display_name_event_text(&over_limit, 2),
    ];
    let state = rebuild(&texts).expect("replay judges the last display name value");
    assert!(state.settings_file_rejected());
    assert_eq!(state.display_name(), None);
    assert_eq!(state.environment_stream_position(), 2);
}

#[test]
fn a47_b171_b172_b173_rebuild_ignores_unknown_setting_event_and_keeps_value() {
    let unknown_type = format!("{SETTING_EVENT_PREFIX}future_value");
    let texts = vec![
        display_name_event_text("Work Desk", 1),
        raw_event_text(&unknown_type, 2),
    ];
    let state = rebuild(&texts).expect("unknown setting event ignored");
    assert!(!state.settings_file_rejected());
    assert_eq!(state.display_name(), Some("Work Desk"));
    assert_eq!(state.environment_stream_position(), 2);
}

#[test]
fn a47_e12_rebuild_still_stops_at_failure_of_other_event_type() {
    let over_limit = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    let texts = vec![
        display_name_event_text(&over_limit, 1),
        raw_event_text("environment.unknown", 2),
    ];
    let error = rebuild(&texts).expect_err("unknown event type stops replay");
    assert_eq!(
        error,
        CoreError::UnknownEventType("environment.unknown".to_string())
    );
}

fn reset_command(command_id: &str, event_id: &str) -> Command {
    Command::ResetServerSettings(ResetServerSettings {
        command_id: command_id.to_string(),
        event_id: event_id.to_string(),
        stream: "environment:env-1".to_string(),
        occurred_at: "2026-12-21T16:00:00Z".to_string(),
    })
}

#[test]
fn a52_b172_b178_b180_rebuild_skips_settings_events_before_last_reset_and_keeps_others() {
    let over_limit = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    assert!(SETTINGS_FILE_RESET_EVENT.starts_with(SETTING_EVENT_PREFIX));
    let unknown_type = format!("{SETTING_EVENT_PREFIX}future_value");
    let before = vec![
        display_name_event_text("Work Desk", 1),
        raw_event_text(&unknown_type, 2),
        display_name_event_text(&over_limit, 3),
        binding_event_text("primary+k", 4),
        raw_event_text(SETTINGS_FILE_RESET_EVENT, 5),
    ];
    let state = rebuild(&before).expect("reset replay skips old settings events");
    assert!(!state.settings_file_rejected());
    assert_eq!(state.display_name(), None);
    assert_eq!(state.environment_stream_position(), 5);
    assert!(
        state
            .saved_binding_rules()
            .iter()
            .any(|rule| rule.chord == "primary+k")
    );

    let mut after = before;
    after.push(display_name_event_text("After Reset", 6));
    let state = rebuild(&after).expect("settings event after reset counts");
    assert!(!state.settings_file_rejected());
    assert_eq!(state.display_name(), Some("After Reset"));
    assert_eq!(state.environment_stream_position(), 6);

    let two_resets = vec![
        display_name_event_text(&over_limit, 1),
        raw_event_text(SETTINGS_FILE_RESET_EVENT, 2),
        display_name_event_text(&over_limit, 3),
        raw_event_text(SETTINGS_FILE_RESET_EVENT, 4),
    ];
    let state = rebuild(&two_resets).expect("last reset wins");
    assert!(!state.settings_file_rejected());
    assert_eq!(state.display_name(), None);
    assert_eq!(state.environment_stream_position(), 4);
}

#[test]
fn a50_b177_b181_reset_command_needs_rejected_file_and_restores_defaults_at_once() {
    let command = reset_command("cmd-reset", "evt-reset");
    assert_eq!(
        decide(&DecisionState::default(), &command),
        Err(CoreError::SettingsFileNotRejected)
    );
    let state = rejected_state_with_saved_name();
    let position = state.environment_stream_position();
    let decision = decide(&state, &command).expect("reset decision");
    assert_eq!(
        decision.reply,
        Reply::ServerSettingsSaved {
            display_name: String::new(),
        }
    );
    assert_eq!(decision.events.len(), 1);
    let event = &decision.events[0];
    assert_eq!(event.event_type, SETTINGS_FILE_RESET_EVENT);
    assert_eq!(event.stream_position, position + 1);
    assert_eq!(event.payload, Value::Record(Vec::new()));
    let next = apply(state, event).expect("apply reset event");
    assert!(!next.settings_file_rejected());
    assert_eq!(next.display_name(), None);
    assert_eq!(next.environment_stream_position(), event.stream_position);
    let saved = decide(
        &next,
        &save_server_settings("cmd-after", "evt-after", "After Reset"),
    )
    .expect("save works after reset");
    assert_eq!(
        saved.reply,
        Reply::ServerSettingsSaved {
            display_name: "After Reset".to_string(),
        }
    );
}
