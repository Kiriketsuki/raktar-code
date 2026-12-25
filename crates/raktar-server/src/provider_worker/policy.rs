//! Pure policy rules of the provider worker.
//!
//! Rules: spec 05 B31 to B36, B156, B188 to B194, B110 and B111.

use raktar_core::{
    ApprovalOutcome, ChangedPaths, RequestKind, ToolKind, approval_outcome, request_kind,
};
use raktar_messages::{ApprovalDecision, PermissionMode};
use raktar_provider_acp::{
    ApprovalDecision as DriverDecision, ApprovalToolKind, AutomaticAnswer,
    ChangedPaths as DriverChangedPaths,
};

pub(super) fn map_tool_kind(kind: ApprovalToolKind) -> ToolKind {
    match kind {
        ApprovalToolKind::Read => ToolKind::Read,
        ApprovalToolKind::Edit => ToolKind::Edit,
        ApprovalToolKind::Delete => ToolKind::Delete,
        ApprovalToolKind::Move => ToolKind::Move,
        ApprovalToolKind::Search => ToolKind::Search,
        ApprovalToolKind::Execute => ToolKind::Execute,
        ApprovalToolKind::Think => ToolKind::Think,
        ApprovalToolKind::SwitchMode => ToolKind::SwitchMode,
        ApprovalToolKind::Fetch => ToolKind::Fetch,
        ApprovalToolKind::Other => ToolKind::Other,
    }
}

pub(super) fn map_changed_paths(paths: &DriverChangedPaths) -> ChangedPaths {
    match paths {
        DriverChangedPaths::Known(items) => ChangedPaths::Known(items.clone()),
        DriverChangedPaths::Unknown => ChangedPaths::Unknown,
    }
}

pub(super) fn map_decision(decision: ApprovalDecision) -> DriverDecision {
    match decision {
        ApprovalDecision::Approve => DriverDecision::Approve,
        ApprovalDecision::Decline => DriverDecision::Decline,
    }
}

pub(super) fn outcome_for(
    mode: PermissionMode,
    tool_kind: ApprovalToolKind,
    changed_paths: &DriverChangedPaths,
    against_paths: &DriverChangedPaths,
    folder: &str,
    policy_denied: bool,
) -> ApprovalOutcome {
    let core_kind = map_tool_kind(tool_kind);
    if !needs_path_resolution(mode, core_kind, policy_denied) {
        return approval_outcome(
            mode,
            core_kind,
            &ChangedPaths::Unknown,
            folder,
            policy_denied,
        );
    }
    let (resolved_folder, core_paths) =
        super::paths::resolved_inputs(changed_paths, against_paths, folder);
    approval_outcome(
        mode,
        core_kind,
        &core_paths,
        &resolved_folder,
        policy_denied,
    )
}

pub(super) async fn outcome_for_offloaded(
    mode: PermissionMode,
    tool_kind: ApprovalToolKind,
    changed_paths: &DriverChangedPaths,
    against_paths: &DriverChangedPaths,
    folder: &str,
    policy_denied: bool,
) -> ApprovalOutcome {
    let core_kind = map_tool_kind(tool_kind);
    if !needs_path_resolution(mode, core_kind, policy_denied) {
        return approval_outcome(
            mode,
            core_kind,
            &ChangedPaths::Unknown,
            folder,
            policy_denied,
        );
    }
    let changed = changed_paths.clone();
    let against = against_paths.clone();
    let folder = folder.to_owned();
    tokio::task::spawn_blocking(move || {
        outcome_for(mode, tool_kind, &changed, &against, &folder, policy_denied)
    })
    .await
    .unwrap_or_else(|_| {
        approval_outcome(mode, core_kind, &ChangedPaths::Unknown, "", policy_denied)
    })
}

fn needs_path_resolution(mode: PermissionMode, core_kind: ToolKind, policy_denied: bool) -> bool {
    !policy_denied
        && mode == PermissionMode::AcceptEdits
        && request_kind(core_kind) == RequestKind::FileChange
}

pub(super) fn automatic_answer(outcome: ApprovalOutcome) -> Option<AutomaticAnswer> {
    match outcome {
        ApprovalOutcome::ApproveWithoutPerson => Some(AutomaticAnswer::Allow),
        ApprovalOutcome::DeclineByPolicy => Some(AutomaticAnswer::Deny),
        ApprovalOutcome::Request => None,
    }
}

pub(super) fn request_kind_for(tool_kind: ApprovalToolKind) -> RequestKind {
    request_kind(map_tool_kind(tool_kind))
}

pub(super) fn request_kind_text(kind: RequestKind) -> &'static str {
    match kind {
        RequestKind::Command => raktar_messages::REQUEST_KIND_COMMAND,
        RequestKind::FileChange => raktar_messages::REQUEST_KIND_FILE_CHANGE,
        RequestKind::FileRead => raktar_messages::REQUEST_KIND_FILE_READ,
    }
}

pub(super) use super::error_text::{
    clean_agent_text, clean_error_code, clean_error_message, clean_load_error_log,
};
