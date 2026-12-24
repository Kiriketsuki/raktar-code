use super::*;
use raktar_core::{SetThreadPermissionMode, THREAD_PERMISSION_MODE_SET_EVENT};

fn permission_mode_command(command_id: &str, thread_id: &str, mode: &str) -> Command {
    Command::SetThreadPermissionMode(SetThreadPermissionMode {
        command_id: command_id.to_string(),
        event_id: "evt-mode".to_string(),
        occurred_at: TIME_2.to_string(),
        thread_id: thread_id.to_string(),
        permission_mode: mode.to_string(),
    })
}

#[test]
fn b125_set_thread_permission_mode_changes_record_event_and_read_model() {
    let (state, record) = created_state("cmd-create");
    let command = permission_mode_command("cmd-mode", THREAD_ID, PERMISSION_MODE_ASK_FIRST);
    let decision = decide(&state, &command).expect("set permission mode");
    assert_eq!(decision.reply, Reply::ThreadPermissionModeSet);
    assert_eq!(decision.events.len(), 1);
    let event = &decision.events[0];
    assert_eq!(event.event_type, THREAD_PERMISSION_MODE_SET_EVENT);
    assert_eq!(event.stream_position, 2);
    let changed = ThreadRecord {
        permission_mode: PERMISSION_MODE_ASK_FIRST.to_string(),
        updated_at: TIME_2.to_string(),
        ..record
    };
    assert_eq!(
        ThreadRecord::from_value(event.payload.clone()).expect("permission payload"),
        changed
    );
    assert_eq!(
        decision.read_model_changes,
        vec![put_change(
            THREAD_RECORD_KIND,
            THREAD_ID,
            to_text(&changed).expect("encode record")
        )]
    );
    let next = apply(state, event).expect("apply permission mode");
    assert_eq!(next.thread(THREAD_ID), Some(&changed));
    assert_eq!(
        next.thread(THREAD_ID).expect("thread").permission_mode,
        PERMISSION_MODE_ASK_FIRST
    );
}

#[test]
fn b125_invalid_mode_and_missing_or_deleted_thread_fail() {
    let (state, _) = created_state("cmd-create");
    let invalid = permission_mode_command("cmd-bad", THREAD_ID, "sometimes");
    let error = decide(&state, &invalid).expect_err("invalid mode");
    assert_eq!(error, CoreError::Thread(ThreadError::InvalidPermissionMode));
    let missing = permission_mode_command("cmd-missing", "missing-thread", "unrestricted");
    let error = decide(&state, &missing).expect_err("missing thread");
    assert_eq!(error, CoreError::Thread(ThreadError::ThreadNotFound));
    let delete = delete_thread_command("cmd-delete", "evt-delete", THREAD_ID);
    let delete_decision = decide(&state, &delete).expect("delete thread");
    let deleted = apply(state, &delete_decision.events[0]).expect("apply delete");
    let on_deleted = permission_mode_command("cmd-deleted", THREAD_ID, "unrestricted");
    let error = decide(&deleted, &on_deleted).expect_err("deleted thread");
    assert_eq!(error, CoreError::Thread(ThreadError::ThreadNotFound));
}
