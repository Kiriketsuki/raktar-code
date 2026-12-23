use raktar_core::{
    ApprovalOutcome, ChangedPaths, MAX_CHANGED_PATHS, RequestKind, ToolKind, approval_outcome,
    request_kind, workspace_change_allowed,
};
use raktar_messages::PermissionMode;

fn workspace_folder() -> String {
    std::env::temp_dir()
        .join("raktar-permission-workspace")
        .to_string_lossy()
        .into_owned()
}

fn inside_path(name: &str) -> String {
    std::env::temp_dir()
        .join("raktar-permission-workspace")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

fn outside_path(name: &str) -> String {
    std::env::temp_dir()
        .join("raktar-permission-other")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

#[test]
fn b31_maps_each_tool_kind_to_a_request_kind() {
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
    for (tool_kind, expected) in cases {
        assert_eq!(request_kind(tool_kind), expected);
    }
}

#[test]
fn b32_read_only_tool_call_needs_no_approval_request_in_each_mode() {
    let modes = [
        PermissionMode::AskFirst,
        PermissionMode::AcceptEdits,
        PermissionMode::RoutineActions,
        PermissionMode::Unrestricted,
    ];
    let paths = ChangedPaths::Unknown;
    for mode in modes {
        for kind in [ToolKind::Read, ToolKind::Search, ToolKind::Fetch] {
            assert_eq!(
                approval_outcome(mode, kind, &paths, &workspace_folder(), false),
                ApprovalOutcome::ApproveWithoutPerson
            );
        }
    }
}

#[test]
fn b33_ask_first_asks_for_each_non_read_operation() {
    let paths = ChangedPaths::Known(vec![inside_path("file.txt")]);
    for kind in [
        ToolKind::Execute,
        ToolKind::Edit,
        ToolKind::Delete,
        ToolKind::Move,
    ] {
        assert_eq!(
            approval_outcome(
                PermissionMode::AskFirst,
                kind,
                &paths,
                &workspace_folder(),
                false
            ),
            ApprovalOutcome::Request
        );
    }
}

#[test]
fn b34_b156_accept_edits_checks_workspace_paths() {
    let folder = workspace_folder();
    let inside = ChangedPaths::Known(vec![inside_path("src/lib.rs")]);
    assert_eq!(
        approval_outcome(
            PermissionMode::AcceptEdits,
            ToolKind::Edit,
            &inside,
            &folder,
            false
        ),
        ApprovalOutcome::ApproveWithoutPerson
    );
    let outside = ChangedPaths::Known(vec![outside_path("other.txt")]);
    assert_eq!(
        approval_outcome(
            PermissionMode::AcceptEdits,
            ToolKind::Edit,
            &outside,
            &folder,
            false
        ),
        ApprovalOutcome::Request
    );
    assert_eq!(
        approval_outcome(
            PermissionMode::AcceptEdits,
            ToolKind::Edit,
            &ChangedPaths::Unknown,
            &folder,
            false
        ),
        ApprovalOutcome::Request
    );
    assert_eq!(
        approval_outcome(
            PermissionMode::AcceptEdits,
            ToolKind::Execute,
            &inside,
            &folder,
            false
        ),
        ApprovalOutcome::Request
    );
    let mut mixed = ChangedPaths::Known(vec![inside_path("a.txt")]);
    if let ChangedPaths::Known(list) = &mut mixed {
        list.push(outside_path("b.txt"));
    }
    assert_eq!(
        approval_outcome(
            PermissionMode::AcceptEdits,
            ToolKind::Edit,
            &mixed,
            &folder,
            false
        ),
        ApprovalOutcome::Request
    );
}

#[test]
fn b156_unknown_and_over_limit_paths_never_pass_the_folder_check() {
    let folder = workspace_folder();
    assert!(!workspace_change_allowed(&ChangedPaths::Unknown, &folder));
    assert!(!workspace_change_allowed(
        &ChangedPaths::Known(Vec::new()),
        &folder
    ));
    let many: Vec<String> = (0..=MAX_CHANGED_PATHS)
        .map(|index| inside_path(&format!("file-{index}.txt")))
        .collect();
    assert!(!workspace_change_allowed(
        &ChangedPaths::Known(many),
        &folder
    ));
}

#[test]
fn b35_b36_routine_and_unrestricted_need_no_request_unless_policy_denies() {
    let paths = ChangedPaths::Known(vec![inside_path("file.txt")]);
    for mode in [PermissionMode::RoutineActions, PermissionMode::Unrestricted] {
        assert_eq!(
            approval_outcome(mode, ToolKind::Execute, &paths, &workspace_folder(), false),
            ApprovalOutcome::ApproveWithoutPerson
        );
        assert_eq!(
            approval_outcome(mode, ToolKind::Execute, &paths, &workspace_folder(), true),
            ApprovalOutcome::DeclineByPolicy
        );
    }
}
