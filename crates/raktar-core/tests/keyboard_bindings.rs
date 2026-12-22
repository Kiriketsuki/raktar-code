use raktar_core::{
    BindingPlatform, Command, CoreError, DecisionState, KEYBOARD_BINDING_KIND,
    KEYBOARD_BINDING_RESET_EVENT, KEYBOARD_BINDING_SAVED_EVENT, KeyboardBindingRule,
    NEW_THREAD_ACTION, NEW_THREAD_DEFAULT_CONDITION, NEW_THREAD_PRIMARY_CHORD,
    NEW_THREAD_SECONDARY_CHORD, Reply, ResetKeyboardBinding, SaveKeyboardBinding,
    SavedKeyboardBinding, apply, binding_conflicts, decide, decode_saved_keyboard_binding,
    default_new_thread_bindings, rebuild,
};
use raktar_messages::{ReadModelChange, to_text};

const STREAM: &str = "environment:env-1";
const TIME: &str = "2026-12-21T16:00:00Z";

fn rule(action: &str, chord: &str, condition: Option<&str>) -> KeyboardBindingRule {
    KeyboardBindingRule {
        action: action.to_string(),
        chord: chord.to_string(),
        condition: condition.map(str::to_string),
    }
}

fn default_primary() -> KeyboardBindingRule {
    rule(
        NEW_THREAD_ACTION,
        NEW_THREAD_PRIMARY_CHORD,
        Some(NEW_THREAD_DEFAULT_CONDITION),
    )
}

fn default_secondary() -> KeyboardBindingRule {
    rule(
        NEW_THREAD_ACTION,
        NEW_THREAD_SECONDARY_CHORD,
        Some(NEW_THREAD_DEFAULT_CONDITION),
    )
}

fn save_command(
    command_id: &str,
    event_id: &str,
    binding: KeyboardBindingRule,
    replaced_binding: Option<KeyboardBindingRule>,
) -> Command {
    Command::SaveKeyboardBinding(SaveKeyboardBinding {
        command_id: command_id.to_string(),
        event_id: event_id.to_string(),
        stream: STREAM.to_string(),
        occurred_at: TIME.to_string(),
        binding,
        replaced_binding,
    })
}

fn reset_command(
    command_id: &str,
    event_id: &str,
    default_binding: KeyboardBindingRule,
    replaced_binding: KeyboardBindingRule,
) -> Command {
    Command::ResetKeyboardBinding(ResetKeyboardBinding {
        command_id: command_id.to_string(),
        event_id: event_id.to_string(),
        stream: STREAM.to_string(),
        occurred_at: TIME.to_string(),
        default_binding,
        replaced_binding,
    })
}

#[test]
fn b31_default_new_thread_bindings_are_named_constants() {
    assert_eq!(NEW_THREAD_ACTION, "new_thread");
    assert_eq!(NEW_THREAD_PRIMARY_CHORD, "primary+n");
    assert_eq!(NEW_THREAD_SECONDARY_CHORD, "primary+shift+o");
    assert_eq!(NEW_THREAD_DEFAULT_CONDITION, "terminal_not_focused");
    assert_eq!(
        default_new_thread_bindings(),
        vec![default_primary(), default_secondary()]
    );
}

#[test]
fn b33_b34_save_binding_creates_override_and_read_model_record() {
    let state = DecisionState::default();
    let new_binding = rule(
        NEW_THREAD_ACTION,
        "primary+m",
        Some(NEW_THREAD_DEFAULT_CONDITION),
    );
    let decision = decide(
        &state,
        &save_command(
            "cmd-1",
            "evt-1",
            new_binding.clone(),
            Some(default_primary()),
        ),
    )
    .expect("save binding");
    assert_eq!(
        decision.reply,
        Reply::KeyboardBindingSaved {
            binding: new_binding.clone(),
        }
    );
    assert_eq!(decision.events.len(), 1);
    let event = &decision.events[0];
    assert_eq!(event.event_type, KEYBOARD_BINDING_SAVED_EVENT);
    assert_eq!(event.stream_position, 1);
    assert_eq!(event.event_id, "evt-1");
    assert_eq!(event.command_id.as_deref(), Some("cmd-1"));
    assert_eq!(event.stream, STREAM);
    assert_eq!(event.occurred_at, TIME);
    assert_eq!(decision.read_model_changes.len(), 1);
    let ReadModelChange::Put {
        kind,
        key,
        record_text,
    } = &decision.read_model_changes[0]
    else {
        panic!("expected a put row");
    };
    assert_eq!(kind, KEYBOARD_BINDING_KIND);
    assert!(!key.is_empty());
    assert_eq!(
        decode_saved_keyboard_binding(record_text).expect("decode saved row"),
        SavedKeyboardBinding {
            binding: new_binding.clone(),
            replaces: Some(default_primary()),
        }
    );
    let next = apply(state, event).expect("apply save event");
    assert_eq!(
        next.saved_keyboard_bindings(),
        &[SavedKeyboardBinding {
            binding: new_binding,
            replaces: Some(default_primary()),
        }]
    );
    assert_eq!(next.environment_stream_position(), 1);
    assert!(
        next.saved_keyboard_bindings()
            .iter()
            .all(|entry| entry.replaces.as_ref() != Some(&default_secondary()))
    );
}

#[test]
fn b33_b38_replace_updates_saved_binding_and_adds_without_replacement() {
    let state = DecisionState::default();
    let first = rule(
        NEW_THREAD_ACTION,
        "primary+m",
        Some(NEW_THREAD_DEFAULT_CONDITION),
    );
    let first_decision = decide(
        &state,
        &save_command("cmd-1", "evt-1", first.clone(), Some(default_primary())),
    )
    .expect("first save");
    let state = apply(state, &first_decision.events[0]).expect("apply first");
    let replaced = rule(
        NEW_THREAD_ACTION,
        "primary+k",
        Some(NEW_THREAD_DEFAULT_CONDITION),
    );
    let second_decision = decide(
        &state,
        &save_command("cmd-2", "evt-2", replaced.clone(), Some(first)),
    )
    .expect("replace save");
    assert_eq!(second_decision.events[0].stream_position, 2);
    let state = apply(state, &second_decision.events[0]).expect("apply replace");
    assert_eq!(
        state.saved_keyboard_bindings(),
        &[SavedKeyboardBinding {
            binding: replaced,
            replaces: Some(default_primary()),
        }]
    );

    let added = rule("other_action", "primary+j", None);
    let add_decision =
        decide(&state, &save_command("cmd-3", "evt-3", added.clone(), None)).expect("add save");
    let ReadModelChange::Put { record_text, .. } = &add_decision.read_model_changes[0] else {
        panic!("expected a put row");
    };
    assert_eq!(
        decode_saved_keyboard_binding(record_text).expect("decode added row"),
        SavedKeyboardBinding {
            binding: added.clone(),
            replaces: None,
        }
    );
    let state = apply(state, &add_decision.events[0]).expect("apply add");
    assert_eq!(state.saved_keyboard_bindings().len(), 2);
    assert_eq!(
        state.saved_keyboard_bindings()[0].replaces,
        Some(default_primary())
    );
    assert_eq!(state.saved_keyboard_bindings()[1].binding, added);
}

#[test]
fn b36_reset_restores_default_by_removing_the_override() {
    let state = DecisionState::default();
    let saved = rule(
        NEW_THREAD_ACTION,
        "primary+m",
        Some(NEW_THREAD_DEFAULT_CONDITION),
    );
    let save_decision = decide(
        &state,
        &save_command("cmd-1", "evt-1", saved.clone(), Some(default_primary())),
    )
    .expect("save");
    let state = apply(state, &save_decision.events[0]).expect("apply save");
    let decision = decide(
        &state,
        &reset_command("cmd-2", "evt-2", default_primary(), saved),
    )
    .expect("reset binding");
    assert_eq!(
        decision.reply,
        Reply::KeyboardBindingReset {
            binding: default_primary(),
        }
    );
    assert_eq!(decision.events[0].event_type, KEYBOARD_BINDING_RESET_EVENT);
    assert_eq!(decision.events[0].stream_position, 2);
    assert_eq!(decision.read_model_changes.len(), 1);
    assert!(matches!(
        &decision.read_model_changes[0],
        ReadModelChange::Delete { kind, .. } if kind == KEYBOARD_BINDING_KIND
    ));
    let next = apply(state, &decision.events[0]).expect("apply reset");
    assert!(next.saved_keyboard_bindings().is_empty());
    assert_eq!(next.environment_stream_position(), 2);
}

#[test]
fn rebuild_from_keyboard_event_text_equals_incremental_apply() {
    let mut incremental = DecisionState::default();
    let mut event_texts = Vec::new();
    let first = rule(
        NEW_THREAD_ACTION,
        "primary+m",
        Some(NEW_THREAD_DEFAULT_CONDITION),
    );
    let sequence = [
        save_command("cmd-1", "evt-1", first.clone(), Some(default_primary())),
        save_command(
            "cmd-2",
            "evt-2",
            rule(
                NEW_THREAD_ACTION,
                "primary+k",
                Some(NEW_THREAD_DEFAULT_CONDITION),
            ),
            Some(first),
        ),
        reset_command(
            "cmd-3",
            "evt-3",
            default_primary(),
            rule(
                NEW_THREAD_ACTION,
                "primary+k",
                Some(NEW_THREAD_DEFAULT_CONDITION),
            ),
        ),
    ];
    for command in &sequence {
        let decision = decide(&incremental, command).expect("decide");
        incremental = apply(incremental, &decision.events[0]).expect("apply");
        event_texts.push(to_text(&decision.events[0]).expect("encode event"));
    }
    let rebuilt = rebuild(&event_texts).expect("rebuild");
    assert_eq!(rebuilt, incremental);
    assert_eq!(rebuilt.environment_stream_position(), 3);
    assert!(rebuilt.saved_keyboard_bindings().is_empty());
}

#[test]
fn b37_conflict_warning_uses_platform_chord_and_conditions() {
    let candidate = rule(
        NEW_THREAD_ACTION,
        NEW_THREAD_PRIMARY_CHORD,
        Some(NEW_THREAD_DEFAULT_CONDITION),
    );
    let always = rule("other_action", "primary+n", None);
    let same_condition = rule(
        "second_action",
        "primary+n",
        Some(NEW_THREAD_DEFAULT_CONDITION),
    );
    let other_condition = rule("third_action", "primary+n", Some("other_condition"));
    assert_eq!(
        binding_conflicts(
            &[
                always.clone(),
                same_condition.clone(),
                other_condition.clone()
            ],
            &candidate,
            BindingPlatform::Other,
        ),
        vec![always.clone(), same_condition]
    );
    assert_eq!(
        binding_conflicts(
            &[rule("fourth_action", "primary+n", None)],
            &rule("fifth_action", "primary+n", Some("other_condition")),
            BindingPlatform::Other,
        ),
        vec![rule("fourth_action", "primary+n", None)]
    );
    let ctrl = rule("other_action", "ctrl+n", Some(NEW_THREAD_DEFAULT_CONDITION));
    assert_eq!(
        binding_conflicts(
            std::slice::from_ref(&ctrl),
            &candidate,
            BindingPlatform::Other,
        ),
        vec![ctrl.clone()]
    );
    assert!(
        binding_conflicts(
            std::slice::from_ref(&ctrl),
            &candidate,
            BindingPlatform::MacOs
        )
        .is_empty()
    );
    let cmd = rule("other_action", "cmd+n", Some(NEW_THREAD_DEFAULT_CONDITION));
    assert_eq!(
        binding_conflicts(
            std::slice::from_ref(&cmd),
            &candidate,
            BindingPlatform::MacOs,
        ),
        vec![cmd.clone()]
    );
    assert!(
        binding_conflicts(
            std::slice::from_ref(&cmd),
            &candidate,
            BindingPlatform::Other
        )
        .is_empty()
    );
    assert!(
        binding_conflicts(
            std::slice::from_ref(&candidate),
            &candidate,
            BindingPlatform::Other
        )
        .is_empty()
    );
}

#[test]
fn empty_action_or_chord_is_refused_as_a_value() {
    let state = DecisionState::default();
    let empty_action = rule("", "primary+m", None);
    assert_eq!(
        decide(&state, &save_command("cmd-1", "evt-1", empty_action, None)),
        Err(CoreError::KeyboardBindingActionEmpty)
    );
    let empty_chord = rule(NEW_THREAD_ACTION, "", None);
    assert_eq!(
        decide(&state, &save_command("cmd-2", "evt-2", empty_chord, None)),
        Err(CoreError::KeyboardBindingChordEmpty)
    );
    let state_after_reset = DecisionState::default();
    assert_eq!(
        decide(
            &state_after_reset,
            &reset_command(
                "cmd-3",
                "evt-3",
                rule(NEW_THREAD_ACTION, "", None),
                default_primary(),
            ),
        ),
        Err(CoreError::KeyboardBindingChordEmpty)
    );
}
