use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    ContentBlock, ContentChunk, MessageId, SessionNotification, SessionUpdate, TextContent,
    ToolCallId, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields,
};
use agent_client_protocol::{Client, Result};

use crate::current_session_id;
use crate::options::ScriptOptions;

pub(crate) fn log_request(options: &ScriptOptions, method: &str) {
    let Some(path) = &options.request_log else {
        return;
    };
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        use std::io::Write as _;
        // Write the full line in one call so concurrent processes do not interleave bytes.
        let line = format!("{method}\n");
        let _ = file.write_all(line.as_bytes());
    }
}

pub(crate) fn send_updates(cx: &ConnectionTo<Client>, updates: &[SessionUpdate]) -> Result<()> {
    for update in updates {
        cx.send_notification(SessionNotification::new(
            current_session_id(),
            update.clone(),
        ))?;
    }
    Ok(())
}

pub(crate) fn message_chunk(text: &str) -> SessionUpdate {
    SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(TextContent::new(
        text,
    ))))
}

pub(crate) fn message_chunk_with_id(text: &str, message_id: &'static str) -> SessionUpdate {
    let id = MessageId::from(message_id);
    SessionUpdate::AgentMessageChunk(
        ContentChunk::new(ContentBlock::Text(TextContent::new(text))).message_id(id),
    )
}

pub(crate) fn thought_chunk(text: &str) -> SessionUpdate {
    SessionUpdate::AgentThoughtChunk(ContentChunk::new(ContentBlock::Text(TextContent::new(
        text,
    ))))
}

pub(crate) fn tool_status_update(tool_call_id: &str, status: ToolCallStatus) -> SessionUpdate {
    SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
        ToolCallId::new(tool_call_id),
        ToolCallUpdateFields::new().status(status),
    ))
}
