mod support;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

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
use support::scripted::{ScriptOptions, flat_model_options};
use support::transport::{PipeEnd, run_raw_scenario, write_line};
use support::turn::{TurnScript, run_turn_scenario};

const RAW_SESSION_ID: &str = "raw-plan";
const AGENT_NAME: &str = "raw-agent";
const AGENT_VERSION: &str = "1.0.0";
const MODEL_ALPHA: &str = "model-a";
const MODEL_BETA: &str = "model-b";
const MODEL_OTHER: &str = "model-other";
const MSG_CHOOSE_ANOTHER: &str = "Choose another model.";
const TAG_MODEL_NOT_ADVERTISED: &str = "model-not-advertised";

fn normal(model: &str) -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: model.to_owned(),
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

fn entry_json(content: &str, priority: &str, status: &str) -> Value {
    json!({
        "content": content,
        "priority": priority,
        "status": status,
    })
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

fn new_session_response(id: &Value, config_options: Option<Value>) -> String {
    let mut result = json!({ "sessionId": RAW_SESSION_ID });
    if let Some(options) = config_options {
        result["configOptions"] = options;
    }
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
    .to_string()
}

fn prompt_response(id: &Value, stop_reason: &str) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": { "stopReason": stop_reason },
    })
    .to_string()
}

async fn run_raw_plan_peer(mut peer: PipeEnd, updates: Vec<String>, wait_cancel: bool) {
    let mut prompt_id: Option<Value> = None;
    while let Some(line) = peer.reader.next_line().await {
        let message: Value = serde_json::from_str(&line).expect("json rpc line");
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            continue;
        };
        match method {
            "initialize" => {
                let id = &message["id"];
                write_line(&mut peer.writer, &init_response(id))
                    .await
                    .expect("write initialize");
            }
            "session/new" => {
                let id = &message["id"];
                write_line(&mut peer.writer, &new_session_response(id, None))
                    .await
                    .expect("write session new");
            }
            "session/prompt" => {
                let id = message["id"].clone();
                for update in &updates {
                    write_line(&mut peer.writer, update)
                        .await
                        .expect("write plan update");
                }
                if wait_cancel {
                    prompt_id = Some(id);
                } else {
                    write_line(&mut peer.writer, &prompt_response(&id, "end_turn"))
                        .await
                        .expect("write prompt response");
                }
            }
            "session/cancel" => {
                if let Some(id) = prompt_id.take() {
                    write_line(&mut peer.writer, &prompt_response(&id, "cancelled"))
                        .await
                        .expect("write cancelled response");
                }
            }
            _ => {}
        }
    }
}

fn run_raw_plan_turn(updates: Vec<String>) -> Vec<TurnEvent> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
    run_raw_scenario(
        move |peer| run_raw_plan_peer(peer, updates, false),
        AcpOptions::default(),
        async move |connection: Result<AcpConnection, AcpError>| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection.open_session(&folder).await.expect("session");
            connection
                .start_turn(normal("model"))
                .await
                .expect("start turn");
            let events = collect_events(&mut connection).await;
            connection.close().expect("close");
            events
        },
    )
}

async fn run_refuse_model_peer(mut peer: PipeEnd, prompt_sent: Arc<AtomicBool>) {
    let options = flat_model_options(MODEL_ALPHA, &[(MODEL_ALPHA, "Alpha"), (MODEL_BETA, "Beta")]);
    let options_json = serde_json::to_value(options).expect("serialize config options");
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
                let response = new_session_response(&message["id"], Some(options_json.clone()));
                write_line(&mut peer.writer, &response)
                    .await
                    .expect("write session new");
            }
            "session/set_config_option" => {
                let refusal = json!({
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "error": {
                        "code": -32602,
                        "message": "model refused",
                    },
                })
                .to_string();
                write_line(&mut peer.writer, &refusal)
                    .await
                    .expect("write refusal");
            }
            "session/prompt" => {
                prompt_sent.store(true, Ordering::SeqCst);
            }
            _ => {}
        }
    }
}

fn assert_e20_message(error: &AcpError, model: &str) {
    assert_eq!(error.tag(), TAG_MODEL_NOT_ADVERTISED);
    let message = error.message();
    let expected = format!("The agent does not offer model {model}. Choose another model.");
    assert!(message.contains(model), "missing model in: {message}");
    assert!(
        message.contains(MSG_CHOOSE_ANOTHER),
        "missing guidance in: {message}"
    );
    assert_eq!(message, expected);
}

#[test]
// Spec 05 B25 and A84.
fn b25_a84_plan_transitions_with_cancelled_and_reopened_steps() {
    let updates = vec![
        raw_plan_message(json!([
            entry_json("first step", "high", "pending"),
            entry_json("second step", "medium", "in_progress"),
        ])),
        raw_plan_message(json!([
            entry_json("first step", "high", "completed"),
            entry_json("second step", "medium", "cancelled"),
        ])),
        raw_plan_message(json!([
            entry_json("first step", "high", "completed"),
            entry_json("third step", "low", "pending"),
        ])),
    ];
    let events = run_raw_plan_turn(updates);
    assert_eq!(turn_end(&events).status, TurnStatus::Completed);
    let plans = plan_changes(&events);
    assert_eq!(plans.len(), 3);
    assert_eq!(plans[0].status, ActivityStatus::Running);
    assert_eq!(steps_of(plans[0]).len(), 2);
    assert_eq!(plans[1].status, ActivityStatus::Completed);
    assert_eq!(steps_of(plans[1]).len(), 1);
    assert_eq!(steps_of(plans[1])[0].text, "first step");
    assert_eq!(steps_of(plans[1])[0].state, PlanStepState::Completed);
    assert_eq!(plans[2].status, ActivityStatus::Running);
    assert_eq!(steps_of(plans[2]).len(), 2);
    assert_eq!(steps_of(plans[2])[1].state, PlanStepState::Pending);
}

#[test]
// Spec 05 B25 and A84.
fn b25_a84_only_cancelled_plan_step_is_completed_with_no_steps() {
    let updates = vec![raw_plan_message(json!([entry_json(
        "cancelled step",
        "medium",
        "cancelled"
    )]))];
    let events = run_raw_plan_turn(updates);
    assert_eq!(turn_end(&events).status, TurnStatus::Completed);
    let plans = plan_changes(&events);
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].status, ActivityStatus::Completed);
    assert!(steps_of(plans[0]).is_empty());
}

#[test]
// Spec 05 B25 and A84.
fn b25_a84_empty_plan_update_is_running() {
    let updates = vec![raw_plan_message(json!([]))];
    let events = run_raw_plan_turn(updates);
    assert_eq!(turn_end(&events).status, TurnStatus::Completed);
    let plans = plan_changes(&events);
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].status, ActivityStatus::Running);
    assert!(steps_of(plans[0]).is_empty());
}

#[test]
// Spec 05 B25 and A84.
fn b25_a84_stop_leaves_running_plan_running() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
    let updates = vec![raw_plan_message(json!([
        entry_json("first step", "high", "pending"),
        entry_json("second step", "medium", "in_progress"),
    ]))];
    let events = run_raw_scenario(
        move |peer| run_raw_plan_peer(peer, updates, true),
        AcpOptions::default(),
        async move |connection: Result<AcpConnection, AcpError>| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection.open_session(&folder).await.expect("session");
            connection
                .start_turn(normal("model"))
                .await
                .expect("start turn");
            let first = connection.next_turn_event().await.expect("plan event");
            connection.stop_turn().await.expect("stop");
            let mut events = vec![first];
            events.extend(collect_events(&mut connection).await);
            connection.close().expect("close");
            events
        },
    );
    assert_eq!(turn_end(&events).status, TurnStatus::Interrupted);
    let plans = plan_changes(&events);
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].status, ActivityStatus::Running);
}

#[test]
// Spec 05 B25 and A84.
fn b25_a84_removed_itemized_plan_keeps_steps_and_supersedes() {
    let script = ScriptOptions {
        turn: TurnScript::Updates {
            updates: vec![
                SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
                    "p1",
                    vec![PlanEntry::new(
                        "keep step",
                        PlanEntryPriority::High,
                        PlanEntryStatus::InProgress,
                    )],
                ))),
                SessionUpdate::PlanRemoved(PlanRemoved::new("p1")),
            ],
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    };
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection
            .start_turn(normal("model"))
            .await
            .expect("start turn");
        collect_events(connection).await
    });
    assert_eq!(turn_end(&events).status, TurnStatus::Completed);
    let plans = plan_changes(&events);
    assert_eq!(plans.len(), 2);
    assert_eq!(plans[0].item_id, plans[1].item_id);
    assert_eq!(plans[0].status, ActivityStatus::Running);
    assert_eq!(plans[1].status, ActivityStatus::Superseded);
    assert_eq!(steps_of(plans[1]).len(), 1);
    assert_eq!(steps_of(plans[1])[0].text, "keep step");
    assert_eq!(steps_of(plans[1])[0].state, PlanStepState::InProgress);
}

const FOUR_STEPS_PLAN_ID: &str = "p4";
const STEP_ONE: &str = "one";
const STEP_TWO: &str = "two";
const STEP_THREE: &str = "three";
const STEP_FOUR: &str = "four";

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
            .start_turn(normal("model"))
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
                PlanUpdateContent::items("p-empty", Vec::new()),
            ))],
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    };
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection
            .start_turn(normal("model"))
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

#[test]
// Spec 05 E20.
fn e20_unlisted_model_returns_choose_another_model_message() {
    let script = ScriptOptions {
        config_options: flat_model_options(MODEL_ALPHA, &[(MODEL_ALPHA, "Alpha")]),
        ..ScriptOptions::default()
    };
    let (error, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection
            .start_turn(normal(MODEL_OTHER))
            .await
            .expect_err("unlisted model")
    });
    assert_eq!(
        error,
        AcpError::ModelNotAdvertised {
            model: MODEL_OTHER.to_owned(),
        }
    );
    assert_e20_message(&error, MODEL_OTHER);
    let log = log.lock().expect("script log");
    assert!(log.prompt_requests.is_empty());
    assert!(log.set_config_requests.is_empty());
}

#[test]
// Spec 05 E20 and B128.
fn e20_b128_refused_model_returns_model_refused_with_guidance() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
    let prompt_sent = Arc::new(AtomicBool::new(false));
    let peer_prompt_sent = Arc::clone(&prompt_sent);
    let error = run_raw_scenario(
        move |peer| run_refuse_model_peer(peer, peer_prompt_sent),
        AcpOptions::default(),
        async move |connection: Result<AcpConnection, AcpError>| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection.open_session(&folder).await.expect("session");
            let error = connection
                .start_turn(normal(MODEL_BETA))
                .await
                .expect_err("refused model");
            connection.close().expect("close");
            error
        },
    );
    assert_eq!(
        error,
        AcpError::ModelRefused {
            model: MODEL_BETA.to_owned(),
        }
    );
    assert_e20_message(&error, MODEL_BETA);
    assert!(!prompt_sent.load(Ordering::SeqCst));
}
