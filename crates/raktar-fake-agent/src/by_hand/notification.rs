//! Session updates and approval requests for the by-hand agent.

use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    Content, ContentBlock, ContentChunk, PermissionOption, PermissionOptionKind,
    RequestPermissionOutcome, SessionNotification, SessionUpdate, TextContent, ToolCallContent,
    ToolCallId, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields,
};
use agent_client_protocol::{Client, Result};

use crate::{ALLOW_OPTION_ID, REJECT_OPTION_ID};

const ALLOW_OPTION_NAME: &str = "Allow once";
const REJECT_OPTION_NAME: &str = "Reject once";

pub(super) fn send_update(
    cx: &ConnectionTo<Client>,
    session_id: &str,
    update: SessionUpdate,
) -> Result<()> {
    cx.send_notification(SessionNotification::new(session_id.to_owned(), update))
}

pub(super) fn send_message(cx: &ConnectionTo<Client>, session_id: &str, text: &str) -> Result<()> {
    let chunk = ContentChunk::new(ContentBlock::Text(TextContent::new(text)));
    send_update(cx, session_id, SessionUpdate::AgentMessageChunk(chunk))
}

pub(super) fn send_tool_status(
    cx: &ConnectionTo<Client>,
    session_id: &str,
    tool_call_id: &str,
    status: ToolCallStatus,
) -> Result<()> {
    let update = ToolCallUpdate::new(
        ToolCallId::new(tool_call_id),
        ToolCallUpdateFields::new().status(status),
    );
    send_update(cx, session_id, SessionUpdate::ToolCallUpdate(update))
}

pub(super) fn send_tool_result(
    cx: &ConnectionTo<Client>,
    session_id: &str,
    tool_call_id: &str,
    status: ToolCallStatus,
    text: &str,
) -> Result<()> {
    let content = vec![ToolCallContent::Content(Content::new(ContentBlock::Text(
        TextContent::new(text),
    )))];
    let update = ToolCallUpdate::new(
        ToolCallId::new(tool_call_id),
        ToolCallUpdateFields::new().status(status).content(content),
    );
    send_update(cx, session_id, SessionUpdate::ToolCallUpdate(update))
}

pub(super) fn permission_options() -> Vec<PermissionOption> {
    vec![
        PermissionOption::new(
            ALLOW_OPTION_ID,
            ALLOW_OPTION_NAME,
            PermissionOptionKind::AllowOnce,
        ),
        PermissionOption::new(
            REJECT_OPTION_ID,
            REJECT_OPTION_NAME,
            PermissionOptionKind::RejectOnce,
        ),
    ]
}

pub(super) fn permission_choice(outcome: &RequestPermissionOutcome) -> String {
    match outcome {
        RequestPermissionOutcome::Selected(selected) => selected.option_id.to_string(),
        RequestPermissionOutcome::Cancelled => "cancelled".to_owned(),
        _ => "unknown".to_owned(),
    }
}

pub(super) fn is_allowed(outcome: &RequestPermissionOutcome) -> bool {
    matches!(
        outcome,
        RequestPermissionOutcome::Selected(selected)
            if selected.option_id.to_string() == ALLOW_OPTION_ID
    )
}
