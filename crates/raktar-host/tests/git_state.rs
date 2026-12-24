mod git_support;

use git_support::{
    TempDir, TempRepo, assert_path_eq, host_config_with_git, missing_git_program, read_diff,
    read_state, spawn_git_host,
};
use raktar_host::{ChangedFile, FileDiff, HostErrorTag, RepositoryState, spawn_host};

#[tokio::test]
async fn a1_repository_state_reports_branch_root_and_detached_checkout() {
    // B1 scope check waits for the wire route.
    let repo = TempRepo::new("a1");
    repo.write_text("a.txt", "one\n");
    repo.commit("initial");
    let host = spawn_git_host();
    let state = read_state(&host.handle, &repo.folder())
        .await
        .expect("state read");
    assert!(state.is_repository); // B2
    assert_path_eq(
        state.repository_root.as_deref().expect("repository root"),
        repo.path(),
    );
    assert_eq!(state.branch_name.as_deref(), Some("main")); // B3
    assert!(!state.has_working_tree_changes); // B5
    assert!(state.changed_files.is_empty());
    assert_eq!((state.added_lines, state.removed_lines), (0, 0));
    let head = repo.git(&["rev-parse", "HEAD"]).trim().to_string();
    repo.git(&["checkout", "-q", "--detach", &head]);
    let detached = read_state(&host.handle, &repo.folder())
        .await
        .expect("detached read");
    assert!(detached.is_repository);
    assert_eq!(detached.branch_name, None); // B3
    // B16 is proved by b16_both_reads_leave_repository_unchanged.
}

#[tokio::test]
async fn a2_repository_state_combines_counts_sorts_paths_and_zero_counts_untracked() {
    let repo = TempRepo::new("a2");
    repo.write_text("z.txt", "one\ntwo\nthree\n");
    repo.write_text("kept.txt", "clean\n");
    repo.commit("initial");
    repo.write_text("z.txt", "one\nTWO\nthree\nfour\n");
    repo.git(&["add", "z.txt"]);
    repo.write_text("z.txt", "one\nTWO\nthree\nfour\nfive\n");
    repo.write_text("a.txt", "new file\n");
    let host = spawn_git_host();
    let state = read_state(&host.handle, &repo.folder())
        .await
        .expect("state read");
    assert!(state.has_working_tree_changes); // B5
    let names: Vec<&str> = state
        .changed_files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(names, ["a.txt", "z.txt"]); // B6 B8
    assert_eq!(
        state.changed_files[0],
        ChangedFile {
            path: "a.txt".to_string(),
            added_lines: 0,
            removed_lines: 0,
        }
    ); // B7
    assert_eq!(
        state.changed_files[1],
        ChangedFile {
            path: "z.txt".to_string(),
            added_lines: 3,
            removed_lines: 1,
        }
    ); // B4
    assert_eq!((state.added_lines, state.removed_lines), (3, 1));
}

#[tokio::test]
async fn a3_repository_state_without_commit_lists_branch_staged_and_untracked() {
    let repo = TempRepo::new("a3");
    repo.write_text("staged.txt", "alpha\nbeta\n");
    repo.git(&["add", "staged.txt"]);
    repo.write_text("untracked.txt", "gamma\n");
    let host = spawn_git_host();
    let state = read_state(&host.handle, &repo.folder())
        .await
        .expect("state read");
    assert!(state.is_repository);
    assert_eq!(state.branch_name.as_deref(), Some("main")); // B9
    assert!(state.has_working_tree_changes);
    assert_eq!(
        state.changed_files,
        vec![
            ChangedFile {
                path: "staged.txt".to_string(),
                added_lines: 2,
                removed_lines: 0,
            },
            ChangedFile {
                path: "untracked.txt".to_string(),
                added_lines: 0,
                removed_lines: 0,
            },
        ]
    );
    assert_eq!((state.added_lines, state.removed_lines), (2, 0));
}

#[tokio::test]
async fn b16_both_reads_leave_repository_unchanged() {
    let repo = TempRepo::new("b16");
    repo.write_text("edit.txt", "one\ntwo\n");
    repo.commit("initial");
    repo.write_text("edit.txt", "one\nTWO\n");
    repo.git(&["add", "edit.txt"]);
    repo.write_text("edit.txt", "one\nTWO\nthree\n");
    repo.write_text("untracked.txt", "new\n");
    let before = repo.snapshot();
    let host = spawn_git_host();
    let _ = read_state(&host.handle, &repo.folder())
        .await
        .expect("state read");
    let _ = read_diff(&host.handle, &repo.folder(), "edit.txt", None, false)
        .await
        .expect("diff read");
    let after = repo.snapshot();
    assert_eq!(before, after); // B16
}

#[tokio::test]
async fn e1_not_a_repository_returns_empty_state_and_diff() {
    let folder = TempDir::new("e1");
    let host = spawn_git_host();
    let state = read_state(&host.handle, &folder.folder())
        .await
        .expect("state read");
    assert_eq!(
        state,
        RepositoryState {
            is_repository: false,
            repository_root: None,
            branch_name: None,
            has_working_tree_changes: false,
            changed_files: Vec::new(),
            added_lines: 0,
            removed_lines: 0,
        }
    );
    let diff = read_diff(&host.handle, &folder.folder(), "a.txt", None, false)
        .await
        .expect("diff read");
    assert_eq!(
        diff,
        FileDiff {
            file_change: None,
            patch: String::new(),
            is_truncated: false,
        }
    );
}

#[tokio::test]
async fn e1_a7_repository_state_of_missing_folder_is_empty_state() {
    let parent = TempDir::new("e1-missing");
    let missing = parent.path().join("missing-folder");
    let missing_text = missing.to_string_lossy().into_owned();
    let host = spawn_git_host();
    let state = read_state(&host.handle, &missing_text)
        .await
        .expect("state read");
    assert_eq!(state, RepositoryState::not_a_repository());
}

#[tokio::test]
async fn a7_b1_repository_state_of_existing_folder_still_works() {
    let repo = TempRepo::new("a7-existing");
    repo.write_text("a.txt", "one\n");
    repo.commit("initial");
    let host = spawn_git_host();
    let state = read_state(&host.handle, &repo.folder())
        .await
        .expect("state read");
    assert!(state.is_repository);
    assert_eq!(state.branch_name.as_deref(), Some("main"));
    assert_path_eq(
        state.repository_root.as_deref().expect("repository root"),
        repo.path(),
    );
}

#[tokio::test]
async fn e8_index_lock_fails_repository_state_with_index_locked() {
    let repo = TempRepo::new("e8");
    repo.write_text("a.txt", "one\n");
    repo.commit("initial");
    repo.write(".git/index.lock", b"");
    let host = spawn_git_host();
    let error = read_state(&host.handle, &repo.folder())
        .await
        .expect_err("locked index");
    assert_eq!(error.tag(), HostErrorTag::IndexLocked);
    assert_eq!(error.tag().as_str(), "index-locked");
}

#[tokio::test]
async fn e9_repository_state_fails_with_git_error_when_git_is_missing_or_query_fails() {
    let repo = TempRepo::new("e9");
    repo.write_text("a.txt", "one\n");
    repo.commit("initial");
    let missing = spawn_host(host_config_with_git(&missing_git_program()));
    let error = read_state(&missing.handle, &repo.folder())
        .await
        .expect_err("missing git");
    assert_eq!(error.tag(), HostErrorTag::GitError);
    assert_eq!(error.tag().as_str(), "git-error");
    repo.git(&["config", "status.showUntrackedFiles", "bogus"]);
    let host = spawn_git_host();
    let error = read_state(&host.handle, &repo.folder())
        .await
        .expect_err("failed query");
    assert_eq!(error.tag(), HostErrorTag::GitError);
}
