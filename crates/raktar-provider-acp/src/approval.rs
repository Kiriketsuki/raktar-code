//! Approval request data and permission option selection.

use agent_client_protocol::v1::schema::{
    PermissionOption, PermissionOptionKind, RequestPermissionOutcome, RequestPermissionResponse,
    SelectedPermissionOutcome, ToolCallUpdate, ToolKind,
};

/// Kind of operation that needs approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalKind {
    Command,
    FileRead,
    FileChange,
}

/// Pending approval request reported to the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequest {
    pub request_id: String,
    pub kind: ApprovalKind,
    pub prompt: String,
}

/// Answer to a pending approval request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalDecision {
    Approve,
    Decline,
}

pub(crate) fn kind_for_tool(tool_kind: ToolKind) -> ApprovalKind {
    match tool_kind {
        ToolKind::Read | ToolKind::Search | ToolKind::Fetch => ApprovalKind::FileRead,
        ToolKind::Edit | ToolKind::Delete | ToolKind::Move => ApprovalKind::FileChange,
        _ => ApprovalKind::Command,
    }
}

pub(crate) fn prompt_for_update(update: &ToolCallUpdate) -> String {
    if let Some(title) = update.fields.title.as_ref()
        && !title.is_empty()
    {
        return title.clone();
    }
    if let Some(input) = update.fields.raw_input.as_ref() {
        return input.to_string();
    }
    update.tool_call_id.to_string()
}

pub(crate) fn response_for(
    decision: ApprovalDecision,
    options: &[PermissionOption],
) -> RequestPermissionResponse {
    let wanted = match decision {
        ApprovalDecision::Approve => PermissionOptionKind::AllowOnce,
        ApprovalDecision::Decline => PermissionOptionKind::RejectOnce,
    };
    let selected = options.iter().find(|option| option.kind == wanted);
    let outcome = match selected {
        Some(option) => RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
            option.option_id.clone(),
        )),
        None => RequestPermissionOutcome::Cancelled,
    };
    RequestPermissionResponse::new(outcome)
}
