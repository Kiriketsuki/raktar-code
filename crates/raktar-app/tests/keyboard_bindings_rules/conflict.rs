use raktar_app::environment_bindings::{
    KeyboardBindingRule, NEW_THREAD_ACTION, NEW_THREAD_DEFAULT_CONDITION, SIDEBAR_SHOW_HIDE_ACTION,
    STOP_WORK_ACTION, STOP_WORK_DEFAULT_CONDITION,
};
use raktar_app::keyboard_bindings_conflict::{
    BindingConflict, conditions_overlap, find_binding_conflict,
};
use raktar_app::keyboard_bindings_texts::{
    EMPTY_CHORD_TEXT, GENERIC_BINDING_REFUSAL, READ_ONLY_NOTE, action_label, binding_refusal_words,
    chord_display_label, condition_label,
};
use raktar_app::shortcuts::Platform;
use raktar_client::{ClientError, FailureReason};
use raktar_wire::{ErrorPayload, ErrorTag, PAYLOAD_FIELD_REASON};
use serde_json::{Map, json};

fn rule(action: &str, chord: &str, condition: Option<&str>) -> KeyboardBindingRule {
    KeyboardBindingRule {
        action: action.to_string(),
        chord: chord.to_string(),
        condition: condition.map(str::to_string),
    }
}

fn server_error_with_reason(tag: ErrorTag, reason: &str) -> ClientError {
    let mut details = Map::new();
    details.insert(PAYLOAD_FIELD_REASON.to_string(), json!(reason));
    ClientError::server(ErrorPayload::new(tag, "refused").with_details(details))
}

#[test]
fn b37_e4_matches_always_active_binding_when_draft_has_condition() {
    let effective = vec![rule(SIDEBAR_SHOW_HIDE_ACTION, "primary+b", None)];
    let conflict = find_binding_conflict(
        &effective,
        None,
        "primary+b",
        Some(NEW_THREAD_DEFAULT_CONDITION),
        Platform::Other,
    );
    assert_eq!(
        conflict,
        Some(BindingConflict {
            action: SIDEBAR_SHOW_HIDE_ACTION.to_string(),
            chord: "primary+b".to_string(),
            condition: None,
        })
    );
    assert!(conditions_overlap(None, Some(NEW_THREAD_DEFAULT_CONDITION)));
    assert!(conditions_overlap(Some(NEW_THREAD_DEFAULT_CONDITION), None));
    assert!(conditions_overlap(None, None));
}

#[test]
fn b37_matches_same_condition_with_extra_brackets_and_spaces() {
    let effective = vec![rule(
        NEW_THREAD_ACTION,
        "primary+n",
        Some(" (  terminal_not_focused  ) "),
    )];
    let conflict = find_binding_conflict(
        &effective,
        None,
        "primary+n",
        Some(NEW_THREAD_DEFAULT_CONDITION),
        Platform::MacOs,
    );
    assert_eq!(
        conflict,
        Some(BindingConflict {
            action: NEW_THREAD_ACTION.to_string(),
            chord: "primary+n".to_string(),
            condition: Some(" (  terminal_not_focused  ) ".to_string()),
        })
    );
}

#[test]
fn b37_does_not_match_different_non_none_conditions() {
    let effective = vec![rule(
        NEW_THREAD_ACTION,
        "primary+n",
        Some("terminal_focused"),
    )];
    let conflict = find_binding_conflict(
        &effective,
        None,
        "primary+n",
        Some(NEW_THREAD_DEFAULT_CONDITION),
        Platform::Other,
    );
    assert_eq!(conflict, None);
    assert!(!conditions_overlap(
        Some("terminal_focused"),
        Some(NEW_THREAD_DEFAULT_CONDITION)
    ));
}

#[test]
fn b37_matches_primary_modifier_per_platform() {
    let effective_primary = vec![rule(SIDEBAR_SHOW_HIDE_ACTION, "primary+b", None)];
    assert!(
        find_binding_conflict(&effective_primary, None, "control+b", None, Platform::Other)
            .is_some()
    );
    assert!(
        find_binding_conflict(&effective_primary, None, "command+b", None, Platform::MacOs)
            .is_some()
    );
    assert_eq!(
        find_binding_conflict(&effective_primary, None, "control+b", None, Platform::MacOs),
        None
    );

    let effective_control = vec![rule(SIDEBAR_SHOW_HIDE_ACTION, "control+b", None)];
    assert!(
        find_binding_conflict(&effective_control, None, "primary+b", None, Platform::Other)
            .is_some()
    );
    assert_eq!(
        find_binding_conflict(&effective_control, None, "primary+b", None, Platform::MacOs),
        None
    );

    let effective_command = vec![rule(SIDEBAR_SHOW_HIDE_ACTION, "command+b", None)];
    assert!(
        find_binding_conflict(&effective_command, None, "primary+b", None, Platform::MacOs)
            .is_some()
    );
}

#[test]
fn b37_skips_self_index_and_ignores_empty_or_unreadable_draft() {
    let effective = vec![rule(
        NEW_THREAD_ACTION,
        "primary+n",
        Some(NEW_THREAD_DEFAULT_CONDITION),
    )];
    assert_eq!(
        find_binding_conflict(
            &effective,
            Some(0),
            "primary+n",
            Some(NEW_THREAD_DEFAULT_CONDITION),
            Platform::Other,
        ),
        None
    );
    assert_eq!(
        find_binding_conflict(&effective, None, "", None, Platform::Other),
        None
    );
    assert_eq!(
        find_binding_conflict(&effective, None, "   ", None, Platform::Other),
        None
    );
    assert_eq!(
        find_binding_conflict(&effective, None, "hyper+n", None, Platform::Other),
        None
    );
}

#[test]
fn b38_a14_warning_text_names_active_action_and_formatted_chord() {
    let conflict = BindingConflict {
        action: SIDEBAR_SHOW_HIDE_ACTION.to_string(),
        chord: "primary+b".to_string(),
        condition: None,
    };
    assert_eq!(
        conflict.warning_text(Platform::Other),
        "Conflicts with Show and hide sidebar (Control+B). You can still save."
    );
    assert_eq!(
        conflict.warning_text(Platform::MacOs),
        "Conflicts with Show and hide sidebar (Command+B). You can still save."
    );
    assert_eq!(action_label(STOP_WORK_ACTION), "Stop");
    assert_eq!(action_label("unknown"), "Unknown action");
    assert_eq!(condition_label(None), "Always");
    assert_eq!(
        condition_label(Some(NEW_THREAD_DEFAULT_CONDITION)),
        "When no terminal has focus"
    );
    assert_eq!(
        condition_label(Some(STOP_WORK_DEFAULT_CONDITION)),
        "When focus is outside a terminal, the work panel and text"
    );
    assert_eq!(condition_label(Some("custom_flag")), "custom_flag");
    assert_eq!(
        chord_display_label("   ", Platform::Other),
        EMPTY_CHORD_TEXT
    );
    assert_eq!(chord_display_label("hyper+x", Platform::Other), "hyper+x");
}

#[test]
fn e21_e22_binding_refusal_words_cover_required_errors() {
    let scope_denied = ClientError::server(ErrorPayload::new(ErrorTag::ScopeDenied, "denied"));
    assert_eq!(binding_refusal_words(&scope_denied), READ_ONLY_NOTE);

    let list_full = server_error_with_reason(ErrorTag::Conflict, "binding-list-full");
    assert_eq!(
        binding_refusal_words(&list_full),
        "the saved binding list is full"
    );

    let invalid_tag = ClientError::server(ErrorPayload::new(ErrorTag::InvalidRequest, "bad"));
    assert_eq!(
        binding_refusal_words(&invalid_tag),
        "the keyboard binding is not valid"
    );

    let invalid_reason = server_error_with_reason(ErrorTag::Conflict, "invalid-request");
    assert_eq!(
        binding_refusal_words(&invalid_reason),
        "the keyboard binding is not valid"
    );

    let transport = ClientError::transport(FailureReason::ConnectionBreak, "lost");
    assert_eq!(binding_refusal_words(&transport), "the connection was lost");

    let not_found = ClientError::server(ErrorPayload::new(ErrorTag::NotFound, "missing"));
    assert_eq!(binding_refusal_words(&not_found), GENERIC_BINDING_REFUSAL);
}
