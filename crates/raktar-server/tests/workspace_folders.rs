mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::TempHome;
use raktar_server::workspace_folders::{AllowedWorkspaceFolders, FOLDER_NOT_ALLOWED_REASON};

fn create_folders(paths: &[&Path]) {
    for path in paths {
        fs::create_dir_all(path).expect("create test folder");
    }
}

fn project_folders(home: &TempHome) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let project = home.path.join("project");
    let subfolder = project.join("sub");
    let start = home.path.join("start");
    let outside = home.path.join("outside");
    create_folders(&[&project, &subfolder, &start, &outside]);
    (project, subfolder, start, outside)
}

fn blocker_path(home: &TempHome) -> PathBuf {
    let blocker = home.path.join("blocker-file");
    fs::write(&blocker, "block").expect("write blocker file");
    blocker
}

#[test]
fn a8_b14_b15_b27_e12_file_diff_and_workspace_write_folder_checks() {
    let home = TempHome::new("workspace-a8");
    let (project, subfolder, start, outside) = project_folders(&home);
    let folders =
        AllowedWorkspaceFolders::new(std::slice::from_ref(&start), std::slice::from_ref(&project));
    assert!(folders.allows_folder(&project));
    assert!(folders.allows_folder(&subfolder));
    assert!(folders.allows_folder(&start));
    assert!(!folders.allows_folder(&outside));
    let refusal = folders
        .require_folder(&outside)
        .expect_err("outside folder must fail");
    assert_eq!(refusal.reason(), "folder-not-allowed");
    assert_eq!(FOLDER_NOT_ALLOWED_REASON, "folder-not-allowed");
    assert!(folders.allows_workspace_write(&subfolder));
    assert!(!folders.allows_workspace_write(&start));
    let write_refusal = folders
        .require_workspace_write(&outside)
        .expect_err("write outside project must fail");
    assert_eq!(write_refusal.reason(), "folder-not-allowed");
}

#[test]
fn a13_b14_b15_b29_roots_are_not_allowed_but_local_start_root_is() {
    let home = TempHome::new("workspace-a13-root");
    let (project, _, start, _) = project_folders(&home);
    let root = PathBuf::from("/");
    let root = if cfg!(windows) {
        fs::canonicalize(&home.path)
            .expect("resolve temp path")
            .ancestors()
            .last()
            .expect("drive root")
            .to_path_buf()
    } else {
        root
    };
    let inside = root.join("raktar-root-inside");
    let roots = [root.clone(), project];
    let folders = AllowedWorkspaceFolders::new(std::slice::from_ref(&start), &roots);
    assert!(!folders.allows_folder(&root));
    assert!(!folders.allows_folder(&inside));
    assert_eq!(
        folders
            .require_folder(&inside)
            .expect_err("folder inside project root must fail")
            .reason(),
        "folder-not-allowed"
    );
    let local_root = AllowedWorkspaceFolders::new(std::slice::from_ref(&root), &[]);
    assert!(local_root.allows_folder(&root));
}

#[test]
fn b15_folder_check_uses_the_given_folder_set_as_input() {
    let home = TempHome::new("workspace-set");
    let (project, subfolder, start, outside) = project_folders(&home);
    let folders = AllowedWorkspaceFolders::new(std::slice::from_ref(&subfolder), &[]);
    assert!(folders.allows_folder(&subfolder));
    assert!(!folders.allows_folder(&project));
    assert!(!folders.allows_folder(&start));
    assert!(!folders.allows_folder(&outside));
}

#[test]
fn b14_b15_e12_unresolved_project_root_keeps_other_projects() {
    let home = TempHome::new("workspace-bad-root");
    let (project, subfolder, start, _outside) = project_folders(&home);
    let blocker = blocker_path(&home);
    let bad_root = blocker.join("child");
    let roots = [bad_root.clone(), project.clone()];
    let folders = AllowedWorkspaceFolders::new(std::slice::from_ref(&start), &roots);
    assert!(folders.allows_folder(&project));
    assert!(folders.allows_folder(&subfolder));
    assert!(!folders.allows_folder(&bad_root));
    assert_eq!(
        folders
            .require_folder(&bad_root)
            .expect_err("bad root must fail")
            .reason(),
        "folder-not-allowed"
    );
    let bad_subfolder = bad_root.join("folder");
    assert!(!folders.allows_folder(&bad_subfolder));
    assert_eq!(
        folders
            .require_folder(&bad_subfolder)
            .expect_err("bad subfolder must fail")
            .reason(),
        "folder-not-allowed"
    );
}

#[test]
fn b14_b15_e12_unresolved_start_folder_keeps_project_roots() {
    let home = TempHome::new("workspace-bad-start");
    let (project, subfolder, _start, _outside) = project_folders(&home);
    let blocker = blocker_path(&home);
    let bad_start = blocker.join("start-child");
    let folders = AllowedWorkspaceFolders::new(
        std::slice::from_ref(&bad_start),
        std::slice::from_ref(&project),
    );
    assert!(folders.allows_folder(&project));
    assert!(folders.allows_folder(&subfolder));
    let bad_subfolder = bad_start.join("folder");
    assert!(!folders.allows_folder(&bad_subfolder));
    assert_eq!(
        folders
            .require_folder(&bad_subfolder)
            .expect_err("bad start subfolder must fail")
            .reason(),
        "folder-not-allowed"
    );
}

#[cfg(windows)]
fn create_folder_link(target: &Path, link: &Path) -> bool {
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .status();
    matches!(status, Ok(status) if status.success())
}

#[cfg(windows)]
fn remove_folder_link(link: &Path) {
    let _ = fs::remove_dir(link);
}

#[cfg(unix)]
fn create_folder_link(target: &Path, link: &Path) -> bool {
    std::os::unix::fs::symlink(target, link).is_ok()
}

#[cfg(unix)]
fn remove_folder_link(link: &Path) {
    let _ = fs::remove_file(link);
}

fn create_broken_folder_link(home: &TempHome, project: &Path) -> PathBuf {
    let target = home.path.join("gone-target");
    fs::create_dir_all(&target).expect("create link target");
    let link = project.join("broken-link");
    assert!(create_folder_link(&target, &link), "create folder link");
    fs::remove_dir(&target).expect("remove link target");
    link
}

#[test]
fn b14_e12_link_that_leads_nowhere_is_not_inside() {
    let home = TempHome::new("workspace-broken-link");
    let (project, _, start, _) = project_folders(&home);
    let folders =
        AllowedWorkspaceFolders::new(std::slice::from_ref(&start), std::slice::from_ref(&project));
    let link = create_broken_folder_link(&home, &project);
    assert!(!folders.allows_folder(&link));
    assert_eq!(
        folders
            .require_folder(&link)
            .expect_err("broken link must fail")
            .reason(),
        "folder-not-allowed"
    );
    remove_folder_link(&link);
}

#[test]
fn b14_e12_path_through_a_file_is_not_inside() {
    let home = TempHome::new("workspace-through-file");
    let (project, _, start, _) = project_folders(&home);
    let folders =
        AllowedWorkspaceFolders::new(std::slice::from_ref(&start), std::slice::from_ref(&project));
    let blocker = project.join("file-blocker");
    fs::write(&blocker, "block").expect("write blocker file");
    let through = blocker.join("inside");
    assert!(!folders.allows_folder(&through));
    assert_eq!(
        folders
            .require_folder(&through)
            .expect_err("through file must fail")
            .reason(),
        "folder-not-allowed"
    );
}

#[test]
fn b14_b15_e12_missing_folder_parent_dirs_cannot_escape_project() {
    let home = TempHome::new("workspace-parent-escape");
    let (project, _, start, _outside) = project_folders(&home);
    let folders =
        AllowedWorkspaceFolders::new(std::slice::from_ref(&start), std::slice::from_ref(&project));
    let escape = project
        .join("missing")
        .join("..")
        .join("..")
        .join("outside");
    assert!(!folders.allows_folder(&escape));
    assert_eq!(
        folders
            .require_folder(&escape)
            .expect_err("escape must fail")
            .reason(),
        "folder-not-allowed"
    );
}

#[test]
fn a13_b14_b15_e12_link_or_junction_to_outside_folder_fails() {
    let home = TempHome::new("workspace-a13-link");
    let (project, _, start, outside) = project_folders(&home);
    let link = project.join("linked-outside");
    assert!(create_folder_link(&outside, &link), "create folder link");
    let folders =
        AllowedWorkspaceFolders::new(std::slice::from_ref(&start), std::slice::from_ref(&project));
    assert!(!folders.allows_folder(&link));
    let refusal = folders
        .require_folder(&link)
        .expect_err("linked folder must fail");
    assert_eq!(refusal.reason(), "folder-not-allowed");
    remove_folder_link(&link);
}
