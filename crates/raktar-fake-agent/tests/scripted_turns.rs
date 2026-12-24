use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    ContentBlock, InitializeRequest, NewSessionRequest, PlanUpdateContent, PromptRequest,
    PromptResponse, SessionNotification, SessionUpdate, StopReason, TextContent,
};
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Client, ErrorCode};

const TEST_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Default, Clone)]
struct TurnLog {
    updates: Vec<SessionUpdate>,
    response: Option<PromptResponse>,
    prompt_error: Option<agent_client_protocol::Error>,
}

async fn run_script(args: &[&str]) -> Result<TurnLog, agent_client_protocol::Error> {
    let config =
        AcpAgentConfig::new(env!("CARGO_BIN_EXE_raktar-fake-agent")).args(args.iter().copied());
    let log = Arc::new(Mutex::new(TurnLog::default()));
    let notification_log = Arc::clone(&log);
    let result_log = Arc::clone(&log);
    let agent = AcpAgent::new(config);
    Client
        .v1()
        .name("raktar-fake-agent-test")
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                notification_log
                    .lock()
                    .expect("turn log lock")
                    .updates
                    .push(notification.update);
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(agent, async |cx| {
            let _initialize = cx
                .send_request(InitializeRequest::new(ProtocolVersion::V1))
                .block_task()
                .await?;
            let session = cx
                .send_request(NewSessionRequest::new(env!("CARGO_MANIFEST_DIR")))
                .block_task()
                .await?;
            let prompt = cx
                .send_request(PromptRequest::new(
                    session.session_id,
                    vec![ContentBlock::Text(TextContent::new("Run scripted turn"))],
                ))
                .block_task()
                .await;
            let mut log = result_log.lock().expect("turn log lock");
            match prompt {
                Ok(response) => log.response = Some(response),
                Err(error) => log.prompt_error = Some(error),
            }
            Ok(())
        })
        .await?;
    Ok(log.lock().expect("turn log lock").clone())
}

#[tokio::test]
async fn scripted_turns_return_each_stop_reason() {
    let cases = [
        (&["--turn-script", "end-turn"][..], StopReason::EndTurn),
        (&["--turn-script", "max-tokens"][..], StopReason::MaxTokens),
        (
            &["--turn-script", "max-turn-requests"][..],
            StopReason::MaxTurnRequests,
        ),
        (&["--turn-script", "refusal"][..], StopReason::Refusal),
        (&["--turn-script", "cancelled"][..], StopReason::Cancelled),
    ];
    for (args, expected) in cases {
        let log = tokio::time::timeout(TEST_TIMEOUT, run_script(args))
            .await
            .expect("scripted turn timed out")
            .expect("scripted agent run");
        assert_eq!(
            log.response.expect("prompt response").stop_reason,
            expected,
            "args: {args:?}"
        );
    }
}

#[tokio::test]
async fn scripted_turn_streams_reasoning() {
    let log = tokio::time::timeout(TEST_TIMEOUT, run_script(&["--turn-script", "reasoning"]))
        .await
        .expect("timeout")
        .expect("agent run");
    assert!(log.updates.iter().any(
        |update| matches!(update, SessionUpdate::AgentThoughtChunk(chunk) if chunk_text(chunk) == Some("Thinking ")))
    );
    assert!(log.updates.iter().any(
        |update| matches!(update, SessionUpdate::AgentMessageChunk(chunk) if chunk_text(chunk) == Some("Done.")))
    );
}

#[tokio::test]
async fn scripted_turn_streams_plan_changes() {
    let log = tokio::time::timeout(TEST_TIMEOUT, run_script(&["--turn-script", "plan"]))
        .await
        .expect("timeout")
        .expect("agent run");
    assert!(
        log.updates
            .iter()
            .any(|update| matches!(update, SessionUpdate::Plan(_)))
    );
    assert!(log.updates.iter().any(|update| matches!(
        update,
        SessionUpdate::PlanUpdate(update) if matches!(update.plan, PlanUpdateContent::Items(_))
    )));
    assert!(log.updates.iter().any(|update| matches!(
        update,
        SessionUpdate::PlanUpdate(update) if matches!(update.plan, PlanUpdateContent::Markdown(_))
    )));
    assert!(
        log.updates
            .iter()
            .any(|update| matches!(update, SessionUpdate::PlanRemoved(_)))
    );
}

#[tokio::test]
async fn scripted_turn_reports_tool_failure() {
    let log = tokio::time::timeout(TEST_TIMEOUT, run_script(&["--turn-script", "tool-failure"]))
        .await
        .expect("timeout")
        .expect("agent run");
    assert!(log.updates.iter().any(|update| match update {
        SessionUpdate::ToolCallUpdate(update) =>
            update.fields.status == Some(agent_client_protocol::v1::schema::ToolCallStatus::Failed),
        _ => false,
    }));
}

#[tokio::test]
async fn scripted_turn_returns_prompt_error() {
    let log = tokio::time::timeout(TEST_TIMEOUT, run_script(&["--turn-script", "prompt-error"]))
        .await
        .expect("timeout")
        .expect("agent run");
    let error = log.prompt_error.expect("prompt error");
    assert_eq!(error.code, ErrorCode::INTERNAL_ERROR);
    assert_eq!(error.message, "The scripted prompt failed.");
}

#[tokio::test]
async fn scripted_turn_returns_custom_prompt_error_fields() {
    let log = tokio::time::timeout(
        TEST_TIMEOUT,
        run_script(&[
            "--turn-script",
            "prompt-error",
            "--prompt-error-message",
            "Custom scripted failure.",
            "--prompt-error-code",
            "-32099",
            "--prompt-error-data",
            "{\"detail\":\"scripted-data\"}",
        ]),
    )
    .await
    .expect("timeout")
    .expect("agent run");
    let error = log.prompt_error.expect("prompt error");
    assert_eq!(error.code, ErrorCode::new(-32099));
    assert_eq!(error.message, "Custom scripted failure.");
    let data = error.data.expect("error data");
    assert_eq!(data["detail"].as_str(), Some("scripted-data"));
}

#[tokio::test]
async fn scripted_turn_exits_during_turn() {
    let result = tokio::time::timeout(
        TEST_TIMEOUT,
        run_script(&["--turn-script", "exit-during-turn"]),
    )
    .await
    .expect("timeout");
    let log = result.expect("run should finish after the agent exit");
    assert!(log.prompt_error.is_some());
}

fn chunk_text(chunk: &agent_client_protocol::v1::schema::ContentChunk) -> Option<&str> {
    match &chunk.content {
        ContentBlock::Text(text) => Some(text.text.as_str()),
        _ => None,
    }
}
