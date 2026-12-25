use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    PlanEntry, PlanEntryPriority, PlanEntryStatus, PlanRemoved, PlanUpdate, PlanUpdateContent,
    PromptResponse, SessionUpdate, StopReason,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Client, Error, Result, UntypedMessage};
use serde_json::json;

use crate::options::ScriptOptions;
use crate::{CANCEL_RECEIVED, current_session_id, send_updates};

const GATE_POLL_INTERVAL: Duration = Duration::from_millis(2);
const STAGE_DONE_CONTENT: &[u8] = b"done";
const SESSION_UPDATE_METHOD: &str = "session/update";
const PLAN_A84_ID: &str = "plan-a84";
const PLAN_EMPTY_ID: &str = "plan-empty";
const PLAN_REMOVED_ID: &str = "plan-removed";
const STAGE_1_DONE: &str = "stage-1.done";
const STAGE_2_GO: &str = "stage-2.go";
const STAGE_2_DONE: &str = "stage-2.done";
const STAGE_3_GO: &str = "stage-3.go";
const STAGE_3_DONE: &str = "stage-3.done";
const STAGE_4_GO: &str = "stage-4.go";
const STEP_FIRST_OPEN: &str = "First open step";
const STEP_SECOND_OPEN: &str = "Second open step";
const STEP_THIRD_OPEN: &str = "Third open step";
const STEP_KEEP_ONE: &str = "Keep step one";
const STEP_KEEP_TWO: &str = "Keep step two";

pub(crate) fn handle_plan_a84_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    let gate_dir = options.plan_gate_dir.clone();
    let task_cx = cx.clone();
    // Spawn so session/cancel notifications arrive while waiting on stage gates.
    cx.spawn(async move { run_plan_a84(&task_cx, responder, gate_dir.as_deref()).await })
}

pub(crate) fn handle_plan_empty_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
) -> Result<()> {
    let update = SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
        PLAN_EMPTY_ID,
        Vec::new(),
    )));
    send_updates(&cx, &[update])?;
    responder.respond(PromptResponse::new(StopReason::EndTurn))
}

pub(crate) fn handle_plan_removed_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
) -> Result<()> {
    let updates = [
        SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
            PLAN_REMOVED_ID,
            vec![
                PlanEntry::new(
                    STEP_KEEP_ONE,
                    PlanEntryPriority::High,
                    PlanEntryStatus::InProgress,
                ),
                PlanEntry::new(
                    STEP_KEEP_TWO,
                    PlanEntryPriority::Medium,
                    PlanEntryStatus::Pending,
                ),
            ],
        ))),
        SessionUpdate::PlanRemoved(PlanRemoved::new(PLAN_REMOVED_ID)),
    ];
    send_updates(&cx, &updates)?;
    responder.respond(PromptResponse::new(StopReason::EndTurn))
}

async fn run_plan_a84(
    cx: &ConnectionTo<Client>,
    responder: Responder<PromptResponse>,
    gate_dir: Option<&str>,
) -> Result<()> {
    send_updates(cx, &[stage_1_update()])?;
    write_stage_done(gate_dir, STAGE_1_DONE)?;
    if wait_for_gate_or_cancel(gate_dir, STAGE_2_GO).await {
        return responder.respond(PromptResponse::new(StopReason::Cancelled));
    }
    cx.send_notification(stage_2_raw_update()?)?;
    write_stage_done(gate_dir, STAGE_2_DONE)?;
    if wait_for_gate_or_cancel(gate_dir, STAGE_3_GO).await {
        return responder.respond(PromptResponse::new(StopReason::Cancelled));
    }
    send_updates(cx, &[stage_3_update()])?;
    write_stage_done(gate_dir, STAGE_3_DONE)?;
    let reason = if wait_for_gate_or_cancel(gate_dir, STAGE_4_GO).await {
        StopReason::Cancelled
    } else {
        StopReason::EndTurn
    };
    responder.respond(PromptResponse::new(reason))
}

fn stage_1_update() -> SessionUpdate {
    SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
        PLAN_A84_ID,
        vec![
            PlanEntry::new(
                STEP_FIRST_OPEN,
                PlanEntryPriority::High,
                PlanEntryStatus::Pending,
            ),
            PlanEntry::new(
                STEP_SECOND_OPEN,
                PlanEntryPriority::Medium,
                PlanEntryStatus::InProgress,
            ),
        ],
    )))
}

fn stage_2_raw_update() -> Result<UntypedMessage> {
    UntypedMessage::new(
        SESSION_UPDATE_METHOD,
        json!({
            "sessionId": current_session_id(),
            "update": {
                "sessionUpdate": "plan_update",
                "plan": {
                    "type": "items",
                    "planId": PLAN_A84_ID,
                    "entries": [
                        {
                            "content": STEP_FIRST_OPEN,
                            "priority": "high",
                            "status": "completed",
                        },
                        {
                            "content": STEP_SECOND_OPEN,
                            "priority": "medium",
                            "status": "cancelled",
                        },
                    ],
                },
            },
        }),
    )
}

fn stage_3_update() -> SessionUpdate {
    SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
        PLAN_A84_ID,
        vec![
            PlanEntry::new(
                STEP_FIRST_OPEN,
                PlanEntryPriority::High,
                PlanEntryStatus::Completed,
            ),
            PlanEntry::new(
                STEP_THIRD_OPEN,
                PlanEntryPriority::Low,
                PlanEntryStatus::Pending,
            ),
        ],
    )))
}

fn write_stage_done(gate_dir: Option<&str>, file_name: &str) -> Result<()> {
    let Some(dir) = gate_dir else {
        return Ok(());
    };
    let path = Path::new(dir).join(file_name);
    std::fs::write(path, STAGE_DONE_CONTENT)
        .map_err(|_| Error::invalid_params().data("plan gate write failed"))
}

async fn wait_for_gate_or_cancel(gate_dir: Option<&str>, file_name: &str) -> bool {
    let Some(dir) = gate_dir else {
        return CANCEL_RECEIVED.load(Ordering::SeqCst);
    };
    let gate_path = Path::new(dir).join(file_name);
    loop {
        if CANCEL_RECEIVED.load(Ordering::SeqCst) {
            return true;
        }
        if gate_path.is_file() {
            return false;
        }
        tokio::time::sleep(GATE_POLL_INTERVAL).await;
    }
}
