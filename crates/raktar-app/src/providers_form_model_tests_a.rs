use super::*;

#[test]
fn b209_variable_name_rule_trims_and_checks_spec_06() {
    assert_eq!(
        check_variable_name("  FOO_1 \u{FEFF}"),
        Ok("FOO_1".to_string())
    );
    assert_eq!(check_variable_name("_A9"), Ok("_A9".to_string()));
    assert_eq!(check_variable_name("   "), Err(VariableNameIssue::Empty));
    assert_eq!(
        check_variable_name("1ABC"),
        Err(VariableNameIssue::BadCharacter)
    );
    assert_eq!(
        check_variable_name("A-B"),
        Err(VariableNameIssue::BadCharacter)
    );
    assert_eq!(
        check_variable_name("\u{0085}FOO"),
        Err(VariableNameIssue::BadCharacter)
    );
    let ok = format!("A{}", "b".repeat(127));
    assert_eq!(check_variable_name(&ok), Ok(ok));
    let too_long = format!("A{}", "b".repeat(128));
    assert_eq!(
        check_variable_name(&too_long),
        Err(VariableNameIssue::TooLong)
    );
    let emoji = format!("A{}", "😀".repeat(64));
    assert_eq!(check_variable_name(&emoji), Err(VariableNameIssue::TooLong));
}

#[test]
fn b206_b207_text_field_saves_once_on_submit_and_not_when_unchanged() {
    let model = open_model(stored());
    let mut ids = source();
    let (model, actions) = run(model, ProvidersEvent::DisplayNameSubmitted, &mut ids);
    assert!(actions.is_empty());
    let (model, _) = run(
        model,
        ProvidersEvent::DisplayNameChanged("New".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::DisplayNameSubmitted, &mut ids);
    let request = first_save(&actions);
    assert_eq!(request.input.display_name.as_deref(), Some("New"));
    assert_eq!(request.input.executable, "old");
    assert_eq!(
        request.input.environment_variables,
        vec![
            ClientVariable::plain("API", "v1"),
            ClientVariable::redacted("TOKEN")
        ]
    );
    let (model, again) = run(model, ProvidersEvent::DisplayNameSubmitted, &mut ids);
    assert!(again.is_empty());
    let (model, _) = run(
        model,
        ok_reply(&request.command_id, &request.input),
        &mut ids,
    );
    assert_eq!(model.stored().display_name.as_deref(), Some("New"));
    let (_, unchanged) = run(model, ProvidersEvent::DisplayNameSubmitted, &mut ids);
    assert!(unchanged.is_empty());
}

#[test]
fn a60_b209_other_field_save_uses_stored_variables_with_invalid_row() {
    let model = open_model(stored());
    let mut ids = source();
    let (model, actions) = run(model, ProvidersEvent::VariableAdded, &mut ids);
    assert!(actions.is_empty());
    let new_id = model.variables().last().map(|row| row.id).expect("row");
    let (model, _) = run(
        model,
        ProvidersEvent::VariableValueChanged(new_id, "secret".to_string()),
        &mut ids,
    );
    let (model, _) = run(
        model,
        ProvidersEvent::ExecutableChanged("next".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::ExecutableSubmitted, &mut ids);
    let request = first_save(&actions);
    assert_eq!(request.input.executable, "next");
    assert_eq!(
        request.input.environment_variables,
        vec![
            ClientVariable::plain("API", "v1"),
            ClientVariable::redacted("TOKEN")
        ]
    );
    let _ = model;
}

#[test]
fn a60_b209_invalid_variable_row_blocks_variables_and_marks_name() {
    let model = open_model(stored());
    let mut ids = source();
    let (model, _) = run(model, ProvidersEvent::VariableAdded, &mut ids);
    let new_id = model.variables().last().map(|row| row.id).expect("row");
    let (model, _) = run(
        model,
        ProvidersEvent::VariableValueChanged(new_id, "secret".to_string()),
        &mut ids,
    );
    let (model, _) = run(
        model,
        ProvidersEvent::VariableValueSubmitted(new_id),
        &mut ids,
    );
    assert_eq!(
        model.variables().last().and_then(|row| row.name_mark),
        Some(VariableNameIssue::Empty)
    );
    let first_id = model.variables().first().map(|row| row.id).expect("row");
    let (model, _) = run(
        model,
        ProvidersEvent::VariableValueChanged(first_id, "v2".to_string()),
        &mut ids,
    );
    let (model, actions) = run(
        model,
        ProvidersEvent::VariableValueSubmitted(first_id),
        &mut ids,
    );
    assert!(actions.is_empty());
    let (_, actions) = run(model, ProvidersEvent::VariableRemoved(new_id), &mut ids);
    assert_eq!(
        first_save(&actions).input.environment_variables,
        vec![
            ClientVariable::plain("API", "v2"),
            ClientVariable::redacted("TOKEN")
        ]
    );
}

#[test]
fn b208_a60_argument_rows_keep_ids_through_middle_removal_and_reply() {
    let mut settings = stored();
    settings.arguments = vec!["a".to_string(), "b".to_string(), "c".to_string()];
    let model = open_model(settings);
    let mut ids = source();
    let start: Vec<RowId> = model.arguments().iter().map(|row| row.id).collect();
    let middle = start[1];
    let (model, _) = run(
        model,
        ProvidersEvent::ArgumentChanged(middle, "B".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::ArgumentSubmitted(middle), &mut ids);
    let request = first_save(&actions);
    assert_eq!(request.input.arguments, vec!["a", "B", "c"]);
    let (model, _) = run(
        model,
        ok_reply(&request.command_id, &request.input),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::ArgumentRemoved(middle), &mut ids);
    let request = first_save(&actions);
    assert_eq!(request.input.arguments, vec!["a", "c"]);
    let remaining: Vec<RowId> = model.arguments().iter().map(|row| row.id).collect();
    assert_eq!(remaining, vec![start[0], start[2]]);
    let (model, _) = run(
        model,
        ok_reply(&request.command_id, &request.input),
        &mut ids,
    );
    let after: Vec<(RowId, String)> = model
        .arguments()
        .iter()
        .map(|row| (row.id, row.text.clone()))
        .collect();
    assert_eq!(
        after,
        vec![(start[0], "a".to_string()), (start[2], "c".to_string())]
    );
}

#[test]
fn b209_variable_rows_keep_ids_after_saved_removal_and_reply() {
    let model = open_model(stored());
    let mut ids = source();
    let api_id = model.variables()[0].id;
    let token_id = model.variables()[1].id;
    let (model, _) = run(model, ProvidersEvent::VariableAdded, &mut ids);
    let third_id = model.variables()[2].id;
    let (model, _) = run(
        model,
        ProvidersEvent::VariableNameChanged(third_id, "THIRD".to_string()),
        &mut ids,
    );
    let (model, _) = run(
        model,
        ProvidersEvent::VariableValueChanged(third_id, "x".to_string()),
        &mut ids,
    );
    let (model, actions) = run(
        model,
        ProvidersEvent::VariableValueSubmitted(third_id),
        &mut ids,
    );
    let request = first_save(&actions);
    let (model, _) = run(
        model,
        ok_reply(&request.command_id, &request.input),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::VariableRemoved(token_id), &mut ids);
    let request = first_save(&actions);
    assert_eq!(
        request.input.environment_variables,
        vec![
            ClientVariable::plain("API", "v1"),
            ClientVariable::redacted("THIRD")
        ]
    );
    let (model, _) = run(
        model,
        ok_reply(&request.command_id, &request.input),
        &mut ids,
    );
    let kept: Vec<RowId> = model.variables().iter().map(|row| row.id).collect();
    assert_eq!(kept, vec![api_id, third_id]);
}

#[test]
fn b209_untouched_new_variable_row_is_not_saved_and_keeps_id() {
    let model = open_model(stored());
    let mut ids = source();
    let api_id = model.variables()[0].id;
    let token_id = model.variables()[1].id;
    let (model, actions) = run(model, ProvidersEvent::VariableAdded, &mut ids);
    assert!(actions.is_empty());
    let new_id = model.variables()[2].id;
    let (model, actions) = run(model, ProvidersEvent::VariableRemoved(token_id), &mut ids);
    let request = first_save(&actions);
    assert_eq!(
        request.input.environment_variables,
        vec![ClientVariable::plain("API", "v1")]
    );
    let ids_now: Vec<RowId> = model.variables().iter().map(|row| row.id).collect();
    assert_eq!(ids_now, vec![api_id, new_id]);
    let (model, _) = run(
        model,
        ok_reply(&request.command_id, &request.input),
        &mut ids,
    );
    let kept: Vec<RowId> = model.variables().iter().map(|row| row.id).collect();
    assert_eq!(kept, vec![api_id, new_id]);
}

#[test]
fn b200_b211_redacted_variable_locks_identity_and_hides_value() {
    let model = open_model(stored());
    let mut ids = source();
    let token_id = model.variables()[1].id;
    assert!(variable_identity_locked(&model.variables()[1]));
    let (model, _) = run(
        model,
        ProvidersEvent::VariableNameChanged(token_id, "RENAMED".to_string()),
        &mut ids,
    );
    assert_eq!(model.variables()[1].name, "TOKEN");
    let (model, _) = run(
        model,
        ProvidersEvent::VariableSensitiveToggled(token_id, false),
        &mut ids,
    );
    assert!(model.variables()[1].sensitive);
    let (model, _) = run(
        model,
        ProvidersEvent::VariableValueChanged(token_id, "super-secret".to_string()),
        &mut ids,
    );
    assert!(!format!("{:?}", model.variables()[1]).contains("super-secret"));
    assert!(!variable_identity_locked(&model.variables()[1]));
}

#[test]
fn b200_b211_new_value_allows_rename_and_reply_redacts_again() {
    let model = open_model(stored());
    let mut ids = source();
    let token_id = model.variables()[1].id;
    let (model, _) = run(
        model,
        ProvidersEvent::VariableValueChanged(token_id, "super-secret".to_string()),
        &mut ids,
    );
    let (model, _) = run(
        model,
        ProvidersEvent::VariableNameChanged(token_id, "NEW_NAME".to_string()),
        &mut ids,
    );
    let (model, actions) = run(
        model,
        ProvidersEvent::VariableNameSubmitted(token_id),
        &mut ids,
    );
    let request = first_save(&actions);
    assert_eq!(
        request.input.environment_variables[1],
        ClientVariable::sensitive("NEW_NAME", "super-secret")
    );
    assert!(!format!("{actions:?}").contains("super-secret"));
    let (model, _) = run(
        model,
        ok_reply(&request.command_id, &request.input),
        &mut ids,
    );
    let row = &model.variables()[1];
    assert_eq!(row.name, "NEW_NAME");
    assert!(row.sensitive && row.redacted && row.value.is_empty());
    assert_eq!(row.id, token_id);
}

#[test]
fn b200_typed_value_allows_sensitive_flag_to_go_away() {
    let model = open_model(stored());
    let mut ids = source();
    let token_id = model.variables()[1].id;
    let (model, _) = run(
        model,
        ProvidersEvent::VariableValueChanged(token_id, "another".to_string()),
        &mut ids,
    );
    let (model, actions) = run(
        model,
        ProvidersEvent::VariableSensitiveToggled(token_id, false),
        &mut ids,
    );
    let request = first_save(&actions);
    assert_eq!(
        request.input.environment_variables[1],
        ClientVariable::plain("TOKEN", "another")
    );
    assert_eq!(model.variables()[1].value, "another");
}

#[test]
fn b207_switch_saves_at_once_and_quick_presses_end_at_last_state() {
    let model = open_model(stored());
    let mut ids = source();
    let (model, actions) = run(model, ProvidersEvent::SwitchToggled(false), &mut ids);
    let first = first_save(&actions);
    assert!(!first.input.enabled);
    let (model, during) = run(model, ProvidersEvent::SwitchToggled(true), &mut ids);
    assert!(during.is_empty());
    let (model, after) = run(model, ok_reply(&first.command_id, &first.input), &mut ids);
    let second = first_save(&after);
    assert!(second.input.enabled);
    assert!(!model.stored().enabled);
    let (model, _) = run(model, ok_reply(&second.command_id, &second.input), &mut ids);
    assert!(model.stored().enabled);
    let (_, no_more) = run(model, ProvidersEvent::SwitchToggled(true), &mut ids);
    assert!(no_more.is_empty());
}

#[test]
fn b207_changes_during_save_wait_and_use_newest_stored_settings() {
    let model = open_model(stored());
    let mut ids = source();
    let (model, actions) = run(model, ProvidersEvent::SwitchToggled(false), &mut ids);
    let first = first_save(&actions);
    let (model, _) = run(
        model,
        ProvidersEvent::ExecutableChanged("new".to_string()),
        &mut ids,
    );
    let (model, during) = run(model, ProvidersEvent::ExecutableSubmitted, &mut ids);
    assert!(during.is_empty());
    let (model, live) = run(
        model,
        ProvidersEvent::StoredSettings(stored_with_enabled(false)),
        &mut ids,
    );
    assert!(live.is_empty());
    let (model, after) = run(model, ok_reply(&first.command_id, &first.input), &mut ids);
    let second = first_save(&after);
    assert!(!second.input.enabled);
    assert_eq!(second.input.executable, "new");
    assert!(!model.stored().enabled);
}

#[test]
fn b207_text_field_saves_on_enter_and_focus_out_only_once() {
    let model = open_model(stored());
    let mut ids = source();
    let (model, _) = run(
        model,
        ProvidersEvent::ExecutableChanged("new".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::ExecutableSubmitted, &mut ids);
    let request = first_save(&actions);
    assert_eq!(request.input.executable, "new");
    let (model, again) = run(model, ProvidersEvent::ExecutableSubmitted, &mut ids);
    assert!(again.is_empty());
    let (_, after_reply) = run(
        model,
        ok_reply(&request.command_id, &request.input),
        &mut ids,
    );
    assert!(after_reply.is_empty());
}

#[test]
fn b207_live_update_keeps_typed_text_and_updates_unedited_field() {
    let model = open_model(stored());
    let mut ids = source();
    let (model, _) = run(
        model,
        ProvidersEvent::ExecutableChanged("typed".to_string()),
        &mut ids,
    );
    let mut live = stored();
    live.display_name = Some("Other".to_string());
    live.executable = "other".to_string();
    live.enabled = false;
    let (model, actions) = run(model, ProvidersEvent::StoredSettings(live), &mut ids);
    assert!(actions.is_empty());
    assert_eq!(model.draft().executable, "typed");
    assert_eq!(model.draft().display_name, "Other");
    assert!(!model.draft().enabled);
}

#[test]
fn b207_reply_before_live_update_and_live_update_before_reply_emit_no_extra_save() {
    let model = open_model(stored());
    let mut ids = source();
    let (model, actions) = run(model, ProvidersEvent::SwitchToggled(false), &mut ids);
    let first = first_save(&actions);
    let (model, after_reply) = run(model, ok_reply(&first.command_id, &first.input), &mut ids);
    assert!(after_reply.is_empty());
    let (model, after_live) = run(
        model,
        ProvidersEvent::StoredSettings(stored_with_enabled(false)),
        &mut ids,
    );
    assert!(after_live.is_empty());
    assert!(!model.stored().enabled);
    assert!(!model.draft().enabled);
}

fn live_before_reply() -> Vec<ProviderAction> {
    let model = open_model(stored());
    let mut ids = source();
    let (model, actions) = run(model, ProvidersEvent::SwitchToggled(false), &mut ids);
    let first = first_save(&actions);
    let (model, live) = run(
        model,
        ProvidersEvent::StoredSettings(stored_with_enabled(false)),
        &mut ids,
    );
    assert!(live.is_empty());
    let (model, after) = run(model, ok_reply(&first.command_id, &first.input), &mut ids);
    assert!(!model.stored().enabled);
    after
}

#[test]
fn b207_live_update_before_reply_emits_no_extra_save() {
    assert!(live_before_reply().is_empty());
}
