mod cases;
mod peer;
mod pipe;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use raktar_messages::PermissionMode as MessageMode;
use raktar_provider_acp::{
    AcpConnection, AcpOptions, ApprovalDecision, ApprovalRequest, AutomaticAnswer,
    PermissionMode as DriverMode, TurnEvent, TurnRequest, TurnStatus, WorkStyle,
};
use tokio::sync::{mpsc, oneshot};

use cases::{Case, Marks, make_entries, system_supported};
use peer::{RequestInstruction, run_peer};
use pipe::memory_pipe;

pub use cases::CaseFile;

pub enum CaseOutcome {
    Ran,
    Skipped,
}

static NEXT_CASE: AtomicU64 = AtomicU64::new(0);

struct CaseHome {
    path: PathBuf,
}

impl CaseHome {
    fn new() -> Result<Self, String> {
        let index = NEXT_CASE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-approval-case-{}-{index}",
            std::process::id()
        ));
        fs::create_dir_all(&path).map_err(|error| format!("create case home: {error}"))?;
        Ok(Self { path })
    }
}

impl Drop for CaseHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub async fn run_case(case: &Case) -> Result<CaseOutcome, String> {
    if !system_supported(case) {
        return Ok(CaseOutcome::Skipped);
    }
    let home = CaseHome::new()?;
    let project = home.path.join("project");
    let outside = home.path.join("outside");
    fs::create_dir_all(&project).map_err(|error| format!("create project: {error}"))?;
    fs::create_dir_all(&outside).map_err(|error| format!("create outside: {error}"))?;
    let marks = Marks::new(project, outside, cases::SESSION_ID.to_owned());
    let Some(guards) = make_entries(case, &marks)? else {
        return Ok(CaseOutcome::Skipped);
    };
    let result = run_connection(case, &marks).await;
    drop(guards);
    result
}

async fn run_connection(case: &Case, marks: &Marks) -> Result<CaseOutcome, String> {
    let (client_pipe, agent_pipe) = memory_pipe();
    let (instructions_tx, instructions_rx) = mpsc::unbounded_channel();
    let (turn_ended_tx, turn_ended_rx) = mpsc::unbounded_channel();
    let (turn_done_tx, turn_done_rx) = mpsc::unbounded_channel();
    let (close_tx, close_rx) = oneshot::channel();
    let peer = run_peer(
        agent_pipe,
        case.clone(),
        marks.clone(),
        instructions_tx,
        turn_ended_rx,
        turn_done_tx,
        close_rx,
    );
    let client = run_client(
        client_pipe,
        case,
        marks,
        instructions_rx,
        turn_ended_tx,
        turn_done_rx,
        close_tx,
    );
    let (peer_result, client_result) = tokio::join!(peer, client);
    match (peer_result, client_result) {
        (Ok(()), Ok(())) => Ok(CaseOutcome::Ran),
        (peer_result, client_result) => {
            let mut errors = Vec::new();
            if let Err(error) = peer_result {
                errors.push(format!("peer: {error}"));
            }
            if let Err(error) = client_result {
                errors.push(format!("client: {error}"));
            }
            Err(errors.join(", "))
        }
    }
}

async fn run_client(
    client_pipe: pipe::PipeEnd,
    case: &Case,
    marks: &Marks,
    mut instructions: mpsc::UnboundedReceiver<RequestInstruction>,
    turn_ended: mpsc::UnboundedSender<()>,
    mut turn_done: mpsc::UnboundedReceiver<()>,
    close: oneshot::Sender<()>,
) -> Result<(), String> {
    let (driver_mode, message_mode) = parse_mode(&case.mode)?;
    let mut connection = AcpConnection::open(
        client_pipe.writer,
        client_pipe.reader,
        AcpOptions::default(),
    )
    .await
    .map_err(|error| format!("open driver connection: {error:?}"))?;
    connection
        .initialize()
        .await
        .map_err(|error| format!("initialize: {error:?}"))?;
    connection
        .open_session(marks.project())
        .await
        .map_err(|error| format!("open session: {error:?}"))?;
    for _ in &case.turns {
        connection
            .start_turn(TurnRequest {
                message: "Case".to_owned(),
                model: "default".to_owned(),
                permission_mode: driver_mode,
                work_style: WorkStyle::Normal,
            })
            .await
            .map_err(|error| format!("start turn: {error:?}"))?;
        run_turn(&mut connection, marks, message_mode, &mut instructions).await?;
        turn_ended
            .send(())
            .map_err(|_| "agent peer closed before the turn end".to_owned())?;
        turn_done
            .recv()
            .await
            .ok_or_else(|| "agent peer ended before the turn end".to_owned())?;
    }
    let _ = close.send(());
    let _ = connection.close();
    Ok(())
}

async fn run_turn(
    connection: &mut AcpConnection,
    marks: &Marks,
    message_mode: MessageMode,
    instructions: &mut mpsc::UnboundedReceiver<RequestInstruction>,
) -> Result<(), String> {
    loop {
        match connection
            .next_turn_event()
            .await
            .map_err(|error| format!("next turn event: {error:?}"))?
        {
            TurnEvent::Activity(_) => {}
            TurnEvent::ApprovalRequest(request) => {
                let instruction = instructions
                    .try_recv()
                    .map_err(|_| "unexpected approval request".to_owned())?;
                handle_approval(connection, &request, &instruction, marks, message_mode)?;
            }
            TurnEvent::End(end) => {
                if end.status != TurnStatus::Completed {
                    return Err(format!("turn ended with {:?}", end.status));
                }
                return Ok(());
            }
        }
    }
}

fn handle_approval(
    connection: &mut AcpConnection,
    request: &ApprovalRequest,
    instruction: &RequestInstruction,
    marks: &Marks,
    message_mode: MessageMode,
) -> Result<(), String> {
    let outcome = raktar_server::provider_worker::approval_outcome_for_case(
        message_mode,
        request.tool_kind,
        &request.changed_paths,
        &request.against_paths,
        &marks.project_text(),
    );
    match instruction.expect.as_str() {
        "ask" => {
            if outcome != raktar_core::ApprovalOutcome::Request {
                return Err(format!("rule gives {outcome:?} where the case asks"));
            }
            check_card(&request.prompt, instruction.card.as_ref())?;
            connection
                .answer_approval(&request.request_id, ApprovalDecision::Approve)
                .map_err(|error| format!("answer approval: {error:?}"))?;
        }
        "pass" => {
            if outcome != raktar_core::ApprovalOutcome::ApproveWithoutPerson {
                return Err(format!("rule gives {outcome:?} where the case passes"));
            }
            connection
                .answer_approval_automatic(&request.request_id, AutomaticAnswer::Allow)
                .map_err(|error| format!("automatic answer: {error:?}"))?;
        }
        other => return Err(format!("approval card for expect {other}")),
    }
    Ok(())
}

fn check_card(prompt: &str, card: Option<&serde_json::Value>) -> Result<(), String> {
    let Some(card) = card else {
        return Ok(());
    };
    let fields = card
        .as_object()
        .ok_or_else(|| "card is not a record".to_owned())?;
    if fields.is_empty() {
        return if prompt.trim().is_empty() {
            Err("empty card gave a blank prompt".to_owned())
        } else {
            Ok(())
        };
    }
    let (field, expected) = fields
        .iter()
        .next()
        .ok_or_else(|| "card has no field".to_owned())?;
    if fields.len() != 1 {
        return Err("card has more than one field".to_owned());
    }
    let expected = expected
        .as_str()
        .ok_or_else(|| format!("card field {field} is not text"))?;
    if prompt != expected {
        return Err(format!(
            "card shows {prompt:?} but expects {field} {expected:?}"
        ));
    }
    Ok(())
}

fn parse_mode(mode: &str) -> Result<(DriverMode, MessageMode), String> {
    match mode {
        "ask-first" => Ok((DriverMode::AskFirst, MessageMode::AskFirst)),
        "accept-edits" => Ok((DriverMode::AcceptEdits, MessageMode::AcceptEdits)),
        "routine-actions" => Ok((DriverMode::RoutineActions, MessageMode::RoutineActions)),
        "unrestricted" => Ok((DriverMode::Unrestricted, MessageMode::Unrestricted)),
        other => Err(format!("unknown mode {other}")),
    }
}
