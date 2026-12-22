use std::path::Path;
use std::time::Duration;

use agent_client_protocol::{AcpAgent, AcpAgentConfig};
use raktar_provider_acp::{
    AcpConnection, AcpOptions, ActivityBody, ActivityItemChange, ActivityKind, ActivityStatus,
    PermissionMode, TurnEvent, TurnRequest, TurnStatus, WorkStyle,
};

const TEST_TIMEOUT: Duration = Duration::from_secs(10);

#[tokio::test]
async fn full_turn_through_fake_agent_streams_text_and_closes_tool() {
    tokio::time::timeout(TEST_TIMEOUT, run_full_turn())
        .await
        .expect("full turn timed out")
        .expect("full turn failed");
}

async fn run_full_turn() -> Result<(), Box<dyn std::error::Error>> {
    let config = AcpAgentConfig::new(env!("CARGO_BIN_EXE_raktar-fake-agent")).args([
        "--turn-script",
        "full",
        "--models",
        "model-a=Alpha",
    ]);
    let agent = AcpAgent::new(config);
    let mut connection = AcpConnection::open_transport(agent, AcpOptions::default()).await?;
    let _initialize = connection.initialize().await?;
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let session = connection.open_session(folder).await?;
    assert_eq!(session.models.models.len(), 1);
    connection
        .start_turn(TurnRequest {
            message: "Run the full scripted turn".to_owned(),
            model: "model-a".to_owned(),
            permission_mode: PermissionMode::Unrestricted,
            work_style: WorkStyle::Normal,
        })
        .await?;

    let mut events = Vec::new();
    loop {
        let event = connection.next_turn_event().await?;
        let is_end = matches!(event, TurnEvent::End(_));
        events.push(event);
        if is_end {
            break;
        }
    }
    connection.close()?;
    assert_full_turn(&events);
    Ok(())
}

fn assert_full_turn(events: &[TurnEvent]) {
    assert_end(events);
    assert_streamed_text(events);
    assert_tool(events);
}

fn assert_end(events: &[TurnEvent]) {
    let end = events
        .iter()
        .find_map(|event| match event {
            TurnEvent::End(end) => Some(end),
            _ => None,
        })
        .expect("turn end");
    assert_eq!(end.status, TurnStatus::Completed);
    assert!(end.error_item.is_none());
}

fn assert_streamed_text(events: &[TurnEvent]) {
    let changes: Vec<&ActivityItemChange> = events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Activity(change) => Some(change),
            _ => None,
        })
        .collect();
    let messages: Vec<&ActivityItemChange> = changes
        .iter()
        .copied()
        .filter(|change| change.kind == ActivityKind::Message)
        .collect();
    let message_start = messages
        .iter()
        .copied()
        .find(|change| text(change) == "Stream")
        .expect("first streamed text");
    let message_growth = messages
        .iter()
        .copied()
        .find(|change| text(change) == "Streaming text.")
        .expect("grown streamed text");
    assert_eq!(message_start.item_id, message_growth.item_id);
    assert!(message_start.streaming);
    assert!(message_growth.streaming);
    let message_end = messages
        .iter()
        .copied()
        .find(|change| change.item_id == message_start.item_id && !change.streaming)
        .expect("completed streamed text");
    assert_eq!(message_end.status, ActivityStatus::Completed);
    assert!(messages.iter().any(|change| text(change) == "Done."));
}

fn assert_tool(events: &[TurnEvent]) {
    let tool = events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Activity(change) => Some(change),
            _ => None,
        })
        .rfind(|change| change.kind == ActivityKind::Command)
        .expect("tool item");
    assert_eq!(tool.status, ActivityStatus::Completed);
    assert!(!tool.streaming);
    match &tool.body {
        ActivityBody::Tool {
            title,
            input,
            output,
        } => {
            assert_eq!(title, "Run scripted tool");
            assert!(
                input
                    .as_deref()
                    .is_some_and(|value| value.contains("echo hello"))
            );
            assert_eq!(output.as_deref(), Some("hello"));
        }
        other => panic!("expected tool body, got {other:?}"),
    }
}

fn text(change: &ActivityItemChange) -> &str {
    match &change.body {
        ActivityBody::Text { text } => text,
        _ => "",
    }
}
