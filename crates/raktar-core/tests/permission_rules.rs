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
// Spec 05 B31 and A67.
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
// Spec 05 B32, B188 and A67.
fn b32_read_only_tool_call_needs_no_approval_request_in_each_mode() {
    let modes = [
        PermissionMode::AskFirst,
        PermissionMode::AcceptEdits,
        PermissionMode::RoutineActions,
        PermissionMode::Unrestricted,
    ];
    let paths = ChangedPaths::Unknown;
    for mode in modes {
        for kind in [ToolKind::Read, ToolKind::Search, ToolKind::Think] {
            assert_eq!(
                approval_outcome(mode, kind, &paths, &workspace_folder(), false),
                ApprovalOutcome::ApproveWithoutPerson
            );
        }
    }
}

#[test]
// Spec 05 B188 and A67.
fn b31_fetch_asks_under_ask_first_and_accept_edits() {
    let paths = ChangedPaths::Known(vec![inside_path("file.txt")]);
    for mode in [
        PermissionMode::AskFirst,
        PermissionMode::AcceptEdits,
        PermissionMode::RoutineActions,
    ] {
        assert_eq!(
            approval_outcome(mode, ToolKind::Fetch, &paths, &workspace_folder(), false),
            ApprovalOutcome::Request
        );
    }
    assert_eq!(
        approval_outcome(
            PermissionMode::Unrestricted,
            ToolKind::Fetch,
            &paths,
            &workspace_folder(),
            false
        ),
        ApprovalOutcome::ApproveWithoutPerson
    );
}

#[test]
// Spec 05 B188 and A67.
fn a67_unnamed_kind_asks_under_ask_first_and_accept_edits() {
    let paths = ChangedPaths::Known(vec![inside_path("file.txt")]);
    for mode in [PermissionMode::AskFirst, PermissionMode::AcceptEdits] {
        for kind in [ToolKind::Other, ToolKind::SwitchMode] {
            assert_eq!(
                approval_outcome(mode, kind, &paths, &workspace_folder(), false),
                ApprovalOutcome::Request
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

#[cfg(windows)]
#[test]
fn owner_rule_parent_dir_never_passes_the_check_with_windows_forms() {
    let folder = r"C:\work\project";
    let cases = [
        r"C:\work\project\src\..\file.txt",
        r"C:\work\project\src\..\..\other\file.txt",
        r"C:\work\project\src\..",
        r"C:\work\project\..",
        "C:/work/project/src/../../other/file.txt",
        "C:/work/project/src/..",
        "C:/work/project/..",
    ];
    for path in cases {
        let changed = ChangedPaths::Known(vec![path.to_string()]);
        assert!(!workspace_change_allowed(&changed, folder), "path {path}");
        assert_eq!(
            approval_outcome(
                PermissionMode::AcceptEdits,
                ToolKind::Edit,
                &changed,
                folder,
                false
            ),
            ApprovalOutcome::Request,
            "path {path}"
        );
    }
}

#[cfg(not(windows))]
#[test]
fn owner_rule_parent_dir_never_passes_the_check_with_linux_forms() {
    let folder = "/work/project";
    let cases = [
        "/work/project/src/../file.txt",
        "/work/project/src/../../other/file.txt",
        "/work/project/src/..",
        "/work/project/..",
    ];
    for path in cases {
        let changed = ChangedPaths::Known(vec![path.to_string()]);
        assert!(!workspace_change_allowed(&changed, folder), "path {path}");
        assert_eq!(
            approval_outcome(
                PermissionMode::AcceptEdits,
                ToolKind::Edit,
                &changed,
                folder,
                false
            ),
            ApprovalOutcome::Request,
            "path {path}"
        );
    }
}

#[test]
fn b35_b36_unrestricted_needs_no_request_unless_policy_denies() {
    let paths = ChangedPaths::Known(vec![inside_path("file.txt")]);
    assert_eq!(
        approval_outcome(
            PermissionMode::Unrestricted,
            ToolKind::Execute,
            &paths,
            &workspace_folder(),
            false
        ),
        ApprovalOutcome::ApproveWithoutPerson
    );
    assert_eq!(
        approval_outcome(
            PermissionMode::Unrestricted,
            ToolKind::Execute,
            &paths,
            &workspace_folder(),
            true
        ),
        ApprovalOutcome::DeclineByPolicy
    );
}

fn assert_git_path_asks(relative: &str) {
    let folder = workspace_folder();
    let changed = ChangedPaths::Known(vec![inside_path(relative)]);
    assert!(
        !workspace_change_allowed(&changed, &folder),
        "path {relative}"
    );
    assert_eq!(
        approval_outcome(
            PermissionMode::AcceptEdits,
            ToolKind::Edit,
            &changed,
            &folder,
            false
        ),
        ApprovalOutcome::Request,
        "path {relative}"
    );
}

#[test]
// Spec 05 B199 and A74.
fn b199_a74_git_hook_path_asks_under_accept_edits() {
    assert_git_path_asks(".git/hooks/pre-commit");
}

#[test]
// Spec 05 B199 and A74.
fn b199_a74_git_file_asks_under_accept_edits() {
    assert_git_path_asks(".git");
}

#[test]
// Spec 05 B199 and A74.
fn b199_a74_git_config_in_subfolder_asks_under_accept_edits() {
    assert_git_path_asks("sub/.git/config");
}

#[test]
// Spec 05 B199 and A74.
fn b199_a74_gitignore_and_github_pass_under_accept_edits() {
    let folder = workspace_folder();
    for relative in [".gitignore", ".github/workflows/ci.yml"] {
        let changed = ChangedPaths::Known(vec![inside_path(relative)]);
        assert!(
            workspace_change_allowed(&changed, &folder),
            "path {relative}"
        );
        assert_eq!(
            approval_outcome(
                PermissionMode::AcceptEdits,
                ToolKind::Edit,
                &changed,
                &folder,
                false
            ),
            ApprovalOutcome::ApproveWithoutPerson,
            "path {relative}"
        );
    }
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
// Spec 05 B199 and A74.
fn b199_a74_git_case_insensitive_part_asks() {
    assert_git_path_asks(".GIT/hooks/pre-commit");
}

#[cfg(windows)]
#[test]
// Spec 05 B199 and A74.
fn b199_a74_windows_git_trailing_dot_or_space_asks() {
    assert_git_path_asks(".git./config");
    assert_git_path_asks(".git /hooks/pre-commit");
}

#[test]
// Spec 05 B199 and the differential run C.
fn c_git_short_name_asks_under_accept_edits() {
    assert_git_path_asks("git~1/config");
    assert_git_path_asks("sub/GIT~1/config");
}

#[test]
// Spec 05 B195, B196 and A72: Routine actions runs as Ask first for the local agent.
fn owner_routine_actions_runs_as_ask_first() {
    let paths = ChangedPaths::Known(vec![inside_path("file.txt")]);
    for kind in [
        ToolKind::Execute,
        ToolKind::Fetch,
        ToolKind::Edit,
        ToolKind::Other,
    ] {
        assert_eq!(
            approval_outcome(
                PermissionMode::RoutineActions,
                kind,
                &paths,
                &workspace_folder(),
                false
            ),
            ApprovalOutcome::Request
        );
    }
    for kind in [ToolKind::Read, ToolKind::Search, ToolKind::Think] {
        assert_eq!(
            approval_outcome(
                PermissionMode::RoutineActions,
                kind,
                &paths,
                &workspace_folder(),
                false
            ),
            ApprovalOutcome::ApproveWithoutPerson
        );
    }
    assert_eq!(
        approval_outcome(
            PermissionMode::RoutineActions,
            ToolKind::Execute,
            &paths,
            &workspace_folder(),
            true
        ),
        ApprovalOutcome::DeclineByPolicy
    );
}
