use std::sync::atomic::Ordering;

use agent_client_protocol::__private::serde_json::{Value, from_str, from_value, json};
use agent_client_protocol::v1::schema::{
    Diff, PermissionOption, PermissionOptionKind, PromptResponse, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, Terminal, ToolCallContent, ToolCallId,
    ToolCallLocation, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields, ToolKind,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Client, Result, UntypedMessage};

use super::{ALLOW_OPTION_ID, CANCEL_RECEIVED, REJECT_OPTION_ID, SESSION_ID, TOOL_CALL_ID};
use crate::options::ScriptOptions;

pub(super) fn request_permission_after(
    cx: ConnectionTo<Client>,
    permission_request: RequestPermissionRequest,
    responder: Responder<PromptResponse>,
    options: &ScriptOptions,
    after: impl FnOnce(ConnectionTo<Client>, Responder<PromptResponse>, String, bool) -> Result<()>
    + Send
    + 'static,
) -> Result<()> {
    let task_cx = cx.clone();
    let outcome_file = options.permission_outcome_file.clone();
    cx.spawn(async move {
        let permission = task_cx
            .clone()
            .send_request(permission_request)
            .block_task()
            .await?;
        let cancelled = CANCEL_RECEIVED.swap(false, Ordering::SeqCst);
        let choice = permission_choice(&permission.outcome);
        record_permission_outcome(outcome_file.as_deref(), &choice);
        after(task_cx, responder, choice, cancelled)
    })
}

pub(super) fn request_raw_permission_after(
    cx: ConnectionTo<Client>,
    tool_call: Value,
    responder: Responder<PromptResponse>,
    options: &ScriptOptions,
    after: impl FnOnce(ConnectionTo<Client>, Responder<PromptResponse>, String, bool) -> Result<()>
    + Send
    + 'static,
) -> Result<()> {
    let task_cx = cx.clone();
    let outcome_file = options.permission_outcome_file.clone();
    cx.spawn(async move {
        let params = json!({
            "sessionId": SESSION_ID,
            "toolCall": tool_call,
            "options": [
                {"optionId": ALLOW_OPTION_ID, "name": "Allow once", "kind": "allow_once"},
                {"optionId": REJECT_OPTION_ID, "name": "Reject once", "kind": "reject_once"},
            ],
        });
        let request = UntypedMessage::new("session/request_permission", params)?;
        let response = task_cx.clone().send_request(request).block_task().await?;
        let permission = from_value::<RequestPermissionResponse>(response).unwrap_or_else(|_| {
            RequestPermissionResponse::new(RequestPermissionOutcome::Cancelled)
        });
        let cancelled = CANCEL_RECEIVED.swap(false, Ordering::SeqCst);
        let choice = permission_choice(&permission.outcome);
        record_permission_outcome(outcome_file.as_deref(), &choice);
        after(task_cx, responder, choice, cancelled)
    })
}

pub(crate) fn record_permission_outcome(path: Option<&str>, choice: &str) {
    if let Some(path) = path {
        let _ = std::fs::write(path, choice);
    }
}

pub(crate) fn permission_choice(outcome: &RequestPermissionOutcome) -> String {
    match outcome {
        RequestPermissionOutcome::Selected(selected) => selected.option_id.to_string(),
        RequestPermissionOutcome::Cancelled => "cancelled".to_owned(),
        _ => "unknown".to_owned(),
    }
}

pub(crate) fn permission_request_for(
    options: &ScriptOptions,
    default_kind: ToolKind,
    title: &str,
) -> RequestPermissionRequest {
    permission_request(
        options.permission_kind.unwrap_or(default_kind),
        title,
        &options.permission_locations,
        options,
        options.permission_option_list(vec![
            PermissionOptionKind::AllowOnce,
            PermissionOptionKind::RejectOnce,
        ]),
    )
}

fn permission_request(
    kind: ToolKind,
    title: &str,
    locations: &[String],
    options: &ScriptOptions,
    option_kinds: Vec<PermissionOptionKind>,
) -> RequestPermissionRequest {
    let mut fields = if options.permission_id_only {
        ToolCallUpdateFields::new()
    } else {
        ToolCallUpdateFields::new()
            .title(title)
            .kind(kind)
            .status(ToolCallStatus::Pending)
    };
    if options.permission_blank_location {
        fields = fields.locations(vec![ToolCallLocation::new("")]);
    } else if !locations.is_empty() {
        let values = locations
            .iter()
            .map(|path| {
                if options.permission_nul_location {
                    ToolCallLocation::new(format!("{path}\0"))
                } else {
                    ToolCallLocation::new(path.as_str())
                }
            })
            .collect::<Vec<_>>();
        fields = fields.locations(values);
    }
    if !options.permission_diff_paths.is_empty() {
        let content: Vec<ToolCallContent> = options
            .permission_diff_paths
            .iter()
            .map(|path| ToolCallContent::Diff(Diff::new(path.as_str(), "scripted diff")))
            .collect();
        fields = fields.content(content);
    }
    if !options.permission_input_paths.is_empty() {
        let path = options
            .permission_input_paths
            .first()
            .cloned()
            .unwrap_or_default();
        let new_path = options
            .permission_input_paths
            .get(1)
            .cloned()
            .unwrap_or_default();
        fields = fields.raw_input(agent_client_protocol::__private::serde_json::json!({
            "path": path,
            "newPath": new_path,
        }));
    }
    if let Some(input) = &options.permission_input_json
        && let Ok(value) = from_str::<Value>(input)
    {
        fields = fields.raw_input(value);
    }
    if options.permission_unknown_content {
        fields = fields.content(vec![ToolCallContent::Terminal(Terminal::new(
            "scripted-terminal",
        ))]);
    }
    let tool_call = ToolCallUpdate::new(ToolCallId::new(TOOL_CALL_ID), fields);
    let options = option_kinds
        .into_iter()
        .map(permission_option_for)
        .collect();
    RequestPermissionRequest::new(SESSION_ID, tool_call, options)
}

fn permission_option_for(kind: PermissionOptionKind) -> PermissionOption {
    match kind {
        PermissionOptionKind::AllowOnce => PermissionOption::new(
            ALLOW_OPTION_ID,
            "Allow once",
            PermissionOptionKind::AllowOnce,
        ),
        PermissionOptionKind::AllowAlways => PermissionOption::new(
            "allow-always",
            "Allow always",
            PermissionOptionKind::AllowAlways,
        ),
        PermissionOptionKind::RejectOnce => PermissionOption::new(
            REJECT_OPTION_ID,
            "Reject once",
            PermissionOptionKind::RejectOnce,
        ),
        _ => PermissionOption::new(
            "reject-always",
            "Reject always",
            PermissionOptionKind::RejectAlways,
        ),
    }
}
