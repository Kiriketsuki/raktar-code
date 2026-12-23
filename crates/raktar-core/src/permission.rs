//! Pure permission rules for provider tool calls.
//!
//! Rules: spec 05 B31 to B36 and B156.

use std::path::{Component, Path};

use raktar_messages::PermissionMode;

/// Spec 05 Data: at most this many tool call changed paths are readable.
pub const MAX_CHANGED_PATHS: usize = 256;

/// Kind of operation that needs an approval decision (spec 05 B31).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    Command,
    FileRead,
    FileChange,
}

/// Tool kind reported by the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    SwitchMode,
    Fetch,
    Other,
}

/// Changed paths of a tool call, or the fact that they are unknown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangedPaths {
    Known(Vec<String>),
    Unknown,
}

/// Outcome of the permission rules for one tool call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalOutcome {
    Request,
    ApproveWithoutPerson,
    DeclineByPolicy,
}

/// Spec 05 B31: map the tool kind to the request kind.
pub fn request_kind(tool_kind: ToolKind) -> RequestKind {
    match tool_kind {
        ToolKind::Read | ToolKind::Search | ToolKind::Fetch => RequestKind::FileRead,
        ToolKind::Edit | ToolKind::Delete | ToolKind::Move => RequestKind::FileChange,
        ToolKind::Execute | ToolKind::Think | ToolKind::SwitchMode | ToolKind::Other => {
            RequestKind::Command
        }
    }
}

/// Spec 05 B32 and B188: only read, search and think are read-only.
fn is_read_only_tool(tool_kind: ToolKind) -> bool {
    matches!(
        tool_kind,
        ToolKind::Read | ToolKind::Search | ToolKind::Think
    )
}

/// Spec 05 B32 to B36, B156 and B188: decide whether the engine asks a person or not.
pub fn approval_outcome(
    mode: PermissionMode,
    tool_kind: ToolKind,
    changed_paths: &ChangedPaths,
    workspace_folder: &str,
    policy_denied: bool,
) -> ApprovalOutcome {
    if policy_denied {
        return ApprovalOutcome::DeclineByPolicy;
    }
    let kind = request_kind(tool_kind);
    if is_read_only_tool(tool_kind) {
        return ApprovalOutcome::ApproveWithoutPerson;
    }
    match mode {
        // Spec 05 B195, B196 and A72: Routine actions runs as Ask first for the local agent.
        PermissionMode::AskFirst | PermissionMode::RoutineActions => ApprovalOutcome::Request,
        PermissionMode::AcceptEdits => {
            if kind == RequestKind::FileChange
                && workspace_change_allowed(changed_paths, workspace_folder)
            {
                ApprovalOutcome::ApproveWithoutPerson
            } else {
                ApprovalOutcome::Request
            }
        }
        PermissionMode::Unrestricted => ApprovalOutcome::ApproveWithoutPerson,
    }
}

/// Spec 05 B34 and B156: a file change is inside the workspace only when every
/// changed path is known, inside the workspace folder and has no `.git` part.
pub fn workspace_change_allowed(changed_paths: &ChangedPaths, workspace_folder: &str) -> bool {
    let ChangedPaths::Known(paths) = changed_paths else {
        return false;
    };
    if paths.is_empty() || paths.len() > MAX_CHANGED_PATHS {
        return false;
    }
    let folder = Path::new(workspace_folder);
    if workspace_folder.is_empty() || !folder.is_absolute() || has_parent_dir(folder) {
        return false;
    }
    let folder_components = folder.components().count();
    paths.iter().all(|raw_path| {
        let path = Path::new(raw_path);
        let inside = path.is_absolute()
            && !has_parent_dir(path)
            && path.starts_with(folder)
            && path.components().count() > folder_components;
        if !inside {
            return false;
        }
        path.strip_prefix(folder)
            .is_ok_and(|relative| !relative.components().any(is_git_component))
    })
}

/// Spec 05 B199: a path with a part named `.git`.
pub fn path_has_git_part(raw: &str) -> bool {
    Path::new(raw).components().any(is_git_component)
}

fn is_git_component(component: Component<'_>) -> bool {
    let Component::Normal(name) = component else {
        return false;
    };
    let Some(text) = name.to_str() else {
        return false;
    };
    let trimmed = if cfg!(windows) {
        text.trim_end_matches(['.', ' '])
    } else {
        text
    };
    if cfg!(any(windows, target_os = "macos")) {
        trimmed.eq_ignore_ascii_case(".git") || trimmed.eq_ignore_ascii_case("git~1")
    } else {
        trimmed == ".git" || trimmed.eq_ignore_ascii_case("git~1")
    }
}

fn has_parent_dir(path: &Path) -> bool {
    path.components()
        .any(|component| matches!(component, Component::ParentDir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b31_maps_each_tool_kind() {
        let cases = [
            (ToolKind::Execute, RequestKind::Command),
            (ToolKind::Read, RequestKind::FileRead),
            (ToolKind::Search, RequestKind::FileRead),
            (ToolKind::Fetch, RequestKind::FileRead),
            (ToolKind::Edit, RequestKind::FileChange),
            (ToolKind::Delete, RequestKind::FileChange),
            (ToolKind::Move, RequestKind::FileChange),
            (ToolKind::Think, RequestKind::Command),
            (ToolKind::SwitchMode, RequestKind::Command),
            (ToolKind::Other, RequestKind::Command),
        ];
        for (tool, expected) in cases {
            assert_eq!(request_kind(tool), expected);
        }
    }
}
