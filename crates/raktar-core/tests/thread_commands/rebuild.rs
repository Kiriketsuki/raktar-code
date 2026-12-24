use super::*;
use raktar_core::VisitThread;

#[test]
fn rebuild_thread_events_equals_incremental_state() {
    let (mut incremental, mut event_texts) = rebuild_base_state();
    let command = create_thread_command("cmd-create-1", "evt-1", "thread-1", PROJECT_ID, "One");
    incremental = apply_decision(incremental, &command, &mut event_texts);
    let command = create_thread_command("cmd-create-2", "evt-2", "thread-2", PROJECT_ID, "Two");
    incremental = apply_decision(incremental, &command, &mut event_texts);
    let visit = Command::VisitThread(VisitThread {
        command_id: "cmd-visit".to_string(),
        event_id: "evt-visit".to_string(),
        occurred_at: TIME_2.to_string(),
        thread_id: "thread-1".to_string(),
        visit_time: TIME_2.to_string(),
    });
    incremental = apply_decision(incremental, &visit, &mut event_texts);
    let rename = Command::RenameThread(RenameThread {
        command_id: "cmd-rename".to_string(),
        event_id: "evt-rename".to_string(),
        occurred_at: TIME_2.to_string(),
        thread_id: "thread-1".to_string(),
        title: "Renamed".to_string(),
    });
    incremental = apply_decision(incremental, &rename, &mut event_texts);
    let retire = Command::RetireThread(RetireThread {
        command_id: "cmd-retire".to_string(),
        event_id: "evt-retire".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: "thread-1".to_string(),
    });
    incremental = apply_decision(incremental, &retire, &mut event_texts);
    let delete = delete_thread_command("cmd-delete", "evt-delete", "thread-2");
    incremental = apply_decision(incremental, &delete, &mut event_texts);
    let rebuilt = rebuild(&event_texts).expect("rebuild state");
    assert_eq!(rebuilt, incremental);
    assert_eq!(rebuilt.threads().count(), 2);
    let retired = rebuilt.thread("thread-1").expect("retired thread");
    assert!(retired.retired);
    assert_eq!(retired.retired_at.as_deref(), Some(TIME_3));
    assert_eq!(retired.title, "Renamed");
    assert_eq!(retired.last_visited_at.as_deref(), Some(TIME_2));
    let deleted = rebuilt.thread("thread-2").expect("deleted thread");
    assert_eq!(deleted.deleted_at.as_deref(), Some(TIME_2));
}

fn create_many_threads(mut state: DecisionState, event_texts: &mut Vec<String>) -> DecisionState {
    for index in (0..MANY_THREADS).rev() {
        let command = create_thread_command(
            &format!("cmd-create-{index}"),
            &format!("evt-create-{index}"),
            &format!("thread-{index:03}"),
            PROJECT_ID,
            &format!("Title {index}"),
        );
        state = apply_decision(state, &command, event_texts);
    }
    state
}

fn rename_and_retire_half(
    mut state: DecisionState,
    event_texts: &mut Vec<String>,
) -> DecisionState {
    for index in 0..MANY_THREADS / 2 {
        let thread_id = format!("thread-{index:03}");
        let rename = Command::RenameThread(RenameThread {
            command_id: format!("cmd-rename-{index}"),
            event_id: format!("evt-rename-{index}"),
            occurred_at: TIME_2.to_string(),
            thread_id: thread_id.clone(),
            title: format!("Renamed {index}"),
        });
        state = apply_decision(state, &rename, event_texts);
        let retire = Command::RetireThread(RetireThread {
            command_id: format!("cmd-retire-{index}"),
            event_id: format!("evt-retire-{index}"),
            occurred_at: TIME_3.to_string(),
            thread_id,
        });
        state = apply_decision(state, &retire, event_texts);
    }
    state
}

#[test]
fn many_thread_events_keep_each_thread_in_the_map() {
    let (state, mut event_texts) = rebuild_base_state();
    let state = create_many_threads(state, &mut event_texts);
    let incremental = rename_and_retire_half(state, &mut event_texts);
    let returned_ids: Vec<&str> = incremental
        .threads()
        .map(|record| record.thread_id.as_str())
        .collect();
    let mut expected_ids: Vec<String> = (0..MANY_THREADS)
        .map(|index| format!("thread-{index:03}"))
        .collect();
    expected_ids.sort();
    let expected: Vec<&str> = expected_ids.iter().map(String::as_str).collect();
    assert_eq!(returned_ids, expected);
    let rebuilt = rebuild(&event_texts).expect("rebuild state");
    assert_eq!(rebuilt, incremental);
    assert_eq!(rebuilt.threads().count(), MANY_THREADS);
    let renamed = rebuilt.thread("thread-000").expect("renamed thread");
    assert_eq!(renamed.title, "Renamed 0");
    assert!(renamed.retired);
    let untouched = rebuilt.thread("thread-063").expect("untouched thread");
    assert_eq!(untouched.title, "Title 63");
    assert!(!untouched.retired);
}
