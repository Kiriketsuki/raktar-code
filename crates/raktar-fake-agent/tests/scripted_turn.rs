use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    ContentBlock, InitializeRequest, InitializeResponse, NewSessionRequest, PermissionOptionId,
    PermissionOptionKind, PromptRequest, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse, SelectedPermissionOutcome, SessionNotification, SessionUpdate,
    StopReason, TextContent, ToolCallStatus,
};
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Client, Error};

const TEST_TIMEOUT: Duration = Duration::from_secs(10);
const SESSION_ID: &str = "scripted-session";
const TOOL_CALL_ID: &str = "scripted-tool";
const ALLOW_OPTION_ID: &str = "allow-once";
const REJECT_OPTION_ID: &str = "reject-once";
const FIRST_CHUNK: &str = "Running the scripted tool.";

#[derive(Default)]
struct ScriptLog {
    updates: Vec<SessionUpdate>,
    permission_requests: Vec<RequestPermissionRequest>,
    selected_option: Option<PermissionOptionId>,
}

fn chunk_text(update: &SessionUpdate) -> Option<&str> {
    match update {
        SessionUpdate::AgentMessageChunk(chunk) => match &chunk.content {
            ContentBlock::Text(text) => Some(text.text.as_str()),
            _ => None,
        },
        _ => None,
    }
}

async fn run_turn(reject_permission: bool) -> Result<(), Error> {
    let log = Arc::new(Mutex::new(ScriptLog::default()));
    let client_log = Arc::clone(&log);
    let request_log = Arc::clone(&log);
    let agent = AcpAgent::new(AcpAgentConfig::new(env!("CARGO_BIN_EXE_raktar-fake-agent")));

    let (initialize, session, prompt) = Client
        .v1()
        .name("raktar-fake-agent-test")
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                client_log
                    .lock()
                    .expect("script log lock")
                    .updates
                    .push(notification.update);
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _cx| {
                let wanted_kind = if reject_permission {
                    PermissionOptionKind::RejectOnce
                } else {
                    PermissionOptionKind::AllowOnce
                };
                let selected = request
                    .options
                    .iter()
                    .find(|option| option.kind == wanted_kind)
                    .map(|option| option.option_id.clone());
                {
                    let mut log = request_log.lock().expect("script log lock");
                    log.permission_requests.push(request);
                    log.selected_option = selected.clone();
                }
                match selected {
                    Some(option_id) => responder.respond(RequestPermissionResponse::new(
                        RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
                            option_id,
                        )),
                    )),
                    None => responder.respond(RequestPermissionResponse::new(
                        RequestPermissionOutcome::Cancelled,
                    )),
                }
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(agent, async |cx| {
            let initialize = cx
                .send_request(InitializeRequest::new(ProtocolVersion::V1))
                .block_task()
                .await?;
            let session = cx
                .send_request(NewSessionRequest::new(env!("CARGO_MANIFEST_DIR")))
                .block_task()
                .await?;
            let prompt = cx
                .send_request(PromptRequest::new(
                    session.session_id.clone(),
                    vec![ContentBlock::Text(TextContent::new(
                        "Run the scripted turn",
                    ))],
                ))
                .block_task()
                .await?;
            Ok((initialize, session, prompt))
        })
        .await?;

    assert_initialize(&initialize);
    assert_eq!(session.session_id.to_string(), SESSION_ID);
    assert_eq!(prompt.stop_reason, StopReason::EndTurn);

    let log = log.lock().expect("script log lock");
    assert_eq!(log.permission_requests.len(), 1);
    let request = &log.permission_requests[0];
    assert_eq!(request.session_id.to_string(), SESSION_ID);
    assert_eq!(request.tool_call.tool_call_id.to_string(), TOOL_CALL_ID);
    assert_eq!(request.options.len(), 2);
    assert!(
        request
            .options
            .iter()
            .any(|option| option.kind == PermissionOptionKind::AllowOnce)
    );
    assert!(
        request
            .options
            .iter()
            .any(|option| option.kind == PermissionOptionKind::RejectOnce)
    );

    let expected_option = if reject_permission {
        REJECT_OPTION_ID
    } else {
        ALLOW_OPTION_ID
    };
    let selected = log.selected_option.as_ref().expect("selected option");
    assert_eq!(selected.to_string(), expected_option);

    assert_eq!(log.updates.len(), 4, "updates: {:?}", log.updates);
    assert_eq!(chunk_text(&log.updates[0]), Some(FIRST_CHUNK));
    match &log.updates[1] {
        SessionUpdate::ToolCall(call) => {
            assert_eq!(call.tool_call_id.to_string(), TOOL_CALL_ID);
        }
        other => panic!("expected tool call, got {other:?}"),
    }
    match &log.updates[2] {
        SessionUpdate::ToolCallUpdate(update) => {
            assert_eq!(update.tool_call_id.to_string(), TOOL_CALL_ID);
            assert_eq!(update.fields.status, Some(ToolCallStatus::InProgress));
        }
        other => panic!("expected tool call update, got {other:?}"),
    }
    assert_eq!(
        chunk_text(&log.updates[3]),
        Some(format!("Permission choice: {expected_option}").as_str())
    );
    Ok(())
}

fn assert_initialize(response: &InitializeResponse) {
    assert_eq!(response.protocol_version, ProtocolVersion::V1);
    let info = response.agent_info.as_ref().expect("agent info");
    assert_eq!(info.name, "raktar-fake-agent");
    assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
}

#[tokio::test]
async fn scripted_turn_accepts_permission() {
    tokio::time::timeout(TEST_TIMEOUT, run_turn(false))
        .await
        .expect("scripted turn timed out")
        .expect("scripted turn failed");
}

#[tokio::test]
async fn scripted_turn_rejects_permission() {
    tokio::time::timeout(TEST_TIMEOUT, run_turn(true))
        .await
        .expect("scripted turn timed out")
        .expect("scripted turn failed");
}
