//! Integration tests for the pure keyboard bindings page model of spec 15.

use raktar_app::client_ids::IdError;
use raktar_app::environment_bindings::{
    CLOSE_PANEL_TAB_ACTION, KeyboardBindingProblem, KeyboardBindingRule, KeyboardBindings,
    NEW_THREAD_ACTION, NEW_THREAD_DEFAULT_CHORD, NEW_THREAD_DEFAULT_CONDITION,
    NEW_THREAD_SECONDARY_DEFAULT_CHORD, SIDEBAR_DEFAULT_CHORD, SIDEBAR_SHOW_HIDE_ACTION,
    STOP_WORK_ACTION, WORK_PANEL_SHOW_HIDE_ACTION,
};
use raktar_app::keyboard_bindings_model::{
    BindingRowId, KeyboardBindingsAction, KeyboardBindingsEnvironment, KeyboardBindingsEvent,
    KeyboardBindingsModel, ResetBindingRequest, SaveBindingRequest,
};
use raktar_app::keyboard_bindings_recording::{RecordKeyInput, RecordModifiers};
use raktar_app::keyboard_bindings_texts as texts;
use raktar_app::notices::{Notice, NoticeKind};
use raktar_app::shortcuts::Platform;
use raktar_client::{BindingProblem, BindingReply, BindingRule, ClientError, FailureReason};
use raktar_wire::{ErrorPayload, ErrorTag, PAYLOAD_FIELD_REASON};
use serde_json::{Map, Value};

const TEST_ENV_NAME: &str = "Work";
const BINDING_LIST_FULL_REASON: &str = "binding-list-full";

fn app_rule(action: &str, chord: &str, condition: Option<&str>) -> KeyboardBindingRule {
    KeyboardBindingRule {
        action: action.to_string(),
        chord: chord.to_string(),
        condition: condition.map(str::to_string),
    }
}

fn wire_rule(action: &str, chord: &str, condition: Option<&str>) -> BindingRule {
    BindingRule {
        action: action.to_string(),
        chord: chord.to_string(),
        condition: condition.map(str::to_string),
    }
}

fn to_wire_rule(rule: &KeyboardBindingRule) -> BindingRule {
    BindingRule {
        action: rule.action.clone(),
        chord: rule.chord.clone(),
        condition: rule.condition.clone(),
    }
}

fn env(connected: bool, can_update: bool) -> KeyboardBindingsEnvironment {
    KeyboardBindingsEnvironment {
        connected,
        can_update,
        environment_name: TEST_ENV_NAME.to_string(),
        platform: Platform::Other,
    }
}

fn online_env() -> KeyboardBindingsEnvironment {
    env(true, true)
}

fn offline_env() -> KeyboardBindingsEnvironment {
    env(false, true)
}

fn read_only_env() -> KeyboardBindingsEnvironment {
    env(true, false)
}

fn id_source() -> impl FnMut() -> Result<String, IdError> {
    let mut next = 0_u8;
    move || {
        next = next.wrapping_add(1);
        Ok(format!("{next:032x}"))
    }
}

fn open_model(
    bindings: Option<&KeyboardBindings>,
    environment: KeyboardBindingsEnvironment,
) -> KeyboardBindingsModel {
    let mut ids = id_source();
    let (model, actions) = KeyboardBindingsModel::new(bindings, environment)
        .apply(KeyboardBindingsEvent::Open, &mut ids);
    assert!(actions.is_empty());
    model
}

fn key_input(key: &str, modifiers: RecordModifiers, is_held: bool) -> RecordKeyInput {
    RecordKeyInput {
        key: key.to_string(),
        modifiers,
        is_held,
    }
}

fn ctrl() -> RecordModifiers {
    RecordModifiers {
        control: true,
        ..RecordModifiers::default()
    }
}

fn record_ctrl_key(
    model: KeyboardBindingsModel,
    id: BindingRowId,
    key: &str,
    ids: &mut dyn FnMut() -> Result<String, IdError>,
) -> KeyboardBindingsModel {
    let (model, actions) = model.apply(KeyboardBindingsEvent::StartRecording(id), ids);
    assert!(actions.is_empty());
    let (model, actions) = model.apply(
        KeyboardBindingsEvent::RecordKey(key_input(key, ctrl(), false)),
        ids,
    );
    assert!(actions.is_empty());
    model
}

fn row_id(model: &KeyboardBindingsModel, index: usize) -> BindingRowId {
    model.rows()[index].id
}

fn first_save(actions: &[KeyboardBindingsAction]) -> SaveBindingRequest {
    actions
        .iter()
        .find_map(|action| match action {
            KeyboardBindingsAction::Save(request) => Some(request.clone()),
            _ => None,
        })
        .expect("expected save action")
}

fn first_reset(actions: &[KeyboardBindingsAction]) -> ResetBindingRequest {
    actions
        .iter()
        .find_map(|action| match action {
            KeyboardBindingsAction::Reset(request) => Some(request.clone()),
            _ => None,
        })
        .expect("expected reset action")
}

fn first_notice(actions: &[KeyboardBindingsAction]) -> Notice {
    actions
        .iter()
        .find_map(|action| match action {
            KeyboardBindingsAction::Notice(notice) => Some(notice.clone()),
            _ => None,
        })
        .expect("expected notice action")
}

fn first_applied(actions: &[KeyboardBindingsAction]) -> KeyboardBindings {
    actions
        .iter()
        .find_map(|action| match action {
            KeyboardBindingsAction::BindingsApplied(bindings) => Some(bindings.clone()),
            _ => None,
        })
        .expect("expected bindings applied action")
}

fn binding_reply(effective: Vec<BindingRule>, problems: Vec<BindingProblem>) -> BindingReply {
    BindingReply {
        cursor: 7,
        effective,
        problems,
    }
}

fn error_with_reason(tag: ErrorTag, reason: &str, message: &str) -> ClientError {
    let mut details = Map::new();
    details.insert(
        PAYLOAD_FIELD_REASON.to_string(),
        Value::String(reason.to_string()),
    );
    ClientError::server(ErrorPayload::new(tag, message).with_details(details))
}

#[test]
fn a12_a37_shows_both_new_thread_defaults_and_hides_other_actions() {
    let model = open_model(None, online_env());
    assert_eq!(model.effective().len(), 6);
    assert_eq!(model.rows().len(), 2);

    let first = &model.rows()[0];
    assert_eq!(first.stored.action, NEW_THREAD_ACTION);
    assert_eq!(first.stored.chord, NEW_THREAD_DEFAULT_CHORD);
    assert_eq!(
        first.stored.condition.as_deref(),
        Some(NEW_THREAD_DEFAULT_CONDITION)
    );
    assert!(!first.is_dirty());
    assert!(first.is_default());
    assert!(!model.row_shows_save(first));
    assert!(!model.row_can_save(first));
    assert!(!model.row_can_reset(first));

    let second = &model.rows()[1];
    assert_eq!(second.stored.chord, NEW_THREAD_SECONDARY_DEFAULT_CHORD);
    assert_eq!(
        second.stored.condition.as_deref(),
        Some(NEW_THREAD_DEFAULT_CONDITION)
    );
    assert!(second.is_default());

    for row in model.rows() {
        assert_ne!(row.stored.action, SIDEBAR_SHOW_HIDE_ACTION);
        assert_ne!(row.stored.action, WORK_PANEL_SHOW_HIDE_ACTION);
        assert_ne!(row.stored.action, CLOSE_PANEL_TAB_ACTION);
        assert_ne!(row.stored.action, STOP_WORK_ACTION);
    }

    let only_sidebar = KeyboardBindings {
        effective: vec![app_rule(
            SIDEBAR_SHOW_HIDE_ACTION,
            SIDEBAR_DEFAULT_CHORD,
            None,
        )],
        problems: Vec::new(),
    };
    let filtered = open_model(Some(&only_sidebar), online_env());
    assert!(filtered.rows().is_empty());
    assert_eq!(filtered.effective().len(), 1);
}

#[test]
fn a66_recording_ignores_modifiers_and_held_keys_and_escape_cancels() {
    let mut ids = id_source();
    let model = open_model(None, online_env());
    let first_id = row_id(&model, 0);
    let second_id = row_id(&model, 1);

    let (model, actions) = model.apply(KeyboardBindingsEvent::StartRecording(first_id), &mut ids);
    assert!(actions.is_empty());
    assert!(model.is_recording());
    assert_eq!(model.recording_row_id(), Some(first_id));
    assert!(!model.row_shows_save(&model.rows()[0]));
    assert!(!model.row_can_reset(&model.rows()[0]));

    let (model, _) = model.apply(
        KeyboardBindingsEvent::RecordKey(key_input("Control", ctrl(), false)),
        &mut ids,
    );
    assert!(model.is_recording());
    assert_eq!(model.rows()[0].draft_chord, NEW_THREAD_DEFAULT_CHORD);

    let (model, _) = model.apply(
        KeyboardBindingsEvent::RecordKey(key_input("k", ctrl(), true)),
        &mut ids,
    );
    assert!(model.is_recording());
    assert_eq!(model.rows()[0].draft_chord, NEW_THREAD_DEFAULT_CHORD);

    let (model, _) = model.apply(
        KeyboardBindingsEvent::RecordKey(key_input("Escape", RecordModifiers::default(), true)),
        &mut ids,
    );
    assert!(model.is_recording());

    let (model, _) = model.apply(
        KeyboardBindingsEvent::RecordKey(key_input("Escape", RecordModifiers::default(), false)),
        &mut ids,
    );
    assert!(!model.is_recording());
    assert_eq!(model.recording_row_id(), None);
    assert_eq!(model.rows()[0].draft_chord, NEW_THREAD_DEFAULT_CHORD);
    assert!(!model.row_shows_save(&model.rows()[0]));

    let model = record_ctrl_key(model, first_id, "k", &mut ids);
    assert!(!model.is_recording());
    assert_eq!(model.rows()[0].draft_chord, "primary+k");
    assert!(model.row_shows_save(&model.rows()[0]));
    assert!(model.row_can_save(&model.rows()[0]));

    let (model, _) = model.apply(KeyboardBindingsEvent::StartRecording(first_id), &mut ids);
    let (model, _) = model.apply(KeyboardBindingsEvent::StartRecording(second_id), &mut ids);
    assert_eq!(model.recording_row_id(), Some(second_id));
    assert!(!model.rows()[0].recording);
    assert_eq!(model.rows()[0].draft_chord, "primary+k");
    assert!(model.rows()[1].recording);

    let (model, _) = model.apply(
        KeyboardBindingsEvent::RecordKey(key_input("Escape", RecordModifiers::default(), false)),
        &mut ids,
    );
    assert!(!model.is_recording());
    assert_eq!(
        model.rows()[1].draft_chord,
        NEW_THREAD_SECONDARY_DEFAULT_CHORD
    );
}

#[test]
fn e8_a19_clear_chord_shows_disabled_save_and_sends_nothing() {
    let mut ids = id_source();
    let model = open_model(None, online_env());
    let first_id = row_id(&model, 0);

    let (model, _) = model.apply(KeyboardBindingsEvent::StartRecording(first_id), &mut ids);
    let (model, actions) = model.apply(KeyboardBindingsEvent::ClearChord(first_id), &mut ids);
    assert!(actions.is_empty());
    assert!(!model.is_recording());
    assert!(model.rows()[0].is_empty_chord());
    assert!(model.rows()[0].is_dirty());
    assert!(model.row_shows_save(&model.rows()[0]));
    assert!(!model.row_can_save(&model.rows()[0]));

    let (model, actions) = model.apply(KeyboardBindingsEvent::SaveRow(first_id), &mut ids);
    assert!(actions.is_empty());
    assert!(!model.save_in_flight());
    assert!(model.rows()[0].is_empty_chord());
}

#[test]
fn b33_b34_b35_a13_save_keeps_condition_and_second_default_binding() {
    let mut ids = id_source();
    let model = open_model(None, online_env());
    let first_id = row_id(&model, 0);
    let original_first = to_wire_rule(&model.rows()[0].stored);

    let model = record_ctrl_key(model, first_id, "k", &mut ids);
    let (model, actions) = model.apply(KeyboardBindingsEvent::SaveRow(first_id), &mut ids);

    let request = first_save(&actions);
    assert!(request.command_id.starts_with("command-"));
    assert_eq!(
        request.binding,
        wire_rule(
            NEW_THREAD_ACTION,
            "primary+k",
            Some(NEW_THREAD_DEFAULT_CONDITION)
        )
    );
    assert_eq!(request.replaced_binding, Some(original_first));
    assert!(model.save_in_flight());
    assert!(model.row_save_busy(first_id));
    assert!(!model.row_reset_busy(first_id));
    assert_eq!(model.row_save_label(first_id), texts::SAVE_BUSY_LABEL);
    assert_eq!(model.row_reset_label(first_id), texts::RESET_LABEL);

    let reply = binding_reply(
        vec![
            wire_rule(SIDEBAR_SHOW_HIDE_ACTION, SIDEBAR_DEFAULT_CHORD, None),
            wire_rule(
                NEW_THREAD_ACTION,
                NEW_THREAD_SECONDARY_DEFAULT_CHORD,
                Some(NEW_THREAD_DEFAULT_CONDITION),
            ),
            wire_rule(
                NEW_THREAD_ACTION,
                "primary+k",
                Some(NEW_THREAD_DEFAULT_CONDITION),
            ),
        ],
        Vec::new(),
    );
    let (model, actions) = model.apply(
        KeyboardBindingsEvent::SaveReply {
            command_id: request.command_id,
            result: Ok(reply),
        },
        &mut ids,
    );

    assert_eq!(first_applied(&actions).effective.len(), 3);
    assert!(!model.save_in_flight());
    assert!(!model.row_save_busy(first_id));
    assert_eq!(model.row_save_label(first_id), texts::SAVE_LABEL);
    assert_eq!(model.rows().len(), 2);
    assert_eq!(
        model.rows()[0].stored.chord,
        NEW_THREAD_SECONDARY_DEFAULT_CHORD
    );
    assert_eq!(model.rows()[1].stored.chord, "primary+k");
    assert_eq!(model.rows()[1].draft_chord, "primary+k");
    assert_eq!(
        model.rows()[1].stored.condition.as_deref(),
        Some(NEW_THREAD_DEFAULT_CONDITION)
    );
    assert!(!model.rows()[1].is_dirty());
}

#[test]
fn one_save_at_a_time_blocks_second_save_and_reset_and_ignores_stale_replies() {
    let mut ids = id_source();
    let model = open_model(None, online_env());
    let first_id = row_id(&model, 0);
    let second_id = row_id(&model, 1);

    let model = record_ctrl_key(model, first_id, "k", &mut ids);
    let model = record_ctrl_key(model, second_id, "j", &mut ids);
    let (model, actions) = model.apply(KeyboardBindingsEvent::SaveRow(first_id), &mut ids);
    let request = first_save(&actions);
    assert!(!model.editable());

    let (model, actions) = model.apply(KeyboardBindingsEvent::SaveRow(second_id), &mut ids);
    assert!(actions.is_empty());
    let (model, actions) = model.apply(KeyboardBindingsEvent::ResetRow(second_id), &mut ids);
    assert!(actions.is_empty());
    let (model, actions) = model.apply(KeyboardBindingsEvent::StartRecording(second_id), &mut ids);
    assert!(actions.is_empty());
    assert!(!model.is_recording());
    let (model, actions) = model.apply(KeyboardBindingsEvent::ClearChord(second_id), &mut ids);
    assert!(actions.is_empty());

    let (model, actions) = model.apply(
        KeyboardBindingsEvent::SaveReply {
            command_id: "command-stale".to_string(),
            result: Ok(binding_reply(Vec::new(), Vec::new())),
        },
        &mut ids,
    );
    assert!(actions.is_empty());
    assert!(model.save_in_flight());

    let (model, actions) = model.apply(
        KeyboardBindingsEvent::ResetReply {
            command_id: request.command_id,
            result: Ok(binding_reply(Vec::new(), Vec::new())),
        },
        &mut ids,
    );
    assert!(actions.is_empty());
    assert!(model.save_in_flight());
}

#[test]
fn e3_e21_a17_a38_refused_invalid_save_keeps_draft_and_effective() {
    let mut ids = id_source();
    let model = open_model(None, online_env());
    let first_id = row_id(&model, 0);
    let original_effective = model.effective().to_vec();

    let model = record_ctrl_key(model, first_id, "k", &mut ids);
    let (model, actions) = model.apply(KeyboardBindingsEvent::SaveRow(first_id), &mut ids);
    let request = first_save(&actions);

    let error = error_with_reason(ErrorTag::InvalidRequest, "invalid-request", "bad chord");
    let (model, actions) = model.apply(
        KeyboardBindingsEvent::SaveReply {
            command_id: request.command_id,
            result: Err(error),
        },
        &mut ids,
    );

    let notice = first_notice(&actions);
    assert_eq!(notice.id, texts::SAVE_REFUSED_NOTICE_ID);
    assert_eq!(notice.kind, NoticeKind::Error);
    assert!(notice.is_timed());
    assert!(notice.reason.is_some());
    assert!(notice.text.contains("not saved"));
    assert!(!model.save_in_flight());
    assert_eq!(model.rows()[0].draft_chord, "primary+k");
    assert_eq!(model.rows()[0].stored.chord, NEW_THREAD_DEFAULT_CHORD);
    assert_eq!(model.effective(), original_effective.as_slice());
}

#[test]
fn e3_e22_a40_refused_list_full_and_transport_error_keep_draft() {
    let mut ids = id_source();
    let model = open_model(None, online_env());
    let first_id = row_id(&model, 0);

    let model = record_ctrl_key(model, first_id, "k", &mut ids);
    let (model, actions) = model.apply(KeyboardBindingsEvent::SaveRow(first_id), &mut ids);
    let request = first_save(&actions);

    let full_error = error_with_reason(ErrorTag::Conflict, BINDING_LIST_FULL_REASON, "list full");
    let (model, actions) = model.apply(
        KeyboardBindingsEvent::SaveReply {
            command_id: request.command_id,
            result: Err(full_error),
        },
        &mut ids,
    );
    let notice = first_notice(&actions);
    assert_eq!(notice.id, texts::SAVE_REFUSED_NOTICE_ID);
    assert_eq!(notice.kind, NoticeKind::Error);
    assert!(notice.text.contains("saved binding list is full"));
    assert_eq!(model.rows()[0].draft_chord, "primary+k");

    let (model, actions) = model.apply(KeyboardBindingsEvent::SaveRow(first_id), &mut ids);
    let second_request = first_save(&actions);
    let transport = ClientError::transport(FailureReason::NetworkFailure, "network down");
    let (model, actions) = model.apply(
        KeyboardBindingsEvent::SaveReply {
            command_id: second_request.command_id,
            result: Err(transport),
        },
        &mut ids,
    );
    let transport_notice = first_notice(&actions);
    assert_eq!(transport_notice.id, texts::SAVE_REFUSED_NOTICE_ID);
    assert_eq!(transport_notice.kind, NoticeKind::Error);
    assert!(transport_notice.text.contains("connection was lost"));
    assert_eq!(model.rows()[0].draft_chord, "primary+k");
}

#[test]
fn id_source_error_emits_id_failed_notice_without_starting_save() {
    let mut good_ids = id_source();
    let model = open_model(None, online_env());
    let first_id = row_id(&model, 0);

    let model = record_ctrl_key(model, first_id, "k", &mut good_ids);
    let mut bad_ids = || Err(IdError::RandomSourceFailed);
    let (model, actions) = model.apply(KeyboardBindingsEvent::SaveRow(first_id), &mut bad_ids);

    let notice = first_notice(&actions);
    assert_eq!(notice.id, texts::ID_FAILED_NOTICE_ID);
    assert_eq!(notice.kind, NoticeKind::Error);
    assert!(notice.reason.is_some());
    assert!(!model.save_in_flight());
}

#[test]
fn b36_b144_b145_a41_reset_picks_missing_default_or_first_default() {
    let mut ids = id_source();
    let cond = Some(NEW_THREAD_DEFAULT_CONDITION);
    let missing_primary = KeyboardBindings {
        effective: vec![
            app_rule(NEW_THREAD_ACTION, NEW_THREAD_SECONDARY_DEFAULT_CHORD, cond),
            app_rule(NEW_THREAD_ACTION, "primary+k", cond),
        ],
        problems: Vec::new(),
    };
    let model = open_model(Some(&missing_primary), online_env());
    assert!(!model.row_can_reset(&model.rows()[0]));
    assert!(model.row_can_reset(&model.rows()[1]));

    let custom_id = row_id(&model, 1);
    let (model, actions) = model.apply(KeyboardBindingsEvent::ResetRow(custom_id), &mut ids);
    let reset = first_reset(&actions);
    assert_eq!(
        reset.default_binding,
        wire_rule(NEW_THREAD_ACTION, NEW_THREAD_DEFAULT_CHORD, cond)
    );
    assert_eq!(
        reset.replaced_binding,
        wire_rule(NEW_THREAD_ACTION, "primary+k", cond)
    );
    assert!(model.row_reset_busy(custom_id));
    assert_eq!(model.row_reset_label(custom_id), texts::RESET_BUSY_LABEL);

    let reply = binding_reply(
        vec![
            wire_rule(NEW_THREAD_ACTION, NEW_THREAD_SECONDARY_DEFAULT_CHORD, cond),
            wire_rule(NEW_THREAD_ACTION, NEW_THREAD_DEFAULT_CHORD, cond),
        ],
        Vec::new(),
    );
    let (model, actions) = model.apply(
        KeyboardBindingsEvent::ResetReply {
            command_id: reset.command_id,
            result: Ok(reply),
        },
        &mut ids,
    );
    let _ = first_applied(&actions);
    assert!(!model.row_reset_busy(custom_id));
    assert_eq!(model.rows()[1].stored.chord, NEW_THREAD_DEFAULT_CHORD);
    assert!(model.rows()[1].is_default());

    let all_defaults_plus_custom = KeyboardBindings {
        effective: vec![
            app_rule(NEW_THREAD_ACTION, NEW_THREAD_DEFAULT_CHORD, cond),
            app_rule(NEW_THREAD_ACTION, NEW_THREAD_SECONDARY_DEFAULT_CHORD, cond),
            app_rule(NEW_THREAD_ACTION, "primary+j", cond),
        ],
        problems: Vec::new(),
    };
    let model = open_model(Some(&all_defaults_plus_custom), online_env());
    let extra_id = row_id(&model, 2);
    let (model, actions) = model.apply(KeyboardBindingsEvent::ResetRow(extra_id), &mut ids);
    let second_reset = first_reset(&actions);
    assert_eq!(second_reset.default_binding.chord, NEW_THREAD_DEFAULT_CHORD);

    let error = error_with_reason(ErrorTag::InvalidRequest, "invalid-request", "denied");
    let (_, actions) = model.apply(
        KeyboardBindingsEvent::ResetReply {
            command_id: second_reset.command_id,
            result: Err(error),
        },
        &mut ids,
    );
    let notice = first_notice(&actions);
    assert_eq!(notice.id, texts::SAVE_REFUSED_NOTICE_ID);
    assert!(notice.text.contains("not reset"));
}

#[test]
fn b37_b38_e4_a14_conflict_warns_and_never_blocks_save() {
    let mut ids = id_source();
    let model = open_model(None, online_env());
    let first_id = row_id(&model, 0);

    let model = record_ctrl_key(model, first_id, "b", &mut ids);
    let conflict = model
        .row_conflict(&model.rows()[0])
        .expect("expected conflict with sidebar toggle");
    assert_eq!(conflict.action, SIDEBAR_SHOW_HIDE_ACTION);
    assert_eq!(conflict.chord, SIDEBAR_DEFAULT_CHORD);
    assert!(model.row_can_save(&model.rows()[0]));

    let (_, actions) = model.apply(KeyboardBindingsEvent::SaveRow(first_id), &mut ids);
    assert_eq!(first_save(&actions).binding.chord, "primary+b");
}

#[test]
fn b212_e6_a62_disconnect_cancels_recording_and_marks_in_flight_unknown() {
    let mut ids = id_source();
    let model = open_model(None, offline_env());
    assert!(!model.editable());
    assert!(model.connection_note().is_some());
    assert_eq!(model.read_only_note(), None);
    let first_id = row_id(&model, 0);

    let (model, actions) = model.apply(KeyboardBindingsEvent::StartRecording(first_id), &mut ids);
    assert!(actions.is_empty());
    assert!(!model.is_recording());
    let (model, actions) = model.apply(KeyboardBindingsEvent::ClearChord(first_id), &mut ids);
    assert!(actions.is_empty());
    assert!(!model.rows()[0].is_empty_chord());

    let model = open_model(None, online_env());
    let first_id = row_id(&model, 0);
    let (model, _) = model.apply(KeyboardBindingsEvent::StartRecording(first_id), &mut ids);
    let (model, actions) = model.apply(KeyboardBindingsEvent::Environment(offline_env()), &mut ids);
    assert!(actions.is_empty());
    assert!(!model.is_recording());
    assert_eq!(model.rows()[0].draft_chord, NEW_THREAD_DEFAULT_CHORD);

    let (model, actions) = model.apply(KeyboardBindingsEvent::Environment(online_env()), &mut ids);
    assert!(actions.is_empty());
    let model = record_ctrl_key(model, first_id, "k", &mut ids);
    let (model, actions) = model.apply(KeyboardBindingsEvent::SaveRow(first_id), &mut ids);
    let _ = first_save(&actions);
    assert!(model.save_in_flight());

    let (model, actions) = model.apply(KeyboardBindingsEvent::Environment(offline_env()), &mut ids);
    let notice = first_notice(&actions);
    assert_eq!(notice.id, texts::SAVE_UNKNOWN_NOTICE_ID);
    assert_eq!(notice.kind, NoticeKind::Error);
    assert_eq!(notice.text, texts::SAVE_UNKNOWN_NOTICE);
    assert!(!model.save_in_flight());
}

#[test]
fn e5_a18_missing_update_scope_shows_read_only_and_disables_edits() {
    let mut ids = id_source();
    let model = open_model(None, read_only_env());
    assert!(!model.editable());
    assert_eq!(model.connection_note(), None);
    assert_eq!(model.read_only_note(), Some(texts::READ_ONLY_NOTE));
    let first_id = row_id(&model, 0);

    let (model, actions) = model.apply(KeyboardBindingsEvent::StartRecording(first_id), &mut ids);
    assert!(actions.is_empty());
    assert!(!model.is_recording());
    let (model, actions) = model.apply(KeyboardBindingsEvent::ClearChord(first_id), &mut ids);
    assert!(actions.is_empty());
    assert!(!model.rows()[0].is_empty_chord());

    let model = open_model(None, online_env());
    let first_id = row_id(&model, 0);
    let model = record_ctrl_key(model, first_id, "k", &mut ids);
    let (model, _) = model.apply(
        KeyboardBindingsEvent::Environment(read_only_env()),
        &mut ids,
    );
    assert!(!model.is_recording());
    assert_eq!(model.rows()[0].draft_chord, NEW_THREAD_DEFAULT_CHORD);
    assert!(!model.rows()[0].is_dirty());
}

#[test]
fn server_bindings_update_preserves_dirty_and_recording_rows() {
    let mut ids = id_source();
    let cond = Some(NEW_THREAD_DEFAULT_CONDITION);
    let model = open_model(None, online_env());
    let first_id = row_id(&model, 0);
    let second_id = row_id(&model, 1);

    let model = record_ctrl_key(model, first_id, "k", &mut ids);
    let (model, _) = model.apply(KeyboardBindingsEvent::StartRecording(second_id), &mut ids);

    let newer = KeyboardBindings {
        effective: vec![
            app_rule(SIDEBAR_SHOW_HIDE_ACTION, SIDEBAR_DEFAULT_CHORD, None),
            app_rule(NEW_THREAD_ACTION, "primary+m", cond),
            app_rule(NEW_THREAD_ACTION, "primary+alt+o", cond),
        ],
        problems: vec![KeyboardBindingProblem {
            kind: "unreadable-rule".to_string(),
            place: 0,
            message: "ignored".to_string(),
        }],
    };
    let (model, _) = model.apply(KeyboardBindingsEvent::ServerBindings(Some(newer)), &mut ids);
    assert_eq!(model.rows()[0].id, first_id);
    assert_eq!(model.rows()[0].stored.chord, "primary+m");
    assert_eq!(model.rows()[0].draft_chord, "primary+k");
    assert_eq!(model.rows()[1].id, second_id);
    assert_eq!(model.rows()[1].stored.chord, "primary+alt+o");
    assert!(model.rows()[1].recording);

    let (model, _) = model.apply(
        KeyboardBindingsEvent::RecordKey(key_input("j", ctrl(), false)),
        &mut ids,
    );
    let (model, actions) = model.apply(KeyboardBindingsEvent::SaveRow(first_id), &mut ids);
    let request = first_save(&actions);

    let reply = binding_reply(
        vec![
            wire_rule(NEW_THREAD_ACTION, "primary+alt+o", cond),
            wire_rule(NEW_THREAD_ACTION, "primary+k", cond),
        ],
        Vec::new(),
    );
    let (model, _) = model.apply(
        KeyboardBindingsEvent::SaveReply {
            command_id: request.command_id,
            result: Ok(reply),
        },
        &mut ids,
    );
    assert_eq!(model.rows()[0].id, second_id);
    assert_eq!(model.rows()[0].draft_chord, "primary+j");
    assert!(model.rows()[0].is_dirty());
    assert_eq!(model.rows()[1].id, first_id);
    assert_eq!(model.rows()[1].draft_chord, "primary+k");
    assert!(!model.rows()[1].is_dirty());
}

#[test]
fn b215_a64_leave_discards_unsaved_draft_and_cancels_recording() {
    let mut ids = id_source();
    let model = open_model(None, online_env());
    let first_id = row_id(&model, 0);

    let model = record_ctrl_key(model, first_id, "k", &mut ids);
    let (model, _) = model.apply(KeyboardBindingsEvent::StartRecording(first_id), &mut ids);
    let (model, actions) = model.apply(KeyboardBindingsEvent::Leave, &mut ids);
    assert!(actions.is_empty());
    assert!(!model.is_open());
    assert!(!model.is_recording());
    assert_eq!(model.rows()[0].draft_chord, NEW_THREAD_DEFAULT_CHORD);
    assert!(!model.rows()[0].is_dirty());

    let (model, actions) = model.apply(KeyboardBindingsEvent::StartRecording(first_id), &mut ids);
    assert!(actions.is_empty());
    assert!(!model.is_recording());

    let (model, _) = model.apply(KeyboardBindingsEvent::Open, &mut ids);
    assert!(model.is_open());
    assert_eq!(model.rows()[0].draft_chord, NEW_THREAD_DEFAULT_CHORD);
}
