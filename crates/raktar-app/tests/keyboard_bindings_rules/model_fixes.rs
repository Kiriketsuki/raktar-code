//! Pure tests for keyboard bindings model, conflict, tooltip and label fixes (H3, M1-M3, L1-L5).

use raktar_app::client_ids::IdError;
use raktar_app::environment_bindings::{
    KeyboardBindingRule, KeyboardBindings, NEW_THREAD_ACTION, NEW_THREAD_DEFAULT_CONDITION,
    SIDEBAR_SHOW_HIDE_ACTION, WORK_PANEL_SHOW_HIDE_ACTION, parse_chord,
};
use raktar_app::keyboard_bindings_conflict::find_binding_conflict;
use raktar_app::keyboard_bindings_model::{
    KeyboardBindingsAction, KeyboardBindingsEnvironment, KeyboardBindingsEvent,
    KeyboardBindingsModel,
};
use raktar_app::keyboard_bindings_recording::{RecordKeyInput, RecordModifiers};
use raktar_app::keyboard_bindings_texts as texts;
use raktar_app::notices::Notice;
use raktar_app::shortcuts::{Platform, effective_sidebar_toggle_chord, shortcut_label};
use raktar_client::{ClientError, FailureReason};

fn rule(action: &str, chord: &str, condition: Option<&str>) -> KeyboardBindingRule {
    KeyboardBindingRule {
        action: action.to_string(),
        chord: chord.to_string(),
        condition: condition.map(str::to_string),
    }
}

fn id_source() -> impl FnMut() -> Result<String, IdError> {
    let mut next = 10_u8;
    move || {
        next = next.wrapping_add(1);
        Ok(format!("{next:032x}"))
    }
}

fn online_env() -> KeyboardBindingsEnvironment {
    KeyboardBindingsEnvironment {
        connected: true,
        can_update: true,
        environment_name: "Work".to_string(),
        platform: Platform::Other,
    }
}

fn offline_env() -> KeyboardBindingsEnvironment {
    KeyboardBindingsEnvironment {
        connected: false,
        can_update: true,
        environment_name: "Work".to_string(),
        platform: Platform::Other,
    }
}

fn ctrl_key(key: &str) -> RecordKeyInput {
    RecordKeyInput::plain(
        key,
        RecordModifiers {
            control: true,
            ..RecordModifiers::default()
        },
        false,
    )
}

fn first_notice(actions: &[KeyboardBindingsAction]) -> Notice {
    actions
        .iter()
        .find_map(|action| match action {
            KeyboardBindingsAction::Notice(notice) => Some(notice.clone()),
            _ => None,
        })
        .expect("expected notice")
}

#[test]
fn h3_saving_resetting_or_clearing_another_row_cancels_recording_first() {
    let mut ids = id_source();
    let custom = KeyboardBindings {
        effective: vec![
            rule(
                NEW_THREAD_ACTION,
                "primary+n",
                Some(NEW_THREAD_DEFAULT_CONDITION),
            ),
            rule(
                NEW_THREAD_ACTION,
                "primary+j",
                Some(NEW_THREAD_DEFAULT_CONDITION),
            ),
        ],
        problems: Vec::new(),
    };
    let (model, _) = KeyboardBindingsModel::new(Some(&custom), online_env())
        .apply(KeyboardBindingsEvent::Open, &mut ids);
    let row0 = model.rows()[0].id;
    let row1 = model.rows()[1].id;

    let (model, _) = model.apply(KeyboardBindingsEvent::StartRecording(row1), &mut ids);
    let (model, _) = model.apply(KeyboardBindingsEvent::RecordKey(ctrl_key("k")), &mut ids);
    assert!(model.row_can_save(&model.rows()[1]));

    let (model, _) = model.apply(KeyboardBindingsEvent::StartRecording(row0), &mut ids);
    assert!(model.rows()[0].recording);

    let (model, actions) = model.apply(KeyboardBindingsEvent::SaveRow(row1), &mut ids);
    assert!(!model.is_recording());
    assert!(model.save_in_flight());
    assert_eq!(model.rows()[0].draft_chord, "primary+n");
    assert!(matches!(
        actions.first(),
        Some(KeyboardBindingsAction::Save(_))
    ));
}

#[test]
fn h3_clear_and_reset_cancel_recording_on_other_row() {
    let mut ids = id_source();
    let custom = KeyboardBindings {
        effective: vec![
            rule(
                NEW_THREAD_ACTION,
                "primary+n",
                Some(NEW_THREAD_DEFAULT_CONDITION),
            ),
            rule(
                NEW_THREAD_ACTION,
                "primary+j",
                Some(NEW_THREAD_DEFAULT_CONDITION),
            ),
        ],
        problems: Vec::new(),
    };
    let (model, _) = KeyboardBindingsModel::new(Some(&custom), online_env())
        .apply(KeyboardBindingsEvent::Open, &mut ids);
    let row0 = model.rows()[0].id;
    let row1 = model.rows()[1].id;

    let (model, _) = model.apply(KeyboardBindingsEvent::StartRecording(row0), &mut ids);
    let (model, _) = model.apply(KeyboardBindingsEvent::ClearChord(row1), &mut ids);
    assert!(!model.is_recording());

    let (model, _) = model.apply(KeyboardBindingsEvent::StartRecording(row0), &mut ids);
    let (model, actions) = model.apply(KeyboardBindingsEvent::ResetRow(row1), &mut ids);
    assert!(!model.is_recording());
    assert!(model.save_in_flight());
    assert!(matches!(
        actions.first(),
        Some(KeyboardBindingsAction::Reset(_))
    ));
}

#[test]
fn m1_cancel_recording_event_restores_old_chord() {
    let mut ids = id_source();
    let (model, _) =
        KeyboardBindingsModel::new(None, online_env()).apply(KeyboardBindingsEvent::Open, &mut ids);
    let row0 = model.rows()[0].id;
    let (model, _) = model.apply(KeyboardBindingsEvent::StartRecording(row0), &mut ids);
    assert!(model.is_recording());
    let (model, actions) = model.apply(KeyboardBindingsEvent::CancelRecording, &mut ids);
    assert!(actions.is_empty());
    assert!(!model.is_recording());
    assert_eq!(model.rows()[0].draft_chord, "primary+n");
}

#[test]
fn m2_conflict_scans_last_active_binding_and_normalizes_key_aliases() {
    let shadowed = vec![
        rule(SIDEBAR_SHOW_HIDE_ACTION, "primary+k", None),
        rule(WORK_PANEL_SHOW_HIDE_ACTION, "primary+k", None),
        rule(
            NEW_THREAD_ACTION,
            "primary+n",
            Some(NEW_THREAD_DEFAULT_CONDITION),
        ),
    ];
    let conflict = find_binding_conflict(
        &shadowed,
        Some(2),
        "primary+k",
        Some(NEW_THREAD_DEFAULT_CONDITION),
        Platform::Other,
    )
    .expect("active conflict");
    assert_eq!(conflict.action, WORK_PANEL_SHOW_HIDE_ACTION);

    let aliases = vec![
        rule(SIDEBAR_SHOW_HIDE_ACTION, "primary+minus", None),
        rule(WORK_PANEL_SHOW_HIDE_ACTION, "primary+return", None),
    ];
    let minus_conflict = find_binding_conflict(&aliases, None, "primary+-", None, Platform::Other)
        .expect("minus alias conflict");
    assert_eq!(minus_conflict.action, SIDEBAR_SHOW_HIDE_ACTION);

    let enter_conflict =
        find_binding_conflict(&aliases, None, "primary+enter", None, Platform::Other)
            .expect("enter alias conflict");
    assert_eq!(enter_conflict.action, WORK_PANEL_SHOW_HIDE_ACTION);
}

#[test]
fn m3_reopening_while_save_in_flight_keeps_busy_label_and_busy_note() {
    let mut ids = id_source();
    let (model, _) =
        KeyboardBindingsModel::new(None, online_env()).apply(KeyboardBindingsEvent::Open, &mut ids);
    let row0 = model.rows()[0].id;
    let (model, _) = model.apply(KeyboardBindingsEvent::StartRecording(row0), &mut ids);
    let (model, _) = model.apply(KeyboardBindingsEvent::RecordKey(ctrl_key("k")), &mut ids);
    let (model, _) = model.apply(KeyboardBindingsEvent::SaveRow(row0), &mut ids);
    assert!(model.row_save_busy(row0));
    assert_eq!(model.busy_note(), Some(texts::SAVE_IN_FLIGHT_NOTE));

    let (model, _) = model.apply(KeyboardBindingsEvent::Leave, &mut ids);
    let (model, _) = model.apply(KeyboardBindingsEvent::Open, &mut ids);
    let reopened_id = model.rows()[0].id;
    assert_eq!(reopened_id, row0);
    assert!(model.row_save_busy(reopened_id));
    assert_eq!(model.row_save_label(reopened_id), texts::SAVE_BUSY_LABEL);
    assert_eq!(model.busy_note(), Some(texts::SAVE_IN_FLIGHT_NOTE));
}

#[test]
fn l1_dirty_check_uses_b138_chord_equality() {
    let mut ids = id_source();
    let server = KeyboardBindings {
        effective: vec![
            rule(
                NEW_THREAD_ACTION,
                "PRIMARY+N",
                Some(NEW_THREAD_DEFAULT_CONDITION),
            ),
            rule(
                NEW_THREAD_ACTION,
                "shift+primary+o",
                Some(NEW_THREAD_DEFAULT_CONDITION),
            ),
        ],
        problems: Vec::new(),
    };
    let (model, _) = KeyboardBindingsModel::new(Some(&server), online_env())
        .apply(KeyboardBindingsEvent::Open, &mut ids);
    let row0 = model.rows()[0].id;
    let (model, _) = model.apply(KeyboardBindingsEvent::StartRecording(row0), &mut ids);
    let (model, _) = model.apply(KeyboardBindingsEvent::RecordKey(ctrl_key("n")), &mut ids);
    assert!(!model.rows()[0].is_dirty());
    assert!(!model.row_shows_save(&model.rows()[0]));
}

#[test]
fn l2_shortcut_label_formats_named_keys_and_deduplicates_modifiers() {
    let plus = parse_chord("primary+plus").expect("plus");
    assert_eq!(shortcut_label(&plus, Platform::Other), "Control++");
    let minus = parse_chord("primary+minus").expect("minus");
    assert_eq!(shortcut_label(&minus, Platform::Other), "Control+-");
    let tab = parse_chord("tab").expect("tab");
    assert_eq!(shortcut_label(&tab, Platform::Other), "Tab");
    let enter = parse_chord("enter").expect("enter");
    assert_eq!(shortcut_label(&enter, Platform::Other), "Enter");
    let dup_win = parse_chord("primary+control+b").expect("dup win");
    assert_eq!(shortcut_label(&dup_win, Platform::Other), "Control+B");
    let dup_mac = parse_chord("primary+command+b").expect("dup mac");
    assert_eq!(shortcut_label(&dup_mac, Platform::MacOs), "Command+B");
}

#[test]
fn l4_tooltip_chord_falls_back_on_unreadable_condition() {
    let bad = KeyboardBindings {
        effective: vec![rule(SIDEBAR_SHOW_HIDE_ACTION, "primary+k", Some("bad and"))],
        problems: Vec::new(),
    };
    let chord = effective_sidebar_toggle_chord(Some(&bad)).expect("fallback default");
    assert_eq!(chord.key, "b");
    assert!(chord.primary);
}

#[test]
fn l5_disconnect_and_transport_error_use_distinct_save_and_reset_unknown_wording() {
    let mut ids = id_source();
    let custom = KeyboardBindings {
        effective: vec![rule(
            NEW_THREAD_ACTION,
            "primary+j",
            Some(NEW_THREAD_DEFAULT_CONDITION),
        )],
        problems: Vec::new(),
    };
    let (model, _) = KeyboardBindingsModel::new(Some(&custom), online_env())
        .apply(KeyboardBindingsEvent::Open, &mut ids);
    let row0 = model.rows()[0].id;
    let (model, actions) = model.apply(KeyboardBindingsEvent::ResetRow(row0), &mut ids);
    let command_id = match &actions[0] {
        KeyboardBindingsAction::Reset(req) => req.command_id.clone(),
        other => panic!("expected reset request, got {other:?}"),
    };
    let transport = ClientError::transport(FailureReason::NetworkFailure, "dropped");
    let (model, actions) = model.apply(
        KeyboardBindingsEvent::ResetReply {
            command_id,
            result: Err(transport),
        },
        &mut ids,
    );
    let notice = first_notice(&actions);
    assert_eq!(notice.id, texts::SAVE_UNKNOWN_NOTICE_ID);
    assert_eq!(notice.text, texts::RESET_UNKNOWN_NOTICE);

    let (model, _) = model.apply(KeyboardBindingsEvent::ResetRow(row0), &mut ids);
    let (_, actions) = model.apply(KeyboardBindingsEvent::Environment(offline_env()), &mut ids);
    let drop_notice = first_notice(&actions);
    assert_eq!(drop_notice.id, texts::SAVE_UNKNOWN_NOTICE_ID);
    assert_eq!(drop_notice.text, texts::RESET_UNKNOWN_NOTICE);
}
