use super::*;
use raktar_core::{
    ACTIVITY_ITEM_STATUS_CANCELLED, ACTIVITY_ITEM_STATUS_PENDING, ACTIVITY_ITEM_STATUS_RUNNING,
    ACTIVITY_ITEM_TYPE_MESSAGE, DeleteThread, THREAD_STATUS_PREPARING, THREAD_STATUS_STARTING,
};
use raktar_messages::Value;

const PLAN_ITEM_TYPE: &str = "plan";
const COMMAND_ITEM_TYPE: &str = "command";

fn open_activity_item(
    item_id: &str,
    item_type: &str,
    status: &str,
    ordinal: u64,
) -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: item_id.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: Some(RUN_ID.to_string()),
        ordinal,
        item_type: item_type.to_string(),
        status: status.to_string(),
        body: Value::Record(vec![("text".to_string(), Value::Text("kept".to_string()))]),
        updated_at: TIME.to_string(),
    }
}

fn delete_command(
    command_id: &str,
    occurred_at: &str,
    open_items: Vec<ActivityItemRecord>,
) -> Command {
    Command::DeleteThread(DeleteThread {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: occurred_at.to_string(),
        thread_id: THREAD_ID.to_string(),
        open_items,
    })
}

#[test]
fn b26_b28_delete_cancels_turn_start_action_for_preparing_and_starting_runs() {
    let state = ready_state();
    let created = decide_create_thread_with_first_message(
        &state,
        &create_first_message_command("cmd-create-first", "Hello"),
    )
    .expect("create with first message");
    let preparing_state = apply_run(state, &created);
    assert_eq!(
        preparing_state.run(RUN_ID).expect("preparing run").status,
        THREAD_STATUS_PREPARING
    );
    let expected_action = format!("turn-start:{ATTEMPT_ID}");

    let decision = decide(
        &preparing_state,
        &delete_command("cmd-delete-preparing", TIME_2, Vec::new()),
    )
    .expect("delete preparing");
    assert!(decision.cancelled_action_ids.contains(&expected_action));

    let ready = decide_workspace_ready(
        &preparing_state,
        &WorkspaceReady {
            command_id: "cmd-ready".to_string(),
            event_id: "evt-ready".to_string(),
            occurred_at: TIME_2.to_string(),
            run_id: RUN_ID.to_string(),
        },
    )
    .expect("workspace ready");
    let starting_state = apply_run(preparing_state, &ready);
    assert_eq!(
        starting_state.run(RUN_ID).expect("starting run").status,
        THREAD_STATUS_STARTING
    );
    let decision = decide(
        &starting_state,
        &delete_command("cmd-delete-starting", TIME_3, Vec::new()),
    )
    .expect("delete starting");
    assert!(decision.cancelled_action_ids.contains(&expected_action));
}

#[test]
fn b26_b127_delete_cancels_open_tool_text_and_plan_in_same_commit() {
    let state = running_state();
    let open_items = vec![
        open_activity_item(
            "item-text",
            ACTIVITY_ITEM_TYPE_MESSAGE,
            ACTIVITY_ITEM_STATUS_RUNNING,
            2,
        ),
        open_activity_item(
            "item-tool",
            COMMAND_ITEM_TYPE,
            ACTIVITY_ITEM_STATUS_PENDING,
            3,
        ),
        open_activity_item("item-plan", PLAN_ITEM_TYPE, ACTIVITY_ITEM_STATUS_RUNNING, 4),
    ];
    let command = Command::DeleteThread(DeleteThread {
        command_id: "cmd-delete-open".to_string(),
        event_id: "evt-delete-open".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        open_items: open_items.clone(),
    });
    let decision = decide(&state, &command).expect("delete running thread");
    let cancelled: Vec<ActivityItemRecord> = decision
        .events
        .iter()
        .filter(|event| event.event_type == raktar_core::ACTIVITY_ITEM_CHANGED_EVENT)
        .map(|event| {
            ActivityItemChanged::from_value(event.payload.clone())
                .expect("activity payload")
                .item
        })
        .collect();
    assert_eq!(cancelled.len(), open_items.len());
    for expected in &open_items {
        let actual = cancelled
            .iter()
            .find(|item| item.item_id == expected.item_id)
            .expect("cancelled item");
        assert_eq!(actual.status, ACTIVITY_ITEM_STATUS_CANCELLED);
        assert_eq!(actual.ordinal, expected.ordinal);
        assert_eq!(actual.body, expected.body);
    }
}
