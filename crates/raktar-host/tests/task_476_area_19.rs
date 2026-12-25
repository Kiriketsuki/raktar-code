mod git_support;

use std::fs;

use git_support::{TempRepo, read_state, spawn_git_host};
use raktar_host::{ChangedFile, DEFAULT_GIT_TIMEOUT_MS, HostConfig};

const EXPECTED_GIT_TIMEOUT_MS: u64 = 30_000;

// 19-A2-02 (spec 19 A2): untracked-only repo sets has_working_tree_changes true.
#[tokio::test]
async fn task_476_19_a2_02_has_working_tree_changes_for_untracked_only_and_clean_repo() {
    let repo = TempRepo::new("task-476-a2-02");
    repo.write_text("tracked.txt", "initial\n");
    repo.commit("initial");
    let host = spawn_git_host();
    let clean = read_state(&host.handle, &repo.folder())
        .await
        .expect("clean state");
    assert!(!clean.has_working_tree_changes);
    assert!(clean.changed_files.is_empty());
    assert_eq!((clean.added_lines, clean.removed_lines), (0, 0));

    repo.write_text("only-untracked.txt", "new\n");
    let untracked = read_state(&host.handle, &repo.folder())
        .await
        .expect("untracked-only state");
    assert!(untracked.has_working_tree_changes);
    assert_eq!(
        untracked.changed_files,
        vec![ChangedFile {
            path: "only-untracked.txt".to_string(),
            added_lines: 0,
            removed_lines: 0,
        }]
    );
    assert_eq!((untracked.added_lines, untracked.removed_lines), (0, 0));

    fs::remove_file(repo.path().join("only-untracked.txt")).expect("remove untracked file");
    let restored = read_state(&host.handle, &repo.folder())
        .await
        .expect("restored clean state");
    assert!(!restored.has_working_tree_changes);
    assert!(restored.changed_files.is_empty());
}

// 19-A13-01 and 19-A13-02 (spec 19 A13): default Git query timeout is 30 seconds.
#[test]
fn task_476_19_a13_01_02_default_git_timeout_is_30_seconds() {
    assert_eq!(DEFAULT_GIT_TIMEOUT_MS, EXPECTED_GIT_TIMEOUT_MS);
    assert_eq!(
        HostConfig::default().git_timeout_ms,
        EXPECTED_GIT_TIMEOUT_MS
    );
}
