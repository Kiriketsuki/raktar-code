use super::*;

#[test]
fn a8_e14_retire_sets_fields_and_repeat_retire_keeps_time() {
    let (state, record) = created_state("cmd-create");
    let command = retire_thread_command("cmd-retire", "evt-retire", TIME_2);
    let decision = decide(&state, &command).expect("retire thread");
    assert_eq!(decision.reply, Reply::ThreadRetired);
    assert_eq!(decision.events.len(), 1);
    let event = &decision.events[0];
    assert_eq!(event.event_type, THREAD_RETIRED_EVENT);
    assert_eq!(event.stream, "thread:thread-1");
    assert_eq!(event.stream_position, 2);
    let retired = ThreadRecord {
        retired: true,
        retired_at: Some(TIME_2.to_string()),
        updated_at: TIME_2.to_string(),
        ..record
    };
    assert_eq!(
        ThreadRecord::from_value(event.payload.clone()).expect("retired payload"),
        retired
    );
    assert_eq!(
        decision.read_model_changes,
        vec![raktar_messages::ReadModelChange::Put {
            kind: THREAD_RECORD_KIND.to_string(),
            key: THREAD_ID.to_string(),
            record_text: to_text(&retired).expect("encode record"),
            thread_id: None,
            place: None,
        }]
    );
    let state = apply(state, event).expect("apply retired");
    assert_eq!(state.thread(THREAD_ID), Some(&retired));
    let repeat = retire_thread_command("cmd-retire-2", "evt-retire-2", TIME_3);
    let decision = decide(&state, &repeat).expect("repeat retire");
    assert_eq!(decision.reply, Reply::ThreadRetired);
    assert!(decision.events.is_empty());
    assert!(decision.read_model_changes.is_empty());
    assert_eq!(state.thread(THREAD_ID).expect("readable thread"), &retired);
    let rename = rename_thread_command("cmd-rename", "evt-rename", "Renamed");
    let decision = decide(&state, &rename).expect("rename retired");
    let event = &decision.events[0];
    assert_eq!(event.event_type, THREAD_RENAMED_EVENT);
    assert_eq!(event.stream_position, 3);
    let renamed = ThreadRecord {
        title: "Renamed".to_string(),
        updated_at: TIME_2.to_string(),
        ..retired
    };
    let state = apply(state, event).expect("apply rename");
    assert_eq!(state.thread(THREAD_ID), Some(&renamed));
}

#[test]
fn b26_delete_thread_sets_deleted_time_and_hides_commands() {
    let (state, record) = created_state("cmd-create");
    let command = delete_thread_command("cmd-delete", "evt-delete", THREAD_ID);
    let decision = decide(&state, &command).expect("delete thread");
    assert_eq!(decision.reply, Reply::ThreadDeleted);
    assert_eq!(decision.events.len(), 1);
    let event = &decision.events[0];
    assert_eq!(event.event_type, THREAD_DELETED_EVENT);
    assert_eq!(event.stream_position, 2);
    let deleted = ThreadRecord {
        deleted_at: Some(TIME_2.to_string()),
        updated_at: TIME_2.to_string(),
        ..record
    };
    assert_eq!(
        ThreadRecord::from_value(event.payload.clone()).expect("deleted payload"),
        deleted
    );
    let state = apply(state, event).expect("apply deleted");
    assert_eq!(state.thread(THREAD_ID), Some(&deleted));
    for command in [
        rename_thread_command("cmd-rename", "evt-rename", "Title"),
        retire_thread_command("cmd-retire", "evt-retire", TIME_3),
        delete_thread_command("cmd-delete-2", "evt-delete-2", THREAD_ID),
    ] {
        let error = decide(&state, &command).expect_err("deleted thread command");
        assert_eq!(error, CoreError::Thread(ThreadError::ThreadNotFound));
    }
}

#[test]
fn rename_thread_requires_known_thread_and_nonblank_title() {
    let state = ready_state();
    let command = rename_thread_command("cmd-rename", "evt-rename", "Title");
    let error = decide(&state, &command).expect_err("unknown thread");
    assert_eq!(error, CoreError::Thread(ThreadError::ThreadNotFound));
    let (state, _) = created_state("cmd-create");
    let command = rename_thread_command("cmd-rename", "evt-rename", "   ");
    let error = decide(&state, &command).expect_err("blank title");
    assert_eq!(
        error,
        CoreError::Thread(ThreadError::InvalidTitle {
            units: 0,
            limit: THREAD_TITLE_MAX_CHARS,
        })
    );
    let long_title = "a".repeat(THREAD_TITLE_MAX_CHARS + 1);
    let command = rename_thread_command("cmd-rename", "evt-rename", &long_title);
    let error = decide(&state, &command).expect_err("long title");
    assert_eq!(
        error,
        CoreError::Thread(ThreadError::InvalidTitle {
            units: THREAD_TITLE_MAX_CHARS + 1,
            limit: THREAD_TITLE_MAX_CHARS,
        })
    );
}
