//! Scripted ACP tests for empty, all-cancelled and removed plans. Spec 05 B25, A84 and 11 B63.

mod support;

use std::path::Path;

use agent_client_protocol::v1::schema::{
    PlanEntry, PlanEntryPriority, PlanEntryStatus, PlanRemoved, PlanUpdate, PlanUpdateContent,
    SessionUpdate, StopReason,
};
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, ActivityBody, ActivityItemChange, ActivityKind,
    ActivityStatus, PermissionMode, PlanStep, PlanStepState, TurnEnd, TurnEvent, TurnRequest,
    TurnStatus, WorkStyle,
};
use serde_json::{Value, json};
use support::scripted::ScriptOptions;
use support::transport::{PipeEnd, run_raw_scenario, write_line};
use support::turn::{TurnScript, run_turn_scenario};

const RAW_SESSION_ID: &str = "raw-plan-empty";
const AGENT_NAME: &str = "raw-agent";
const AGENT_VERSION: &str = "1.0.0";
const MODEL_DEFAULT: &str = "model";
const FOUR_STEPS_PLAN_ID: &str = "p4";
const EMPTY_PLAN_ID: &str = "p-empty";
const STEP_ONE: &str = "one";
const STEP_TWO: &str = "two";
const STEP_THREE: &str = "three";
const STEP_FOUR: &str = "four";

fn normal_turn() -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: MODEL_DEFAULT.to_owned(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::Normal,
    }
}

async fn collect_events(connection: &mut AcpConnection) -> Vec<TurnEvent> {
    support::timeout::with_timeout(async {
        let mut events = Vec::new();
        loop {
            let event = connection.next_turn_event().await.expect("turn event");
            let is_end = matches!(event, TurnEvent::End(_));
            events.push(event);
            if is_end {
                return events;
            }
        }
    })
    .await
}

fn plan_changes(events: &[TurnEvent]) -> Vec<&ActivityItemChange> {
    events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Activity(change) if change.kind == ActivityKind::Plan => Some(change),
            _ => None,
        })
        .collect()
}

fn turn_end(events: &[TurnEvent]) -> &TurnEnd {
    events
        .iter()
        .find_map(|event| match event {
            TurnEvent::End(end) => Some(end),
            _ => None,
        })
        .expect("turn end event")
}

fn steps_of(change: &ActivityItemChange) -> &[PlanStep] {
    match &change.body {
        ActivityBody::Plan { steps } => steps,
        other => panic!("expected plan body, got {other:?}"),
    }
}

fn entry_json(content: &str, priority: &str, status: &str) -> Value {
    json!({
        "content": content,
        "priority": priority,
        "status": status,
    })
}

fn raw_plan_message(entries: Value) -> String {
    json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {
            "sessionId": RAW_SESSION_ID,
            "update": {
                "sessionUpdate": "plan",
                "entries": entries,
            },
        },
    })
    .to_string()
}

fn raw_itemized_plan_message(plan_id: &str, entries: Value) -> String {
    json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {
            "sessionId": RAW_SESSION_ID,
            "update": {
                "sessionUpdate": "plan_update",
                "plan": {
                    "type": "items",
                    "planId": plan_id,
                    "entries": entries,
                },
            },
        },
    })
    .to_string()
}

fn init_response(id: &Value) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "protocolVersion": 1,
            "agentCapabilities": {},
            "agentInfo": {
                "name": AGENT_NAME,
                "version": AGENT_VERSION,
            },
        },
    })
    .to_string()
}

fn new_session_response(id: &Value) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": { "sessionId": RAW_SESSION_ID },
    })
    .to_string()
}

fn prompt_response(id: &Value) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": { "stopReason": "end_turn" },
    })
    .to_string()
}

async fn run_raw_plan_peer(mut peer: PipeEnd, updates: Vec<String>) {
    while let Some(line) = peer.reader.next_line().await {
        let message: Value = serde_json::from_str(&line).expect("json rpc line");
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            continue;
        };
        match method {
            "initialize" => {
                write_line(&mut peer.writer, &init_response(&message["id"]))
                    .await
                    .expect("write initialize");
            }
            "session/new" => {
                write_line(&mut peer.writer, &new_session_response(&message["id"]))
                    .await
                    .expect("write session new");
            }
            "session/prompt" => {
                for update in &updates {
                    write_line(&mut peer.writer, update)
                        .await
                        .expect("write plan update");
                }
                write_line(&mut peer.writer, &prompt_response(&message["id"]))
                    .await
                    .expect("write prompt response");
            }
            _ => {}
        }
    }
}

fn run_raw_plan_turn(updates: Vec<String>) -> Vec<TurnEvent> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
    run_raw_scenario(
        move |peer| run_raw_plan_peer(peer, updates),
        AcpOptions::default(),
        async move |connection: Result<AcpConnection, AcpError>| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection.open_session(&folder).await.expect("session");
            connection
                .start_turn(normal_turn())
                .await
                .expect("start turn");
            let events = collect_events(&mut connection).await;
            connection.close().expect("close");
            events
        },
    )
}

fn four_step_entries() -> Vec<PlanEntry> {
    vec![
        PlanEntry::new(
            STEP_ONE,
            PlanEntryPriority::High,
            PlanEntryStatus::Completed,
        ),
        PlanEntry::new(
            STEP_TWO,
            PlanEntryPriority::High,
            PlanEntryStatus::InProgress,
        ),
        PlanEntry::new(
            STEP_THREE,
            PlanEntryPriority::Medium,
            PlanEntryStatus::Pending,
        ),
        PlanEntry::new(STEP_FOUR, PlanEntryPriority::Low, PlanEntryStatus::Pending),
    ]
}

fn expected_four_steps() -> Vec<PlanStep> {
    vec![
        PlanStep {
            text: STEP_ONE.to_owned(),
            state: PlanStepState::Completed,
        },
        PlanStep {
            text: STEP_TWO.to_owned(),
            state: PlanStepState::InProgress,
        },
        PlanStep {
            text: STEP_THREE.to_owned(),
            state: PlanStepState::Pending,
        },
        PlanStep {
            text: STEP_FOUR.to_owned(),
            state: PlanStepState::Pending,
        },
    ]
}

fn four_step_entries_json() -> Value {
    json!([
        entry_json(STEP_ONE, "high", "completed"),
        entry_json(STEP_TWO, "high", "in_progress"),
        entry_json(STEP_THREE, "medium", "pending"),
        entry_json(STEP_FOUR, "low", "pending"),
    ])
}

fn all_completed_four_entries_json() -> Value {
    json!([
        entry_json(STEP_ONE, "high", "completed"),
        entry_json(STEP_TWO, "high", "completed"),
        entry_json(STEP_THREE, "medium", "completed"),
        entry_json(STEP_FOUR, "low", "completed"),
    ])
}

fn all_cancelled_entries_json() -> Value {
    json!([
        entry_json(STEP_ONE, "high", "cancelled"),
        entry_json(STEP_TWO, "medium", "cancelled"),
    ])
}

#[test]
// Spec 05 B25 and 11 B63.
fn b25_b63_removed_four_step_plan_keeps_all_four_steps_and_supersedes() {
    let script = ScriptOptions {
        turn: TurnScript::Updates {
            updates: vec![
                SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
                    FOUR_STEPS_PLAN_ID,
                    four_step_entries(),
                ))),
                SessionUpdate::PlanRemoved(PlanRemoved::new(FOUR_STEPS_PLAN_ID)),
            ],
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    };
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection
            .start_turn(normal_turn())
            .await
            .expect("start turn");
        collect_events(connection).await
    });
    assert_eq!(turn_end(&events).status, TurnStatus::Completed);
    let plans = plan_changes(&events);
    assert_eq!(plans.len(), 2);
    assert_eq!(plans[0].item_id, plans[1].item_id);
    assert_eq!(plans[1].status, ActivityStatus::Superseded);
    assert_eq!(steps_of(plans[1]), expected_four_steps().as_slice());
}

#[test]
// Spec 05 B25 and A84.
fn b25_a84_initial_empty_itemized_plan_is_running_with_no_steps() {
    let script = ScriptOptions {
        turn: TurnScript::Updates {
            updates: vec![SessionUpdate::PlanUpdate(PlanUpdate::new(
                PlanUpdateContent::items(EMPTY_PLAN_ID, Vec::new()),
            ))],
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    };
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection
            .start_turn(normal_turn())
            .await
            .expect("start turn");
        collect_events(connection).await
    });
    assert_eq!(turn_end(&events).status, TurnStatus::Completed);
    let plans = plan_changes(&events);
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].status, ActivityStatus::Running);
    assert!(steps_of(plans[0]).is_empty());
}

#[test]
// Spec 05 B25 and 11 B63.
fn b25_b63_empty_plan_after_four_steps_clears_steps_and_is_running() {
    let updates = vec![
        raw_plan_message(four_step_entries_json()),
        raw_plan_message(all_completed_four_entries_json()),
        raw_plan_message(json!([])),
    ];
    let events = run_raw_plan_turn(updates);
    assert_eq!(turn_end(&events).status, TurnStatus::Completed);
    let plans = plan_changes(&events);
    assert_eq!(plans.len(), 3);
    assert_eq!(plans[0].item_id, plans[2].item_id);
    assert_eq!(plans[1].status, ActivityStatus::Completed);
    assert_eq!(plans[2].status, ActivityStatus::Running);
    assert!(steps_of(plans[2]).is_empty());
}

#[test]
// Spec 05 B25 and 11 B63.
fn b25_b63_empty_itemized_plan_after_four_steps_clears_steps_and_is_running() {
    let updates = vec![
        raw_itemized_plan_message(FOUR_STEPS_PLAN_ID, four_step_entries_json()),
        raw_itemized_plan_message(FOUR_STEPS_PLAN_ID, json!([])),
    ];
    let events = run_raw_plan_turn(updates);
    assert_eq!(turn_end(&events).status, TurnStatus::Completed);
    let plans = plan_changes(&events);
    assert_eq!(plans.len(), 2);
    assert_eq!(plans[0].item_id, plans[1].item_id);
    assert_eq!(steps_of(plans[0]), expected_four_steps().as_slice());
    assert_eq!(plans[1].status, ActivityStatus::Running);
    assert!(steps_of(plans[1]).is_empty());
}

#[test]
// Spec 05 B25 and 11 B63.
fn b25_b63_all_cancelled_plan_after_four_steps_clears_steps_and_completes() {
    let legacy = run_raw_plan_turn(vec![
        raw_plan_message(four_step_entries_json()),
        raw_plan_message(all_cancelled_entries_json()),
    ]);
    assert_eq!(turn_end(&legacy).status, TurnStatus::Completed);
    let legacy_plans = plan_changes(&legacy);
    assert_eq!(legacy_plans.len(), 2);
    assert_eq!(legacy_plans[0].item_id, legacy_plans[1].item_id);
    assert_eq!(legacy_plans[1].status, ActivityStatus::Completed);
    assert!(steps_of(legacy_plans[1]).is_empty());

    let itemized = run_raw_plan_turn(vec![
        raw_itemized_plan_message(FOUR_STEPS_PLAN_ID, four_step_entries_json()),
        raw_itemized_plan_message(FOUR_STEPS_PLAN_ID, all_cancelled_entries_json()),
    ]);
    assert_eq!(turn_end(&itemized).status, TurnStatus::Completed);
    let itemized_plans = plan_changes(&itemized);
    assert_eq!(itemized_plans.len(), 2);
    assert_eq!(itemized_plans[0].item_id, itemized_plans[1].item_id);
    assert_eq!(itemized_plans[1].status, ActivityStatus::Completed);
    assert!(steps_of(itemized_plans[1]).is_empty());
}
