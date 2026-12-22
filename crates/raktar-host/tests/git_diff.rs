mod git_support;

use std::fs;
use std::path::Path;

use git_support::{
    TempRepo, host_config_with_git, missing_git_program, read_diff, read_state, spawn_git_host,
};
use raktar_host::{FileChangeKind, FileDiff, HostErrorTag, MAX_PATCH_BYTES, spawn_host};

const LARGE_LINE_COUNT: usize = 150_000;

fn no_change() -> FileDiff {
    FileDiff {
        file_change: None,
        patch: String::new(),
        is_truncated: false,
    }
}

fn create_folder_symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_dir(target, link)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (target, link);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "symbolic links are unsupported",
        ))
    }
}

fn remove_folder_symlink(link: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        fs::remove_dir(link)
    }
    #[cfg(not(windows))]
    {
        fs::remove_file(link)
    }
}

#[tokio::test]
async fn a4_file_diff_covers_edited_file_and_rename_with_previous_path() {
    // B10 scope check waits for the wire route.
    let repo = TempRepo::new("a4");
    repo.write_text("edit.txt", "one\ntwo\nthree\n");
    repo.write_text("old.txt", "alpha\nbeta\ngamma\n");
    repo.commit("initial");
    repo.write_text("edit.txt", "one\nTWO\nthree\n");
    repo.git(&["add", "edit.txt"]);
    repo.write_text("edit.txt", "one\nTWO\nthree\nfour\n");
    repo.git(&["mv", "old.txt", "new.txt"]);
    repo.write_text("new.txt", "alpha\nBETA\ngamma\ndelta\n");
    let host = spawn_git_host();
    let edit = read_diff(&host.handle, &repo.folder(), "edit.txt", None, false)
        .await
        .expect("edit diff");
    let change = edit.file_change.clone().expect("edit change");
    assert_eq!(change.path, "edit.txt");
    assert_eq!(change.previous_path, None);
    assert_eq!(change.change_kind, FileChangeKind::Changed);
    assert_eq!((change.added_lines, change.removed_lines), (2, 1)); // B11 B12
    assert!(!edit.is_truncated);
    assert!(edit.patch.contains("diff --git a/edit.txt b/edit.txt"));
    assert!(edit.patch.contains("--- a/edit.txt")); // B14
    assert!(edit.patch.contains("+++ b/edit.txt"));
    assert!(edit.patch.contains("+two") || edit.patch.contains("-two"));
    assert!(edit.patch.contains("+TWO"));
    assert!(edit.patch.contains("+four"));
    let rename = read_diff(
        &host.handle,
        &repo.folder(),
        "new.txt",
        Some("old.txt"),
        false,
    )
    .await
    .expect("rename diff");
    let change = rename.file_change.clone().expect("rename change");
    assert_eq!(change.path, "new.txt");
    assert_eq!(change.previous_path.as_deref(), Some("old.txt")); // B13
    assert_eq!(change.change_kind, FileChangeKind::Renamed);
    assert_eq!((change.added_lines, change.removed_lines), (2, 1)); // B13
    assert!(rename.patch.contains("a/old.txt")); // B14
    assert!(rename.patch.contains("b/new.txt"));
    assert!(rename.patch.contains("+delta"));
}

#[tokio::test]
async fn b12_file_diff_reports_added_and_deleted_change_kinds() {
    let repo = TempRepo::new("b12");
    repo.write_text("remove.txt", "gone\n");
    repo.commit("initial");
    repo.write_text("add.txt", "fresh\nlines\n");
    repo.git(&["add", "add.txt"]);
    repo.git(&["rm", "-q", "remove.txt"]);
    let host = spawn_git_host();
    let added = read_diff(&host.handle, &repo.folder(), "add.txt", None, false)
        .await
        .expect("added diff")
        .file_change
        .expect("added change");
    assert_eq!(added.change_kind, FileChangeKind::Added);
    assert_eq!((added.added_lines, added.removed_lines), (2, 0));
    let deleted = read_diff(&host.handle, &repo.folder(), "remove.txt", None, false)
        .await
        .expect("deleted diff")
        .file_change
        .expect("deleted change");
    assert_eq!(deleted.change_kind, FileChangeKind::Deleted);
    assert_eq!((deleted.added_lines, deleted.removed_lines), (0, 1));
}

#[tokio::test]
async fn b11_file_diff_reads_plain_untracked_file() {
    let repo = TempRepo::new("b11-untracked");
    repo.write_text("tracked.txt", "base\n");
    repo.commit("initial");
    repo.write_text("plain.txt", "alpha\nbeta\n");
    let host = spawn_git_host();
    let diff = read_diff(&host.handle, &repo.folder(), "plain.txt", None, false)
        .await
        .expect("untracked diff");
    let change = diff.file_change.expect("untracked change");
    assert_eq!(change.path, "plain.txt");
    assert_eq!(change.previous_path, None);
    assert_eq!(change.change_kind, FileChangeKind::Added);
    assert_eq!((change.added_lines, change.removed_lines), (2, 0));
    assert!(!diff.is_truncated);
    assert!(diff.patch.contains("diff --git a/plain.txt b/plain.txt"));
    assert!(diff.patch.contains("--- /dev/null"));
    assert!(diff.patch.contains("+++ b/plain.txt"));
    assert!(diff.patch.contains("+alpha"));
}

#[tokio::test]
async fn b40_b41_file_diff_uses_literal_pathspecs() {
    let repo = TempRepo::new("g1");
    repo.write_text("a[1].txt", "one\n");
    repo.write_text("a1.txt", "other\n");
    repo.commit("initial");
    repo.write_text("a[1].txt", "one changed\n");
    repo.write_text("a1.txt", "other changed\n");
    let host = spawn_git_host();
    let diff = read_diff(&host.handle, &repo.folder(), "a[1].txt", None, false)
        .await
        .expect("literal diff");
    let change = diff.file_change.expect("literal change");
    assert_eq!(change.path, "a[1].txt");
    assert_eq!(diff.patch.matches("diff --git ").count(), 1);
    assert!(diff.patch.contains("a/a[1].txt"));
    assert!(!diff.patch.contains("a/a1.txt"));
    assert!(!diff.patch.contains("b/a1.txt"));
}

#[tokio::test]
async fn b30_b31_file_diff_ignores_external_diff_setting() {
    let repo = TempRepo::new("g2");
    repo.write_text("a.txt", "old\n");
    repo.commit("initial");
    repo.git(&[
        "config",
        "diff.external",
        "raktar-host-missing-external-diff",
    ]);
    repo.write_text("a.txt", "new\n");
    let host = spawn_git_host();
    let diff = read_diff(&host.handle, &repo.folder(), "a.txt", None, false)
        .await
        .expect("diff with external helper set");
    let change = diff.file_change.expect("change");
    assert_eq!(change.change_kind, FileChangeKind::Changed);
    assert!(!diff.is_truncated);
    assert!(diff.patch.contains("--- a/a.txt"));
    assert!(diff.patch.contains("+new"));
}

#[tokio::test]
async fn a5_file_diff_gives_text_patch_and_binary_notice() {
    let repo = TempRepo::new("a5");
    repo.write_text("text.txt", "first\nsecond\n");
    repo.write("data.bin", &[0, 1, 2, 3, 255, 10]);
    repo.commit("initial");
    repo.write_text("text.txt", "first\nchanged\n");
    repo.write("data.bin", &[0, 9, 8, 7, 0, 255]);
    let host = spawn_git_host();
    let text = read_diff(&host.handle, &repo.folder(), "text.txt", None, false)
        .await
        .expect("text diff");
    assert!(text.patch.contains("diff --git a/text.txt b/text.txt")); // B14
    assert!(text.patch.contains("--- a/text.txt"));
    assert!(text.patch.contains("+++ b/text.txt"));
    assert!(text.patch.contains("@@"));
    assert!(text.patch.contains("-second"));
    assert!(text.patch.contains("+changed"));
    let binary = read_diff(&host.handle, &repo.folder(), "data.bin", None, false)
        .await
        .expect("binary diff");
    let change = binary.file_change.expect("binary change");
    assert_eq!(change.change_kind, FileChangeKind::Changed);
    assert_eq!((change.added_lines, change.removed_lines), (0, 0)); // E4
    assert!(binary.patch.contains("Binary files"), "{}", binary.patch);
    assert!(!binary.patch.contains("@@"), "{}", binary.patch); // E4
}

#[tokio::test]
async fn a6_file_diff_honours_ignore_white_space() {
    let repo = TempRepo::new("a6");
    repo.write_text("space.txt", "alpha beta\ngamma\n");
    repo.commit("initial");
    repo.write_text("space.txt", "alpha  beta\ngamma \n");
    let host = spawn_git_host();
    let ignored = read_diff(&host.handle, &repo.folder(), "space.txt", None, true)
        .await
        .expect("ignored diff");
    assert_eq!(ignored, no_change()); // B15
    let shown = read_diff(&host.handle, &repo.folder(), "space.txt", None, false)
        .await
        .expect("shown diff");
    let change = shown.file_change.expect("whitespace change");
    assert_eq!(change.change_kind, FileChangeKind::Changed);
    assert!(!shown.patch.is_empty());
    assert!(shown.patch.contains("+alpha  beta"));
}

#[tokio::test]
async fn a8_file_diff_unchanged_absent_ignored_and_rename_without_previous_path() {
    let repo = TempRepo::new("a8");
    repo.write_text("unchanged.txt", "same\n");
    repo.write_text(".gitignore", "ignored.txt\n");
    repo.write_text("old.txt", "moved\ncontent\n");
    repo.commit("initial");
    repo.write_text("ignored.txt", "secret\n");
    repo.git(&["mv", "old.txt", "moved.txt"]);
    let host = spawn_git_host();
    let unchanged = read_diff(&host.handle, &repo.folder(), "unchanged.txt", None, false)
        .await
        .expect("unchanged diff");
    assert_eq!(unchanged, no_change()); // E3
    let absent = read_diff(&host.handle, &repo.folder(), "absent.txt", None, false)
        .await
        .expect("absent diff");
    assert_eq!(absent, no_change()); // E3
    let ignored = read_diff(&host.handle, &repo.folder(), "ignored.txt", None, false)
        .await
        .expect("ignored diff");
    assert_eq!(ignored, no_change()); // E6
    let state = read_state(&host.handle, &repo.folder())
        .await
        .expect("state read");
    let names: Vec<&str> = state
        .changed_files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert!(!names.contains(&"ignored.txt")); // E6
    assert!(names.contains(&"moved.txt"));
    let renamed = read_diff(&host.handle, &repo.folder(), "moved.txt", None, false)
        .await
        .expect("rename without previous path");
    let change = renamed.file_change.expect("moved change");
    assert_eq!(change.path, "moved.txt");
    assert_eq!(change.previous_path, None); // E7
    assert_eq!(change.change_kind, FileChangeKind::Added);
    assert!(!renamed.patch.contains("rename from"));
}

#[tokio::test]
async fn a9_file_diff_cuts_patch_at_one_mebibyte_and_sets_truncation() {
    let repo = TempRepo::new("a9");
    repo.write_text("big.txt", "");
    repo.write_text("small.txt", "small\n");
    repo.commit("initial");
    let mut large = String::new();
    for index in 0..LARGE_LINE_COUNT {
        large.push_str("line ");
        large.push_str(&index.to_string());
        large.push('\n');
    }
    repo.write_text("big.txt", &large);
    repo.write_text("small.txt", "small change\n");
    let host = spawn_git_host();
    let big = read_diff(&host.handle, &repo.folder(), "big.txt", None, false)
        .await
        .expect("big diff");
    assert!(big.is_truncated); // E5
    assert_eq!(big.patch.len(), MAX_PATCH_BYTES); // E5
    let change = big.file_change.expect("big change");
    assert_eq!(
        (change.added_lines, change.removed_lines),
        (LARGE_LINE_COUNT as u64, 0)
    );
    let small = read_diff(&host.handle, &repo.folder(), "small.txt", None, false)
        .await
        .expect("small diff");
    assert!(!small.is_truncated); // E5
    assert!(small.patch.len() < MAX_PATCH_BYTES);
    assert!(small.file_change.is_some());
}

fn synthetic_content(line_count: usize, extra_bytes: usize) -> String {
    let mut content = "x\n".repeat(line_count.saturating_sub(1));
    content.push('x');
    content.push_str(&"y".repeat(extra_bytes));
    content.push('\n');
    content
}

#[tokio::test]
async fn b23_e5_patch_of_exactly_one_mebibyte_is_complete() {
    const PROBE_LINES: usize = 300_000;
    let repo = TempRepo::new("g9");
    repo.write_text("exact.txt", "");
    repo.commit("initial");
    repo.write_text("exact.txt", &"x\n".repeat(PROBE_LINES));
    let host = spawn_git_host();
    let probe = read_diff(&host.handle, &repo.folder(), "exact.txt", None, false)
        .await
        .expect("probe diff");
    assert!(!probe.is_truncated);
    let delta = MAX_PATCH_BYTES
        .checked_sub(probe.patch.len())
        .expect("probe patch is shorter than the limit");
    assert!(delta > 0);
    repo.write_text("exact.txt", &synthetic_content(PROBE_LINES, delta));
    let exact = read_diff(&host.handle, &repo.folder(), "exact.txt", None, false)
        .await
        .expect("exact diff");
    assert_eq!(exact.patch.len(), MAX_PATCH_BYTES);
    assert!(!exact.is_truncated);
    repo.write_text("exact.txt", &synthetic_content(PROBE_LINES, delta + 1));
    let over = read_diff(&host.handle, &repo.folder(), "exact.txt", None, false)
        .await
        .expect("over diff");
    assert_eq!(over.patch.len(), MAX_PATCH_BYTES);
    assert!(over.is_truncated);
}

#[tokio::test]
async fn a10_index_lock_missing_git_and_untracked_scan_failure() {
    let repo = TempRepo::new("a10");
    repo.write_text("a.txt", "one\ntwo\n");
    repo.commit("initial");
    repo.write_text("a.txt", "one\nTWO\n");
    repo.git(&["config", "status.showUntrackedFiles", "bogus"]);
    let host = spawn_git_host();
    let partial = read_diff(&host.handle, &repo.folder(), "a.txt", None, false)
        .await
        .expect("partial diff");
    assert!(partial.is_truncated); // E10
    let change = partial.file_change.expect("partial change");
    assert_eq!(change.change_kind, FileChangeKind::Changed);
    assert!(!partial.patch.is_empty());
    let error = read_state(&host.handle, &repo.folder())
        .await
        .expect_err("failed query");
    assert_eq!(error.tag().as_str(), "git-error"); // E9
    let missing = spawn_host(host_config_with_git(&missing_git_program()));
    let error = read_state(&missing.handle, &repo.folder())
        .await
        .expect_err("missing git state");
    assert_eq!(error.tag(), HostErrorTag::GitError); // E9
    let none = read_diff(&missing.handle, &repo.folder(), "a.txt", None, false)
        .await
        .expect("missing git diff");
    assert_eq!(none, no_change()); // E10
    let locked = TempRepo::new("a10-lock");
    locked.write_text("a.txt", "one\n");
    locked.commit("initial");
    locked.write(".git/index.lock", b"");
    let error = read_state(&host.handle, &locked.folder())
        .await
        .expect_err("index locked");
    assert_eq!(error.tag(), HostErrorTag::IndexLocked); // E8
    assert_eq!(error.tag().as_str(), "index-locked");
}

#[tokio::test]
async fn b42_file_diff_reads_tracked_symlink_to_folder() {
    let repo = TempRepo::new("b42-symlink");
    repo.write_text("target/file.txt", "one\n");
    repo.write_text("target2/file.txt", "two\n");
    repo.commit("initial");
    let link = repo.path().join("link");
    if create_folder_symlink(Path::new("target"), &link).is_err() {
        // Skip on hosts that deny symbolic link creation.
        return;
    }
    repo.git(&["add", "link"]);
    repo.git(&["commit", "-q", "-m", "add link"]);
    remove_folder_symlink(&link).expect("remove folder symlink");
    create_folder_symlink(Path::new("target2"), &link).expect("replace folder symlink");
    let host = spawn_git_host();
    let diff = read_diff(&host.handle, &repo.folder(), "link", None, false)
        .await
        .expect("symlink diff");
    let change = diff.file_change.expect("symlink change");
    assert_eq!(change.path, "link");
    assert_eq!(change.change_kind, FileChangeKind::Changed);
    assert!(diff.patch.contains("-target"));
    assert!(diff.patch.contains("+target2"));
}
