//! Unit tests for the pure one-file diff view model.

use std::sync::Arc;

use raktar_client::{ClientError, FileChange, FileChangeKind, FileDiffResult};
use raktar_wire::{ErrorPayload, ErrorTag};
use serde_json::json;

use super::*;
use crate::code_tokenizer::{TokenKind, reset_tokenize_calls, tokenize_call_count};

fn error_with_details(details: serde_json::Value) -> ClientError {
    let map = details.as_object().cloned().unwrap_or_default();
    ClientError::server(
        ErrorPayload::new(ErrorTag::InvalidRequest, "the diff could not be read").with_details(map),
    )
}

fn sample_result(change_kind: FileChangeKind, patch: &str, is_truncated: bool) -> FileDiffResult {
    let previous_path = (change_kind == FileChangeKind::Renamed).then(|| "old.rs".to_string());
    FileDiffResult {
        file_change: Some(FileChange {
            path: "src/main.rs".to_string(),
            previous_path,
            change_kind,
            added_lines: 2,
            removed_lines: 1,
        }),
        patch: patch.to_string(),
        is_truncated,
    }
}

#[test]
fn b34_b35_b36_b37_defaults_and_local_toggles() {
    let mut tab = FileDiffTab::default();
    assert_eq!(tab.layout, DiffLayout::OneColumn);
    assert!(tab.wrap_on);
    assert!(tab.ignore_white_space);
    assert!(tab.body_open);
    assert!(!tab.copied_path);
    assert_eq!(tab.state, DiffViewState::Loading);
    tab.toggle_layout();
    assert_eq!(tab.layout, DiffLayout::Split);
    tab.toggle_layout();
    assert_eq!(tab.layout, DiffLayout::OneColumn);
    tab.toggle_wrap();
    assert!(!tab.wrap_on);
    tab.toggle_body();
    assert!(!tab.body_open);
    tab.mark_copied();
    assert!(tab.copied_path);
    assert!(tab.expire_copied());
    assert!(!tab.expire_copied());
}

#[test]
fn b31_b38_stale_reply_drop_and_no_change() {
    let mut tab = FileDiffTab::new(2, "src/main.rs".into(), "/repo/src/main.rs".into());
    assert!(!tab.apply_reply(
        1,
        FileDiffOutcome::Error(FileDiffError {
            reason: REASON_GIT_ERROR.to_string(),
        }),
    ));
    assert_eq!(tab.state, DiffViewState::Loading);

    let no_change = FileDiffResult {
        file_change: None,
        patch: String::new(),
        is_truncated: false,
    };
    assert!(tab.apply_reply(2, FileDiffOutcome::Result(no_change)));
    assert_eq!(
        tab.state,
        DiffViewState::NoChange {
            is_truncated: false
        }
    );
    assert_eq!(tab.row_count(), 0);
    assert_eq!(tab.longest_row_index(), None);
}

#[test]
fn f6_no_change_keeps_is_truncated_flag() {
    let mut tab = FileDiffTab::new(
        1,
        "src/untracked.bin".into(),
        "/repo/src/untracked.bin".into(),
    );
    let reply = FileDiffResult {
        file_change: None,
        patch: String::new(),
        is_truncated: true,
    };
    assert!(tab.apply_reply(1, FileDiffOutcome::Result(reply)));
    assert_eq!(tab.state, DiffViewState::NoChange { is_truncated: true });
}

#[test]
fn b31_b41_rendered_raw_and_failed_transitions() {
    let mut tab = FileDiffTab::default();
    tab.open_file("src/main.rs".into(), "/repo", 3);
    assert!(tab.body_open);
    assert_eq!(tab.state, DiffViewState::Loading);
    let patch = "@@ -1,2 +1,3 @@\n let x = 1;\n-let y = 2;\n+let y = 3;\n+let z = 4;\n";
    let result = sample_result(FileChangeKind::Renamed, patch, false);
    assert!(tab.apply_reply(3, FileDiffOutcome::Result(result)));
    assert_eq!(tab.display_path(), "src/main.rs");
    assert_eq!(tab.previous_path(), Some("old.rs"));
    assert_eq!(tab.change_kind(), Some(FileChangeKind::Renamed));
    assert_eq!(tab.counts(), Some((2, 1)));
    assert_eq!(tab.row_count(), 5);
    assert!(tab.longest_row_index().is_some());
    tab.toggle_layout();
    assert_eq!(tab.row_count(), 4);

    tab.begin_whitespace_toggle(4);
    assert!(!tab.ignore_white_space);
    assert_eq!(tab.read_number, 4);
    assert_eq!(tab.state, DiffViewState::Loading);
    let raw = sample_result(FileChangeKind::Changed, "raw patch\nline 2", false);
    assert!(tab.apply_reply(4, FileDiffOutcome::Result(raw)));
    match &tab.state {
        DiffViewState::Rendered(rendered) => {
            assert!(matches!(rendered.content, ParsedDiffContent::Raw(_)));
        }
        other => panic!("expected raw rendered diff, got {other:?}"),
    }
    assert_eq!(tab.row_count(), 2);

    tab.begin_whitespace_toggle(5);
    assert!(tab.ignore_white_space);
    let error = FileDiffError {
        reason: REASON_FOLDER_NOT_ALLOWED.to_string(),
    };
    assert!(tab.apply_reply(5, FileDiffOutcome::Error(error)));
    assert!(matches!(tab.state, DiffViewState::Failed(_)));
    assert_eq!(tab.row_count(), 0);
}

#[test]
fn b66_resolve_diff_request_path_handles_relative_and_absolute() {
    assert_eq!(
        resolve_diff_request_path("/repo", "src/main.rs"),
        "/repo/src/main.rs"
    );
    assert_eq!(
        resolve_diff_request_path("/repo/", "./src/main.rs"),
        "/repo/src/main.rs"
    );
    assert_eq!(
        resolve_diff_request_path("/", "src/main.rs"),
        "/src/main.rs"
    );
    assert_eq!(
        resolve_diff_request_path("C:\\repo", ".\\src/main.rs"),
        "C:\\repo\\src\\main.rs"
    );
    assert_eq!(
        resolve_diff_request_path("C:\\repo\\", "src/main.rs"),
        "C:\\repo\\src\\main.rs"
    );
    assert_eq!(
        resolve_diff_request_path("/repo", "/other/file.rs"),
        "/other/file.rs"
    );
    assert_eq!(
        resolve_diff_request_path("C:\\repo", "D:\\other\\file.rs"),
        "D:\\other\\file.rs"
    );
    assert_eq!(
        resolve_diff_request_path("C:\\repo", "/c/other/file.rs"),
        "/c/other/file.rs"
    );
    assert_eq!(
        resolve_diff_request_path("/repo", "//server/share/file.rs"),
        "//server/share/file.rs"
    );
}

#[test]
fn b32_a27_format_copied_path_uses_environment_os() {
    assert_eq!(
        format_copied_path("src/main.rs", Some("windows")),
        "src\\main.rs"
    );
    assert_eq!(
        format_copied_path("src/sub/file.rs", Some("windows")),
        "src\\sub\\file.rs"
    );
    assert_eq!(
        format_copied_path("src/sub/file.rs", Some("linux")),
        "src/sub/file.rs"
    );
    assert_eq!(
        format_copied_path("src/a\\b.rs", Some("linux")),
        "src/a\\b.rs"
    );
    assert_eq!(
        format_copied_path("src/a\\b.rs", Some("macos")),
        "src/a\\b.rs"
    );
    let tab = FileDiffTab::new(1, "src/a\\b.rs".into(), "/repo/src/a\\b.rs".into());
    assert_eq!(tab.copy_path(Some("windows")), Some("src\\a\\b.rs".into()));
    assert_eq!(tab.copy_path(Some("linux")), Some("src/a\\b.rs".into()));
    assert_eq!(FileDiffTab::default().copy_path(Some("linux")), None);
}

#[test]
fn e10_e24_file_diff_error_extracts_all_reasons() {
    for reason in [
        REASON_FOLDER_NOT_ALLOWED,
        REASON_PATH_OUTSIDE_REPOSITORY,
        REASON_PATH_OUTSIDE_FOLDER,
        REASON_GIT_ERROR,
    ] {
        let error = error_with_details(json!({"reason": reason}));
        assert_eq!(file_diff_error_from_client_error(&error).reason, reason);
    }
    let scope = ClientError::server(ErrorPayload::new(ErrorTag::ScopeDenied, "missing scope"));
    assert_eq!(
        file_diff_error_from_client_error(&scope).reason,
        REASON_SCOPE_DENIED
    );
    let transport = ClientError::runtime("not connected");
    assert_eq!(
        file_diff_error_from_client_error(&transport).reason,
        REASON_DIFF_READ_FAILED
    );
}

#[test]
fn b33_tokenize_diff_text_runs_once_per_visible_line() {
    reset_tokenize_calls();
    let tokens = tokenize_diff_text(CodeLanguage::Rust, "fn main() {}");
    assert_eq!(tokenize_call_count(), 1);
    assert!(tokens.iter().any(|token| token.kind == TokenKind::Keyword));
}

#[test]
fn f1_cloning_diff_tab_shares_row_buffers() {
    let mut tab = FileDiffTab::new(1, "src/main.rs".into(), "/repo/src/main.rs".into());
    let patch = "@@ -1,1 +1,1 @@\n-old\n+new\n";
    assert!(tab.apply_reply(
        1,
        FileDiffOutcome::Result(sample_result(FileChangeKind::Changed, patch, false)),
    ));
    let cloned = tab.clone();
    let (DiffViewState::Rendered(first), DiffViewState::Rendered(second)) =
        (&tab.state, &cloned.state)
    else {
        panic!("expected rendered diff states");
    };
    let (ParsedDiffContent::Hunks(first_hunks), ParsedDiffContent::Hunks(second_hunks)) =
        (&first.content, &second.content)
    else {
        panic!("expected parsed hunks");
    };
    assert!(Arc::ptr_eq(&first_hunks.hunks, &second_hunks.hunks));
    assert!(Arc::ptr_eq(
        &first_hunks.unified_rows,
        &second_hunks.unified_rows
    ));
    assert!(Arc::ptr_eq(
        &first_hunks.split_rows,
        &second_hunks.split_rows
    ));
}

#[test]
fn f2_file_diff_outcome_debug_redacts_paths_and_patch() {
    let outcome = FileDiffOutcome::Result(FileDiffResult {
        file_change: Some(FileChange {
            path: "secret/key.txt".into(),
            previous_path: Some("secret/old.txt".into()),
            change_kind: FileChangeKind::Renamed,
            added_lines: 1,
            removed_lines: 1,
        }),
        patch: "@@ -1 +1 @@\n-old_secret\n+new_secret\n".into(),
        is_truncated: false,
    });
    let debug = format!("{outcome:?}");
    assert!(!debug.contains("secret/key.txt"));
    assert!(!debug.contains("secret/old.txt"));
    assert!(!debug.contains("old_secret"));
    assert!(!debug.contains("new_secret"));
    let error = FileDiffOutcome::Error(FileDiffError {
        reason: REASON_GIT_ERROR.to_string(),
    });
    assert!(format!("{error:?}").contains(REASON_GIT_ERROR));
}

#[test]
fn debug_output_hides_all_paths_and_content() {
    let mut tab = FileDiffTab::new(
        7,
        "secret/requested.rs".into(),
        "/secret/folder/requested.rs".into(),
    );
    tab.read_folder = Some("/secret/folder".into());
    let patch = "@@ -1,1 +1,1 @@\n-secret_old\n+secret_new\n";
    let result = FileDiffResult {
        file_change: Some(FileChange {
            path: "secret/new_path.rs".into(),
            previous_path: Some("secret/old_path.rs".into()),
            change_kind: FileChangeKind::Renamed,
            added_lines: 1,
            removed_lines: 1,
        }),
        patch: patch.into(),
        is_truncated: false,
    };
    assert!(tab.apply_reply(7, FileDiffOutcome::Result(result)));
    let debug = format!("{tab:?}");
    assert!(!debug.contains("secret"));
    assert!(!debug.contains("requested.rs"));
    assert!(!debug.contains("new_path.rs"));
    assert!(!debug.contains("old_path.rs"));
}
