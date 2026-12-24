use super::*;

#[test]
fn e28_refusal_keeps_newer_submitted_text_change_and_sends_it() {
    let model = open_model(stored());
    let mut ids = source();
    let (model, _) = run(
        model,
        ProvidersEvent::ExecutableChanged("a".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::ExecutableSubmitted, &mut ids);
    let first = first_save(&actions);
    let (model, _) = run(
        model,
        ProvidersEvent::ExecutableChanged("b".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::ExecutableSubmitted, &mut ids);
    assert!(actions.is_empty());
    let (model, actions) = run(
        model,
        refused_reply(&first.command_id, invalid_refusal()),
        &mut ids,
    );
    let second = first_save(&actions);
    assert_eq!(second.input.executable, "b");
    assert_eq!(model.draft().executable, "b");
    let (model, _) = run(model, ok_reply(&second.command_id, &second.input), &mut ids);
    assert_eq!(model.stored().executable, "b");
}

#[test]
fn e28_refusal_keeps_newer_unsent_text_change_and_leave_saves_it() {
    let model = open_model(stored());
    let mut ids = source();
    let (model, _) = run(
        model,
        ProvidersEvent::ExecutableChanged("a".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::ExecutableSubmitted, &mut ids);
    let first = first_save(&actions);
    let (model, _) = run(
        model,
        ProvidersEvent::ExecutableChanged("b".to_string()),
        &mut ids,
    );
    let (model, actions) = run(
        model,
        refused_reply(&first.command_id, invalid_refusal()),
        &mut ids,
    );
    assert!(!has_save(&actions));
    assert_eq!(model.draft().executable, "b");
    let (_, actions) = run(model, ProvidersEvent::Leave, &mut ids);
    assert_eq!(first_save(&actions).input.executable, "b");
}

#[test]
fn e28_refusal_keeps_newer_submitted_argument_change_and_sends_it() {
    let model = open_model(stored());
    let mut ids = source();
    let id = model.arguments()[0].id;
    let (model, _) = run(
        model,
        ProvidersEvent::ArgumentChanged(id, "a".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::ArgumentSubmitted(id), &mut ids);
    let first = first_save(&actions);
    let (model, _) = run(
        model,
        ProvidersEvent::ArgumentChanged(id, "b".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::ArgumentSubmitted(id), &mut ids);
    assert!(actions.is_empty());
    let (model, actions) = run(
        model,
        refused_reply(&first.command_id, invalid_refusal()),
        &mut ids,
    );
    let second = first_save(&actions);
    assert_eq!(second.input.arguments, vec!["b"]);
    assert_eq!(model.arguments()[0].text, "b");
}

#[test]
fn e28_refusal_keeps_newer_unsent_argument_change_and_leave_saves_it() {
    let model = open_model(stored());
    let mut ids = source();
    let id = model.arguments()[0].id;
    let (model, _) = run(
        model,
        ProvidersEvent::ArgumentChanged(id, "a".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::ArgumentSubmitted(id), &mut ids);
    let first = first_save(&actions);
    let (model, _) = run(
        model,
        ProvidersEvent::ArgumentChanged(id, "b".to_string()),
        &mut ids,
    );
    let (model, actions) = run(
        model,
        refused_reply(&first.command_id, invalid_refusal()),
        &mut ids,
    );
    assert!(!has_save(&actions));
    assert_eq!(model.arguments()[0].text, "b");
    let (_, actions) = run(model, ProvidersEvent::Leave, &mut ids);
    assert_eq!(first_save(&actions).input.arguments, vec!["b"]);
}

#[test]
fn e28_refusal_keeps_newer_submitted_variable_change_and_sends_it() {
    let model = open_model(stored());
    let mut ids = source();
    let id = model.variables()[0].id;
    let (model, _) = run(
        model,
        ProvidersEvent::VariableValueChanged(id, "a".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::VariableValueSubmitted(id), &mut ids);
    let first = first_save(&actions);
    let (model, _) = run(
        model,
        ProvidersEvent::VariableValueChanged(id, "b".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::VariableValueSubmitted(id), &mut ids);
    assert!(actions.is_empty());
    let (model, actions) = run(
        model,
        refused_reply(&first.command_id, invalid_refusal()),
        &mut ids,
    );
    let second = first_save(&actions);
    assert_eq!(
        second.input.environment_variables,
        vec![
            ClientVariable::plain("API", "b"),
            ClientVariable::redacted("TOKEN")
        ]
    );
    assert_eq!(model.variables()[0].value, "b");
}

#[test]
fn e28_refusal_keeps_newer_unsent_variable_change_and_leave_saves_it() {
    let model = open_model(stored());
    let mut ids = source();
    let id = model.variables()[0].id;
    let (model, _) = run(
        model,
        ProvidersEvent::VariableValueChanged(id, "a".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::VariableValueSubmitted(id), &mut ids);
    let first = first_save(&actions);
    let (model, _) = run(
        model,
        ProvidersEvent::VariableValueChanged(id, "b".to_string()),
        &mut ids,
    );
    let (model, actions) = run(
        model,
        refused_reply(&first.command_id, invalid_refusal()),
        &mut ids,
    );
    assert!(!has_save(&actions));
    assert_eq!(model.variables()[0].value, "b");
    let (_, actions) = run(model, ProvidersEvent::Leave, &mut ids);
    assert_eq!(
        first_save(&actions).input.environment_variables,
        vec![
            ClientVariable::plain("API", "b"),
            ClientVariable::redacted("TOKEN")
        ]
    );
}

#[test]
fn e28_a70_leave_does_not_resend_refused_argument_list() {
    let model = open_model(stored());
    let mut ids = source();
    let id = model.arguments()[0].id;
    let (model, _) = run(
        model,
        ProvidersEvent::ArgumentChanged(id, "refused".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::ArgumentSubmitted(id), &mut ids);
    let first = first_save(&actions);
    let (model, _) = run(
        model,
        refused_reply(&first.command_id, invalid_refusal()),
        &mut ids,
    );
    assert!(model.argument_note().is_some());
    let (model, actions) = run(model, ProvidersEvent::Leave, &mut ids);
    assert!(actions.is_empty());
    assert_eq!(model.stored().arguments, vec!["--one"]);
    let (model, _) = run(model, ProvidersEvent::Open, &mut ids);
    assert_eq!(model.arguments()[0].text, "--one");
    assert!(model.argument_note().is_none());
}

#[test]
fn e28_a70_leave_does_not_resend_refused_variable_list() {
    let model = open_model(stored());
    let mut ids = source();
    let id = model.variables()[0].id;
    let (model, _) = run(
        model,
        ProvidersEvent::VariableValueChanged(id, "refused".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::VariableValueSubmitted(id), &mut ids);
    let first = first_save(&actions);
    let (model, _) = run(
        model,
        refused_reply(&first.command_id, invalid_refusal()),
        &mut ids,
    );
    assert!(model.variable_note().is_some());
    let (model, actions) = run(model, ProvidersEvent::Leave, &mut ids);
    assert!(actions.is_empty());
    assert_eq!(
        model.stored().environment_variables[0].value.as_deref(),
        Some("v1")
    );
    let (model, _) = run(model, ProvidersEvent::Open, &mut ids);
    assert_eq!(model.variables()[0].value, "v1");
    assert!(model.variable_note().is_none());
}

#[test]
fn e28_a70_leave_saves_unsent_field_and_not_refused_list() {
    let model = open_model(stored());
    let mut ids = source();
    let id = model.arguments()[0].id;
    let (model, _) = run(
        model,
        ProvidersEvent::ArgumentChanged(id, "refused".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::ArgumentSubmitted(id), &mut ids);
    let first = first_save(&actions);
    let (model, _) = run(
        model,
        refused_reply(&first.command_id, invalid_refusal()),
        &mut ids,
    );
    let (model, _) = run(
        model,
        ProvidersEvent::ExecutableChanged("new".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::Leave, &mut ids);
    let save = first_save(&actions);
    assert_eq!(save.input.executable, "new");
    assert_eq!(save.input.arguments, vec!["--one"]);
    assert_eq!(model.stored().arguments, vec!["--one"]);
}

#[test]
fn e28_a61_scope_denied_shows_words_for_the_missing_right() {
    let account = server_refusal(
        ErrorTag::ScopeDenied,
        None,
        Some(Scope::ProvidersConfigure),
        "scope denied",
    );
    let model = open_model(stored());
    let mut ids = source();
    let (model, actions) = run(model, ProvidersEvent::SwitchToggled(false), &mut ids);
    let request = first_save(&actions);
    let (model, refused) = run(model, refused_reply(&request.command_id, account), &mut ids);
    let text = first_notice(&refused).text;
    assert!(text.contains("This connection cannot change the local agent settings."));
    assert!(!text.contains("scope denied"));
    let check = server_refusal(
        ErrorTag::ScopeDenied,
        None,
        Some(Scope::StateOperate),
        "scope denied",
    );
    let (model, actions) = run(model, ProvidersEvent::CheckPressed, &mut ids);
    let command_id = match actions.first() {
        Some(ProviderAction::Check(request)) => request.command_id.clone(),
        _ => panic!("expected check action"),
    };
    let (_, actions) = run(
        model,
        ProvidersEvent::CheckReply {
            command_id,
            result: Err(check),
        },
        &mut ids,
    );
    assert!(
        first_notice(&actions)
            .text
            .contains("This connection cannot run a check.")
    );
}

#[test]
fn b208_b209_live_update_rebuilds_unedited_rows_and_keeps_ids() {
    let mut settings = stored();
    settings.arguments = vec!["a".to_string(), "b".to_string(), "c".to_string()];
    let model = open_model(settings.clone());
    let mut ids = source();
    let before: Vec<RowId> = model.arguments().iter().map(|row| row.id).collect();
    let mut updated = settings;
    updated.arguments = vec!["a".to_string(), "c".to_string()];
    updated.environment_variables = vec![plain("API", "v9"), redacted("TOKEN")];
    let (model, actions) = run(model, ProvidersEvent::StoredSettings(updated), &mut ids);
    assert!(actions.is_empty());
    let after: Vec<(RowId, String)> = model
        .arguments()
        .iter()
        .map(|row| (row.id, row.text.clone()))
        .collect();
    assert_eq!(
        after,
        vec![(before[0], "a".to_string()), (before[2], "c".to_string())]
    );
    assert_eq!(model.variables()[0].value, "v9");
}

#[test]
fn e28_refusal_reverts_switch_and_text_and_uses_typed_reason() {
    let model = open_model(stored());
    let mut ids = source();
    let (model, actions) = run(model, ProvidersEvent::SwitchToggled(false), &mut ids);
    let request = first_save(&actions);
    let (model, refused) = run(
        model,
        refused_reply(&request.command_id, invalid_refusal()),
        &mut ids,
    );
    let notice = first_notice(&refused);
    assert!(
        notice
            .text
            .contains("a value of the local agent settings is not valid")
    );
    assert!(!notice.text.contains("server secret text"));
    assert!(model.draft().enabled);
    let (model, _) = run(
        model,
        ProvidersEvent::ExecutableChanged("new".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::ExecutableSubmitted, &mut ids);
    let request = first_save(&actions);
    let (model, _) = run(
        model,
        refused_reply(&request.command_id, invalid_refusal()),
        &mut ids,
    );
    assert_eq!(model.draft().executable, "old");
}

#[test]
fn e28_refusal_keeps_lists_and_uses_separate_notes() {
    let model = open_model(stored());
    let mut ids = source();
    let (model, actions) = run(model, ProvidersEvent::ArgumentAdded, &mut ids);
    let request = first_save(&actions);
    let (model, _) = run(
        model,
        refused_reply(&request.command_id, invalid_refusal()),
        &mut ids,
    );
    assert_eq!(model.arguments().len(), 2);
    assert!(model.argument_note().is_some());
    assert!(model.variable_note().is_none());
    let api_id = model.variables()[0].id;
    let (model, _) = run(
        model,
        ProvidersEvent::VariableValueChanged(api_id, "v2".to_string()),
        &mut ids,
    );
    let (model, actions) = run(
        model,
        ProvidersEvent::VariableValueSubmitted(api_id),
        &mut ids,
    );
    let request = first_save(&actions);
    let (model, _) = run(
        model,
        refused_reply(&request.command_id, invalid_refusal()),
        &mut ids,
    );
    assert_eq!(model.variables()[0].value, "v2");
    assert!(model.variable_note().is_some());
    assert!(model.argument_note().is_some());
    let _ = model;
}

#[test]
fn e28_refused_list_does_not_ride_with_another_save() {
    let model = open_model(stored());
    let mut ids = source();
    let api_id = model.variables()[0].id;
    let (model, _) = run(
        model,
        ProvidersEvent::VariableValueChanged(api_id, "v2".to_string()),
        &mut ids,
    );
    let (model, actions) = run(
        model,
        ProvidersEvent::VariableValueSubmitted(api_id),
        &mut ids,
    );
    let request = first_save(&actions);
    let (model, _) = run(
        model,
        refused_reply(&request.command_id, invalid_refusal()),
        &mut ids,
    );
    assert!(model.variable_note().is_some());
    let (model, actions) = run(model, ProvidersEvent::ArgumentAdded, &mut ids);
    let request = first_save(&actions);
    assert_eq!(
        request.input.environment_variables,
        vec![
            ClientVariable::plain("API", "v1"),
            ClientVariable::redacted("TOKEN")
        ]
    );
    let (model, _) = run(
        model,
        ok_reply(&request.command_id, &request.input),
        &mut ids,
    );
    assert!(model.argument_note().is_none());
    assert!(model.variable_note().is_some());
    let _ = model;
}

#[test]
fn e28_variable_note_clears_when_server_accepts_this_list() {
    let model = open_model(stored());
    let mut ids = source();
    let api_id = model.variables()[0].id;
    let (model, _) = run(
        model,
        ProvidersEvent::VariableValueChanged(api_id, "v2".to_string()),
        &mut ids,
    );
    let (model, actions) = run(
        model,
        ProvidersEvent::VariableValueSubmitted(api_id),
        &mut ids,
    );
    let request = first_save(&actions);
    let (model, _) = run(
        model,
        refused_reply(&request.command_id, invalid_refusal()),
        &mut ids,
    );
    assert!(model.variable_note().is_some());
    let (model, actions) = run(
        model,
        ProvidersEvent::VariableValueSubmitted(api_id),
        &mut ids,
    );
    let request = first_save(&actions);
    let (model, _) = run(
        model,
        ok_reply(&request.command_id, &request.input),
        &mut ids,
    );
    assert!(model.variable_note().is_none());
    assert_eq!(
        model.stored().environment_variables[0].value.as_deref(),
        Some("v2")
    );
}

#[test]
fn e28_a70_leave_saves_changed_field_and_refusal_shows_notice_over_view() {
    let model = open_model(stored());
    let mut ids = source();
    let (model, _) = run(
        model,
        ProvidersEvent::ExecutableChanged("new".to_string()),
        &mut ids,
    );
    let (model, actions) = run(model, ProvidersEvent::Leave, &mut ids);
    let request = first_save(&actions);
    assert_eq!(request.input.executable, "new");
    assert!(!model.is_open());
    assert_eq!(model.draft().executable, "old");
    let (model, refused) = run(
        model,
        refused_reply(&request.command_id, invalid_refusal()),
        &mut ids,
    );
    assert!(!first_notice(&refused).text.is_empty());
    assert!(model.argument_note().is_none());
    assert!(model.variable_note().is_none());
    let (model, _) = run(model, ProvidersEvent::Open, &mut ids);
    assert_eq!(model.draft().executable, "old");
}

#[test]
fn b207_leave_keeps_waiting_changes_for_after_in_flight_reply() {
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
    let (model, leave) = run(model, ProvidersEvent::Leave, &mut ids);
    assert!(leave.is_empty());
    let (model, after) = run(model, ok_reply(&first.command_id, &first.input), &mut ids);
    let second = first_save(&after);
    assert!(!second.input.enabled);
    assert_eq!(second.input.executable, "new");
    assert!(!model.stored().enabled);
}

#[test]
fn b212_e28_disconnect_notice_no_auto_retry_and_reconnect_shows_server_state() {
    let model = open_model(stored());
    let mut ids = source();
    let (model, _) = run(model, ProvidersEvent::SwitchToggled(false), &mut ids);
    let mut disconnected = env();
    disconnected.connected = false;
    let (model, actions) = run(model, ProvidersEvent::Environment(disconnected), &mut ids);
    assert_eq!(first_notice(&actions).text, page_texts::SAVE_UNKNOWN_NOTICE);
    assert!(model.draft().enabled);
    let (model, reconnected) = run(model, ProvidersEvent::Environment(env()), &mut ids);
    assert!(reconnected.is_empty());
    let mut server = stored();
    server.enabled = false;
    server.executable = "server".to_string();
    let (model, updates) = run(model, ProvidersEvent::StoredSettings(server), &mut ids);
    assert!(updates.is_empty());
    assert!(!model.draft().enabled);
    assert_eq!(model.draft().executable, "server");
}

#[test]
fn b212_typed_text_is_dropped_on_disconnect_and_never_goes_out_later() {
    let model = open_model(stored());
    let mut ids = source();
    let (model, _) = run(
        model,
        ProvidersEvent::ExecutableChanged("typed".to_string()),
        &mut ids,
    );
    let mut disconnected = env();
    disconnected.connected = false;
    let (model, actions) = run(model, ProvidersEvent::Environment(disconnected), &mut ids);
    assert!(actions.is_empty());
    let (model, _) = run(model, ProvidersEvent::Environment(env()), &mut ids);
    let (model, actions) = run(model, ProvidersEvent::StoredSettings(stored()), &mut ids);
    assert!(actions.is_empty());
    assert_eq!(model.draft().executable, "old");
}

#[test]
fn b210_b211_a61_scopes_disable_form_or_only_check_control() {
    let mut no_configure = env();
    no_configure.can_configure = false;
    let model = ProvidersFormModel::new(stored(), None, no_configure, 0);
    assert!(model.form_visible());
    assert_eq!(model.read_only_note(), Some(page_texts::READ_ONLY_NOTE));
    assert!(!model.editable());
    let mut ids = source();
    let (model, actions) = run(model, ProvidersEvent::SwitchToggled(false), &mut ids);
    assert!(actions.is_empty());
    assert!(model.draft().enabled);
    let (_, actions) = run(model, ProvidersEvent::CheckPressed, &mut ids);
    match actions.first() {
        Some(ProviderAction::Check(request)) => assert_eq!(request.provider_id, "local-acp"),
        other => panic!("expected check action, got {other:?}"),
    }
    let mut no_operate = env();
    no_operate.can_operate = false;
    let unreachable = ProvidersFormModel::new(stored(), None, no_operate, 0);
    assert!(!unreachable.check_enabled());
    let (_, actions) = run(unreachable, ProvidersEvent::CheckPressed, &mut ids);
    assert!(actions.is_empty());
    let mut disconnected = env();
    disconnected.connected = false;
    let model = ProvidersFormModel::new(stored(), None, disconnected, 0);
    assert!(!model.form_visible());
    let note = model.connection_note().expect("connection note");
    assert!(note.contains("Work"));
    assert_eq!(model.read_only_note(), None);
}

#[test]
fn b211_a61_check_control_uses_record_running_state_and_elapsed_time() {
    let initial = record(ProviderStatus::Ready, true, None);
    let model = ProvidersFormModel::new(stored(), Some(initial), env(), 0);
    let now = timestamp("2026-01-15T12:01:00Z");
    assert_eq!(model.checked_text(now), "Checked 1 minute ago");
    let mut ids = source();
    let (model, actions) = run(model, ProvidersEvent::CheckPressed, &mut ids);
    let command_id = match actions.first() {
        Some(ProviderAction::Check(request)) => request.command_id.clone(),
        other => panic!("expected check action, got {other:?}"),
    };
    assert!(model.check_running());
    assert!(!model.check_enabled());
    assert_eq!(model.check_label(), "Checking");
    let (model, again) = run(model, ProvidersEvent::CheckPressed, &mut ids);
    assert!(again.is_empty());
    let mut reply_record = record(ProviderStatus::Ready, true, None);
    reply_record.checked_at = "2026-01-15T12:00:30Z".to_string();
    let (model, _) = run(
        model,
        ProvidersEvent::CheckReply {
            command_id,
            result: Ok(CheckRequestReply {
                cursor: 2,
                provider_records: vec![reply_record],
            }),
        },
        &mut ids,
    );
    assert!(!model.check_running());
    assert_eq!(model.check_label(), "Check");
    assert_eq!(
        model.checked_text(timestamp("2026-01-15T12:01:00Z")),
        "Checked 30 seconds ago"
    );
    let (model, _) = run(
        model,
        ProvidersEvent::Record(Some(record(ProviderStatus::Warning, false, None))),
        &mut ids,
    );
    assert!(model.check_running());
    assert!(!model.check_enabled());
    let (model, _) = run(
        model,
        ProvidersEvent::Record(Some(record(ProviderStatus::Ready, true, None))),
        &mut ids,
    );
    assert!(!model.check_running());
}

#[test]
fn b211_check_reply_failure_shows_notice_and_enables_control_again() {
    let model = open_model(stored());
    let mut ids = source();
    let (model, actions) = run(model, ProvidersEvent::CheckPressed, &mut ids);
    let command_id = match actions.first() {
        Some(ProviderAction::Check(request)) => request.command_id.clone(),
        _ => panic!("expected check action"),
    };
    let (model, actions) = run(
        model,
        ProvidersEvent::CheckReply {
            command_id,
            result: Err(transport_error()),
        },
        &mut ids,
    );
    assert!(
        first_notice(&actions)
            .text
            .contains("the connection was lost")
    );
    assert!(!model.check_running());
    assert!(model.check_enabled());
}

#[test]
fn b237_a77_runs_in_flight_note_counts_only_local_agent_active_runs() {
    let threads = vec![
        thread("t1", "local-acp", Some("preparing")),
        thread("t2", "local-acp", Some("starting")),
        thread("thread-3", "local-acp", Some("running")),
        thread("t4", "local-acp", Some("queued")),
        thread("t5", "local-acp", Some("completed")),
        thread("t6", "other", Some("running")),
        thread("t7", "local-acp", None),
    ];
    let model = ProvidersFormModel::new(stored(), None, env(), 0);
    let mut ids = source();
    assert_eq!(model.runs_note(), None);
    let (model, _) = run(model, ProvidersEvent::Catalog(Arc::new(threads)), &mut ids);
    assert_eq!(model.runs_in_flight(), 3);
    assert_eq!(
        model.runs_note().as_deref(),
        Some("A change here ends 3 runs.")
    );
    let one = vec![thread("t1", "local-acp", Some("starting"))];
    let (model, _) = run(model, ProvidersEvent::Catalog(Arc::new(one)), &mut ids);
    assert_eq!(
        model.runs_note().as_deref(),
        Some("A change here ends 1 run.")
    );
    let (model, _) = run(
        model,
        ProvidersEvent::Catalog(Arc::new(Vec::new())),
        &mut ids,
    );
    assert_eq!(model.runs_note(), None);
}

#[test]
fn e28_unknown_reason_uses_local_words_and_record_matches_provider_id() {
    let unknown = server_refusal(ErrorTag::NotFound, None, None, "server text");
    let model = open_model(stored());
    let mut ids = source();
    let (model, actions) = run(model, ProvidersEvent::SwitchToggled(false), &mut ids);
    let request = first_save(&actions);
    let (model, refused) = run(model, refused_reply(&request.command_id, unknown), &mut ids);
    let text = first_notice(&refused).text;
    assert!(text.contains("the local agent is not available"));
    assert!(!text.contains("server text"));
    let mut other = record(ProviderStatus::Ready, true, None);
    other.provider_id = "other".to_string();
    let (model, _) = run(model, ProvidersEvent::Record(Some(other)), &mut ids);
    assert!(model.record().is_none());
    assert_eq!(
        page_texts::record_state_text(&record(ProviderStatus::Warning, false, None)),
        "Checking"
    );
}
