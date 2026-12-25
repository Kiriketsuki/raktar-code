use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    ContentBlock, ContentChunk, PlanEntry, PlanEntryPriority, PlanEntryStatus, PlanRemoved,
    PlanUpdate, PlanUpdateContent, PromptResponse, SessionUpdate, StopReason, TextContent,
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
const PLAN_FOUR_REMOVED_ID: &str = "plan-four-removed";
const PLAN_FOUR_EMPTY_ID: &str = "plan-four-empty";
const PLAN_FOUR_CANCELLED_ID: &str = "plan-four-cancelled";
const PLAN_FIRST_CANCELLED_ID: &str = "plan-first-cancelled";
const PLAN_COMPLETED_EMPTY_ID: &str = "plan-completed-empty";
const FINAL_ANSWER_TEXT: &str = "Final answer.";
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
const STEP_FOUR_ONE: &str = "Step one done";
const STEP_FOUR_TWO: &str = "Step two running";
const STEP_FOUR_THREE: &str = "Step three pending";
const STEP_FOUR_FOUR: &str = "Step four pending";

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

pub(crate) fn handle_plan_four_removed_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    let gate_dir = options.plan_gate_dir.clone();
    let task_cx = cx.clone();
    cx.spawn(async move { run_plan_four_removed(&task_cx, responder, gate_dir.as_deref()).await })
}

pub(crate) fn handle_plan_four_then_empty_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    let gate_dir = options.plan_gate_dir.clone();
    let task_cx = cx.clone();
    cx.spawn(
        async move { run_plan_four_then_empty(&task_cx, responder, gate_dir.as_deref()).await },
    )
}

pub(crate) fn handle_plan_four_then_cancelled_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    let gate_dir = options.plan_gate_dir.clone();
    let task_cx = cx.clone();
    cx.spawn(
        async move { run_plan_four_then_cancelled(&task_cx, responder, gate_dir.as_deref()).await },
    )
}

pub(crate) fn handle_plan_first_cancelled_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
) -> Result<()> {
    send_updates(&cx, &[final_answer_chunk()])?;
    cx.send_notification(all_cancelled_raw_update(PLAN_FIRST_CANCELLED_ID)?)?;
    responder.respond(PromptResponse::new(StopReason::EndTurn))
}

pub(crate) fn handle_plan_completed_then_empty_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    let gate_dir = options.plan_gate_dir.clone();
    let task_cx = cx.clone();
    cx.spawn(async move {
        run_plan_completed_then_empty(&task_cx, responder, gate_dir.as_deref()).await
    })
}

async fn run_plan_completed_then_empty(
    cx: &ConnectionTo<Client>,
    responder: Responder<PromptResponse>,
    gate_dir: Option<&str>,
) -> Result<()> {
    send_updates(
        cx,
        &[all_completed_four_steps_update(PLAN_COMPLETED_EMPTY_ID)],
    )?;
    write_stage_done(gate_dir, STAGE_1_DONE)?;
    if wait_for_gate_or_cancel(gate_dir, STAGE_2_GO).await {
        return responder.respond(PromptResponse::new(StopReason::Cancelled));
    }
    let empty = SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
        PLAN_COMPLETED_EMPTY_ID,
        Vec::new(),
    )));
    send_updates(cx, &[empty])?;
    write_stage_done(gate_dir, STAGE_2_DONE)?;
    finish_after_gate(responder, gate_dir).await
}

fn all_completed_four_steps_update(plan_id: &str) -> SessionUpdate {
    SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
        plan_id.to_owned(),
        vec![
            PlanEntry::new(
                STEP_FOUR_ONE,
                PlanEntryPriority::High,
                PlanEntryStatus::Completed,
            ),
            PlanEntry::new(
                STEP_FOUR_TWO,
                PlanEntryPriority::High,
                PlanEntryStatus::Completed,
            ),
            PlanEntry::new(
                STEP_FOUR_THREE,
                PlanEntryPriority::Medium,
                PlanEntryStatus::Completed,
            ),
            PlanEntry::new(
                STEP_FOUR_FOUR,
                PlanEntryPriority::Low,
                PlanEntryStatus::Completed,
            ),
        ],
    )))
}

async fn run_plan_four_removed(
    cx: &ConnectionTo<Client>,
    responder: Responder<PromptResponse>,
    gate_dir: Option<&str>,
) -> Result<()> {
    send_updates(
        cx,
        &[
            final_answer_chunk(),
            four_steps_update(PLAN_FOUR_REMOVED_ID),
        ],
    )?;
    write_stage_done(gate_dir, STAGE_1_DONE)?;
    if wait_for_gate_or_cancel(gate_dir, STAGE_2_GO).await {
        return responder.respond(PromptResponse::new(StopReason::Cancelled));
    }
    send_updates(
        cx,
        &[SessionUpdate::PlanRemoved(PlanRemoved::new(
            PLAN_FOUR_REMOVED_ID,
        ))],
    )?;
    write_stage_done(gate_dir, STAGE_2_DONE)?;
    finish_after_gate(responder, gate_dir).await
}

async fn run_plan_four_then_empty(
    cx: &ConnectionTo<Client>,
    responder: Responder<PromptResponse>,
    gate_dir: Option<&str>,
) -> Result<()> {
    send_updates(
        cx,
        &[final_answer_chunk(), four_steps_update(PLAN_FOUR_EMPTY_ID)],
    )?;
    write_stage_done(gate_dir, STAGE_1_DONE)?;
    if wait_for_gate_or_cancel(gate_dir, STAGE_2_GO).await {
        return responder.respond(PromptResponse::new(StopReason::Cancelled));
    }
    let empty = SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
        PLAN_FOUR_EMPTY_ID,
        Vec::new(),
    )));
    send_updates(cx, &[empty])?;
    write_stage_done(gate_dir, STAGE_2_DONE)?;
    finish_after_gate(responder, gate_dir).await
}

async fn run_plan_four_then_cancelled(
    cx: &ConnectionTo<Client>,
    responder: Responder<PromptResponse>,
    gate_dir: Option<&str>,
) -> Result<()> {
    send_updates(
        cx,
        &[
            final_answer_chunk(),
            four_steps_update(PLAN_FOUR_CANCELLED_ID),
        ],
    )?;
    write_stage_done(gate_dir, STAGE_1_DONE)?;
    if wait_for_gate_or_cancel(gate_dir, STAGE_2_GO).await {
        return responder.respond(PromptResponse::new(StopReason::Cancelled));
    }
    cx.send_notification(all_cancelled_raw_update(PLAN_FOUR_CANCELLED_ID)?)?;
    write_stage_done(gate_dir, STAGE_2_DONE)?;
    finish_after_gate(responder, gate_dir).await
}

async fn finish_after_gate(
    responder: Responder<PromptResponse>,
    gate_dir: Option<&str>,
) -> Result<()> {
    let reason = if wait_for_gate_or_cancel(gate_dir, STAGE_3_GO).await {
        StopReason::Cancelled
    } else {
        StopReason::EndTurn
    };
    responder.respond(PromptResponse::new(reason))
}

fn final_answer_chunk() -> SessionUpdate {
    SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(TextContent::new(
        FINAL_ANSWER_TEXT,
    ))))
}

fn all_cancelled_raw_update(plan_id: &str) -> Result<UntypedMessage> {
    UntypedMessage::new(
        SESSION_UPDATE_METHOD,
        json!({
            "sessionId": current_session_id(),
            "update": {
                "sessionUpdate": "plan_update",
                "plan": {
                    "type": "items",
                    "planId": plan_id,
                    "entries": [
                        {
                            "content": STEP_FOUR_ONE,
                            "priority": "high",
                            "status": "cancelled",
                        },
                        {
                            "content": STEP_FOUR_TWO,
                            "priority": "medium",
                            "status": "cancelled",
                        },
                    ],
                },
            },
        }),
    )
}

fn four_steps_update(plan_id: &str) -> SessionUpdate {
    SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
        plan_id.to_owned(),
        vec![
            PlanEntry::new(
                STEP_FOUR_ONE,
                PlanEntryPriority::High,
                PlanEntryStatus::Completed,
            ),
            PlanEntry::new(
                STEP_FOUR_TWO,
                PlanEntryPriority::High,
                PlanEntryStatus::InProgress,
            ),
            PlanEntry::new(
                STEP_FOUR_THREE,
                PlanEntryPriority::Medium,
                PlanEntryStatus::Pending,
            ),
            PlanEntry::new(
                STEP_FOUR_FOUR,
                PlanEntryPriority::Low,
                PlanEntryStatus::Pending,
            ),
        ],
    )))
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
