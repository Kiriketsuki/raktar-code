use super::*;

fn expected_create_changes(record_text: String) -> Vec<raktar_messages::ReadModelChange> {
    vec![
        put_change(THREAD_RECORD_KIND, THREAD_ID, record_text),
        raktar_messages::ReadModelChange::Put {
            kind: THREAD_CATALOG_RECORD_KIND.to_string(),
            key: THREAD_ID.to_string(),
            record_text: to_text(&ThreadCatalogSummary::default()).expect("encode catalog summary"),
            thread_id: Some(THREAD_ID.to_string()),
            place: Some(0),
        },
    ]
}

#[test]
fn a1_create_thread_returns_idle_record_event_and_read_model() {
    let state = ready_state();
    let command =
        create_thread_command("cmd-1", "evt-1", THREAD_ID, PROJECT_ID, "  First thread  ");
    let decision = decide(&state, &command).expect("create thread");
    let record = expected_record("First thread");
    assert_eq!(
        decision.reply,
        Reply::ThreadCreated {
            thread: record.clone(),
        }
    );
    assert_eq!(decision.dropped_rule_count, 0);
    assert_eq!(decision.events.len(), 1);
    let event = &decision.events[0];
    assert_eq!(event.stream, "thread:thread-1");
    assert_eq!(event.stream_position, 1);
    assert_eq!(event.event_type, THREAD_CREATED_EVENT);
    assert_eq!(event.event_id, "evt-1");
    assert_eq!(event.command_id.as_deref(), Some("cmd-1"));
    assert_eq!(event.occurred_at, TIME);
    assert_eq!(event.run_id, None);
    assert_eq!(event.turn_step_id, None);
    assert_eq!(
        ThreadRecord::from_value(event.payload.clone()).expect("thread payload"),
        record
    );
    let record_text = to_text(&record).expect("encode record");
    assert_eq!(
        decision.read_model_changes,
        expected_create_changes(record_text.clone())
    );
    let next = apply(state, event).expect("apply thread event");
    assert_eq!(next.thread(THREAD_ID), Some(&record));
    assert_eq!(next.threads().collect::<Vec<_>>(), vec![&record]);
    assert_eq!(
        read_thread_record(&record_text).expect("read record"),
        record
    );
    assert!(matches!(
        read_thread_record("not a thread"),
        Err(CoreError::Message(_))
    ));
}

#[test]
fn a1_e1_create_thread_rejects_unknown_and_deleted_project() {
    let state = ready_state();
    let error = decide(
        &state,
        &create_thread_command("cmd-1", "evt-1", THREAD_ID, "missing", "Title"),
    )
    .expect_err("unknown project");
    assert_eq!(error, CoreError::Thread(ThreadError::ProjectNotFound));
    let mut deleted = state;
    let record = project_record(PROJECT_ID, Some(TIME));
    let event = Event {
        event_sequence: 0,
        event_id: "evt-deleted-project".to_string(),
        command_id: None,
        stream: format!("project:{PROJECT_ID}"),
        stream_position: 2,
        event_type: PROJECT_CREATED_EVENT.to_string(),
        occurred_at: TIME.to_string(),
        run_id: None,
        turn_step_id: None,
        payload: record.to_value(),
    };
    deleted = apply(deleted, &event).expect("apply deleted project");
    let error = decide(
        &deleted,
        &create_thread_command("cmd-2", "evt-2", THREAD_ID, PROJECT_ID, "Title"),
    )
    .expect_err("deleted project");
    assert_eq!(error, CoreError::Thread(ThreadError::ProjectNotFound));
}

#[test]
fn a1_e2_create_thread_rejects_existing_thread_id() {
    let (state, _) = created_state("cmd-1");
    let error = decide(
        &state,
        &create_thread_command("cmd-2", "evt-2", THREAD_ID, PROJECT_ID, "Other"),
    )
    .expect_err("duplicate id");
    assert_eq!(error, CoreError::Thread(ThreadError::ThreadExists));
    assert_eq!(state.threads().count(), 1);
}

#[test]
fn e2_create_thread_rejects_deleted_thread_id() {
    let (state, _) = created_state("cmd-1");
    let delete = delete_thread_command("cmd-delete", "evt-delete", THREAD_ID);
    let decision = decide(&state, &delete).expect("delete thread");
    let state = apply(state, &decision.events[0]).expect("apply delete");
    assert!(
        state
            .thread(THREAD_ID)
            .and_then(|thread| thread.deleted_at.as_deref())
            .is_some()
    );
    let error = decide(
        &state,
        &create_thread_command("cmd-2", "evt-2", THREAD_ID, PROJECT_ID, "Again"),
    )
    .expect_err("deleted thread id");
    assert_eq!(error, CoreError::Thread(ThreadError::ThreadExists));
    assert_eq!(state.threads().count(), 1);
}

#[test]
fn a1_e3_create_thread_rejects_unknown_and_disabled_provider() {
    let state = base_state();
    let mut command = create_thread_command("cmd-1", "evt-1", THREAD_ID, PROJECT_ID, "Title");
    if let Command::CreateThread(fields) = &mut command {
        fields.provider = "unknown-provider".to_string();
    }
    let error = decide(&state, &command).expect_err("unknown provider");
    assert_eq!(error, CoreError::Thread(ThreadError::ProviderUnknown));
    let disabled = state_with_provider(ProviderCheckResult::Disabled);
    let error = decide(
        &disabled,
        &create_thread_command("cmd-2", "evt-2", THREAD_ID, PROJECT_ID, "Title"),
    )
    .expect_err("disabled provider");
    assert_eq!(error, CoreError::Thread(ThreadError::ProviderDisabled));
}

#[test]
fn a1_e4_create_thread_rejects_blank_title() {
    let state = ready_state();
    for (command_id, title) in [("cmd-1", ""), ("cmd-2", "   "), ("cmd-3", "\t\n")] {
        let error = decide(
            &state,
            &create_thread_command(command_id, "evt", THREAD_ID, PROJECT_ID, title),
        )
        .expect_err("blank title");
        assert_eq!(
            error,
            CoreError::Thread(ThreadError::InvalidTitle {
                units: 0,
                limit: THREAD_TITLE_MAX_CHARS,
            })
        );
    }
    assert_eq!(state.threads().count(), 0);
}

#[test]
fn create_thread_rejects_bad_provider_id_model_and_modes() {
    let state = ready_state();
    let base = match create_thread_command("cmd-1", "evt-1", THREAD_ID, PROJECT_ID, "Title") {
        Command::CreateThread(fields) => fields,
        _ => unreachable!(),
    };
    let mut fields = base.clone();
    fields.provider = "1bad".to_string();
    assert_eq!(
        decide(&state, &Command::CreateThread(fields)).expect_err("bad provider"),
        CoreError::Thread(ThreadError::InvalidProvider)
    );
    let mut fields = base.clone();
    fields.provider = "a".repeat(65);
    assert_eq!(
        decide(&state, &Command::CreateThread(fields)).expect_err("long provider"),
        CoreError::Thread(ThreadError::InvalidProvider)
    );
    let mut fields = base.clone();
    fields.model = "  ".to_string();
    assert_eq!(
        decide(&state, &Command::CreateThread(fields)).expect_err("blank model"),
        CoreError::Thread(ThreadError::InvalidModel {
            units: 0,
            limit: THREAD_MODEL_MAX_CHARS,
        })
    );
    let mut fields = base.clone();
    fields.permission_mode = "unknown".to_string();
    assert_eq!(
        decide(&state, &Command::CreateThread(fields)).expect_err("bad mode"),
        CoreError::Thread(ThreadError::InvalidPermissionMode)
    );
    let mut fields = base.clone();
    fields.work_style = "unknown".to_string();
    assert_eq!(
        decide(&state, &Command::CreateThread(fields)).expect_err("bad style"),
        CoreError::Thread(ThreadError::InvalidWorkStyle)
    );
    let mut fields = base;
    fields.permission_mode = PERMISSION_MODE_ASK_FIRST.to_string();
    fields.work_style = WORK_STYLE_PLAN_ONLY.to_string();
    assert!(decide(&state, &Command::CreateThread(fields)).is_ok());
}

#[test]
fn a29_create_thread_title_at_limit_passes() {
    let state = ready_state();
    let title_at_limit = "a".repeat(THREAD_TITLE_MAX_CHARS);
    assert!(
        decide(
            &state,
            &create_thread_command("cmd-ok", "evt-ok", THREAD_ID, PROJECT_ID, &title_at_limit),
        )
        .is_ok()
    );
    let spaced = format!("  {title_at_limit}  ");
    assert!(
        decide(
            &state,
            &create_thread_command("cmd-spaced", "evt-spaced", THREAD_ID, PROJECT_ID, &spaced),
        )
        .is_ok()
    );
    let wide_at_limit = "\u{1F600}".repeat(THREAD_TITLE_MAX_CHARS / 2);
    assert!(
        decide(
            &state,
            &create_thread_command(
                "cmd-wide",
                "evt-wide",
                THREAD_ID,
                PROJECT_ID,
                &wide_at_limit
            ),
        )
        .is_ok()
    );
}

#[test]
fn a29_create_thread_title_over_limit_fails() {
    let state = ready_state();
    let title_over = "a".repeat(THREAD_TITLE_MAX_CHARS + 1);
    let error = decide(
        &state,
        &create_thread_command("cmd-over", "evt-over", THREAD_ID, PROJECT_ID, &title_over),
    )
    .expect_err("title over limit");
    assert_eq!(
        error,
        CoreError::Thread(ThreadError::InvalidTitle {
            units: THREAD_TITLE_MAX_CHARS + 1,
            limit: THREAD_TITLE_MAX_CHARS,
        })
    );
    let wide_over = "\u{1F600}".repeat(THREAD_TITLE_MAX_CHARS / 2 + 1);
    let error = decide(
        &state,
        &create_thread_command(
            "cmd-wide-over",
            "evt-wide-over",
            THREAD_ID,
            PROJECT_ID,
            &wide_over,
        ),
    )
    .expect_err("wide title over limit");
    assert_eq!(
        error,
        CoreError::Thread(ThreadError::InvalidTitle {
            units: THREAD_TITLE_MAX_CHARS + 2,
            limit: THREAD_TITLE_MAX_CHARS,
        })
    );
}

#[test]
fn a29_create_thread_model_limits_use_shared_text_rules() {
    let state = ready_state();
    let model_at_limit = "m".repeat(THREAD_MODEL_MAX_CHARS);
    let mut fields = create_thread_fields("cmd-model", "T");
    fields.model = format!("  {model_at_limit}  ");
    assert!(decide(&state, &Command::CreateThread(fields)).is_ok());
    let mut fields = create_thread_fields("cmd-model-over", "T");
    fields.model = "m".repeat(THREAD_MODEL_MAX_CHARS + 1);
    let error = decide(&state, &Command::CreateThread(fields)).expect_err("model over limit");
    assert_eq!(
        error,
        CoreError::Thread(ThreadError::InvalidModel {
            units: THREAD_MODEL_MAX_CHARS + 1,
            limit: THREAD_MODEL_MAX_CHARS,
        })
    );
}

#[test]
fn create_thread_and_rename_check_id_limits() {
    let state = ready_state();
    for (command_id, thread_id, project_id) in [
        (
            "c".repeat(257),
            THREAD_ID.to_string(),
            PROJECT_ID.to_string(),
        ),
        ("cmd".to_string(), "t".repeat(257), PROJECT_ID.to_string()),
        ("cmd".to_string(), THREAD_ID.to_string(), "p".repeat(257)),
        ("cmd".to_string(), "   ".to_string(), PROJECT_ID.to_string()),
    ] {
        let command = create_thread_command(&command_id, "evt", &thread_id, &project_id, "Title");
        let error = decide(&state, &command).expect_err("bad id");
        assert_eq!(error, CoreError::Thread(ThreadError::InvalidId));
    }
    let (state, _) = created_state("cmd-1");
    let command = Command::RenameThread(RenameThread {
        command_id: "cmd-2".to_string(),
        event_id: "evt-2".to_string(),
        occurred_at: TIME_2.to_string(),
        thread_id: THREAD_ID.to_string(),
        title: "New title".to_string(),
    });
    let decision = decide(&state, &command).expect("rename thread");
    let record = match &decision.reply {
        Reply::ThreadRenamed => match &decision.read_model_changes[0] {
            raktar_messages::ReadModelChange::Put { record_text, .. } => {
                read_thread_record(record_text).expect("renamed record")
            }
            other => panic!("expected put, got {other:?}"),
        },
        other => panic!("expected rename reply, got {other:?}"),
    };
    assert_eq!(record.title, "New title");
}
