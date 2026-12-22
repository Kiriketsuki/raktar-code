use std::fs;
use std::path::Path;
use std::process::Command;

use raktar_host::{FileChangeKind, HostErrorTag, spawn_host};

use crate::git_spec_support::{helper_command, standin_program, write_control};
use crate::git_support::{
    TempDir, TempRepo, assert_path_eq, host_config_with_git_timeout, read_diff, read_state,
    spawn_git_host,
};

const A14_TEST_NAME: &str = "a14_reads_avoid_user_programs_and_inherited_repository";
const CHILD_MARKER: &str = "RAKTAR_GIT_A14_CHILD";
const REMOVED_NAMES: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
];

pub(crate) async fn a14_reads_avoid_user_programs_and_inherited_repository() {
    if std::env::var(CHILD_MARKER).is_err() {
        spawn_a14_child();
        return;
    }
    run_a14_child().await;
}

fn spawn_a14_child() {
    let other = TempRepo::new("a14-other");
    let executable = std::env::current_exe().expect("current test executable");
    let git_dir = other.path().join(".git");
    let status = Command::new(executable)
        .arg(format!("--run-test={A14_TEST_NAME}"))
        .env(CHILD_MARKER, "1")
        .env("GIT_DIR", &git_dir)
        .env("GIT_WORK_TREE", other.path())
        .env("GIT_INDEX_FILE", git_dir.join("index"))
        .env("GIT_COMMON_DIR", &git_dir)
        .env("GIT_OBJECT_DIRECTORY", git_dir.join("objects"))
        .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", git_dir.join("objects"))
        .env("GIT_NAMESPACE", "other")
        .status()
        .expect("run a14 child");
    assert!(status.success(), "a14 child failed");
}

async fn run_a14_child() {
    check_mark_programs_do_not_run().await;
    check_bare_repository_not_opened().await;
    check_query_environment_and_folder().await;
}

async fn check_mark_programs_do_not_run() {
    let repo = TempRepo::new("a14-marks");
    repo.write_text("a.txt", "one\n");
    repo.write_text("b.txt", "two\n");
    repo.write_text(".gitattributes", "b.txt diff=markdriver\n");
    repo.commit("initial");
    let marks = TempDir::new("a14-mark-files");
    let external = marks.path().join("external.mark");
    let textconv = marks.path().join("textconv.mark");
    let fsmonitor = marks.path().join("fsmonitor.mark");
    repo.git(&[
        "config",
        "diff.external",
        &helper_command("--helper-mark", &external),
    ]);
    repo.git(&[
        "config",
        "diff.markdriver.textconv",
        &helper_command("--helper-mark", &textconv),
    ]);
    repo.git(&[
        "config",
        "core.fsmonitor",
        &helper_command("--helper-mark", &fsmonitor),
    ]);
    repo.write_text("a.txt", "one changed\n");
    repo.write_text("b.txt", "two changed\n");
    let host = spawn_git_host();
    let state = read_state(&host.handle, &repo.folder())
        .await
        .expect("state with user settings");
    assert!(state.has_working_tree_changes);
    let diff = read_diff(&host.handle, &repo.folder(), "b.txt", None, false)
        .await
        .expect("diff with user settings");
    assert!(diff.file_change.is_some());
    let counts = read_diff(&host.handle, &repo.folder(), "a.txt", None, false)
        .await
        .expect("line counts with user settings");
    assert!(counts.file_change.is_some());
    assert!(!external.exists());
    assert!(!textconv.exists());
    assert!(!fsmonitor.exists());
}

async fn check_bare_repository_not_opened() {
    let project = TempRepo::new("a14-bare");
    project.write_text("a.txt", "one\n");
    project.commit("initial");
    project.git(&["init", "--bare", "-q", "nested.git"]);
    let bare_folder = project.path().join("nested.git");
    let host = spawn_git_host();
    let error = read_state(&host.handle, &bare_folder.to_string_lossy())
        .await
        .expect_err("bare repository is not opened");
    assert_eq!(error.tag(), HostErrorTag::GitError);
}

async fn check_query_environment_and_folder() {
    let dir = TempDir::new("a14-env");
    run_standin_log(&dir).await;
    check_real_folder_reads().await;
}

async fn run_standin_log(dir: &TempDir) {
    let log_path = dir.path().join("queries.log");
    let log_text = log_path.to_string_lossy().into_owned();
    write_control(dir.path(), &[("log", log_text.as_str())]);
    let host = spawn_host(host_config_with_git_timeout(&standin_program(), 5_000));
    read_state(&host.handle, &dir.folder())
        .await
        .expect("standin state");
    read_diff(&host.handle, &dir.folder(), "tracked.txt", None, false)
        .await
        .expect("standin diff");
    let log = fs::read_to_string(&log_path).expect("read query log");
    assert_query_log(&log, dir.path());
}

fn assert_query_log(log: &str, request_folder: &Path) {
    assert!(!log.is_empty());
    let expected_cwd = request_folder
        .canonicalize()
        .expect("canonical request folder");
    let mut kinds = Vec::new();
    for line in log.lines() {
        assert!(line.contains("args="), "{line}");
        assert!(line.contains("safe.bareRepository=explicit"), "{line}");
        assert!(line.contains("GIT_OPTIONAL_LOCKS=0"), "{line}");
        assert!(line.contains("GIT_LITERAL_PATHSPECS=1"), "{line}");
        for name in REMOVED_NAMES {
            assert!(line.contains(&format!("{name}=<unset>")), "{line}");
        }
        let cwd = line
            .split('\t')
            .find_map(|field| field.strip_prefix("cwd="))
            .expect("cwd field");
        assert_eq!(
            Path::new(cwd).canonicalize().expect("canonical logged cwd"),
            expected_cwd
        );
        let kind = line
            .split('\t')
            .find_map(|field| field.strip_prefix("kind="))
            .expect("kind field");
        kinds.push(kind.to_string());
    }
    for expected in [
        "info",
        "branch",
        "head",
        "config",
        "status_repo",
        "numstat_repo",
        "patch_file",
        "numstat_file",
        "status_file",
    ] {
        assert!(kinds.iter().any(|kind| kind == expected), "{kinds:?}");
    }
}

async fn check_real_folder_reads() {
    let repo = TempRepo::new("a14-folder");
    repo.write_text("a.txt", "one\n");
    repo.commit("initial");
    repo.write_text("a.txt", "one changed\n");
    let before = repo.snapshot();
    let real_host = spawn_git_host();
    let state = read_state(&real_host.handle, &repo.folder())
        .await
        .expect("real state");
    assert_path_eq(
        state.repository_root.as_deref().expect("repository root"),
        repo.path(),
    );
    assert_eq!(state.branch_name.as_deref(), Some("main"));
    let diff = read_diff(&real_host.handle, &repo.folder(), "a.txt", None, false)
        .await
        .expect("real diff");
    assert_eq!(diff.file_change.expect("real change").path, "a.txt");
    assert_eq!(repo.snapshot(), before);
}

pub(crate) async fn a15_git_settings_and_untracked_modes() {
    let repo = TempRepo::new("a15");
    repo.write_text("blank.txt", "one\n\ntwo\nthree\n");
    repo.write_text("old.txt", "same\nline\n");
    repo.write_text("filtered.txt", "alpha\n");
    repo.write_text(".gitattributes", "filtered.txt filter=cleanmark\n");
    repo.commit("initial");
    add_submodule(&repo);
    let marks = TempDir::new("a15-marks");
    let clean_mark = marks.path().join("clean.mark");
    set_setting(repo.path(), "color.ui", "always");
    set_setting(repo.path(), "color.diff", "always");
    set_setting(repo.path(), "diff.noprefix", "true");
    set_setting(repo.path(), "diff.mnemonicPrefix", "true");
    set_setting(repo.path(), "diff.suppressBlankEmpty", "true");
    set_setting(repo.path(), "diff.submodule", "log");
    set_setting(repo.path(), "diff.renames", "false");
    set_setting(
        repo.path(),
        "filter.cleanmark.clean",
        &helper_command("--helper-clean", &clean_mark),
    );
    set_setting(repo.path(), "filter.cleanmark.required", "true");
    repo.write_text("blank.txt", "one\n\ntwo\nfour\n");
    repo.write_text("filtered.txt", "alpha changed\n");
    repo.git(&["mv", "old.txt", "new.txt"]);
    repo.write_text("new.txt", "same\nline\nchanged\n");
    repo.write_text("loose.txt", "loose\n");
    repo.write_text("folder/inner.txt", "inner\n");
    let host = spawn_git_host();
    check_patch_settings(&host, &repo, &clean_mark).await;
    check_untracked_modes(&host, &repo).await;
}

async fn check_patch_settings(host: &raktar_host::HostTask, repo: &TempRepo, clean_mark: &Path) {
    let blank = read_diff(&host.handle, &repo.folder(), "blank.txt", None, false)
        .await
        .expect("blank diff");
    assert!(!blank.patch.contains('\u{1b}'));
    assert!(blank.patch.contains("diff --git a/blank.txt b/blank.txt"));
    assert!(blank.patch.contains("--- a/blank.txt"));
    assert!(blank.patch.contains("+++ b/blank.txt"));
    assert!(blank.patch.contains("\n \n"), "{}", blank.patch);
    let filtered = read_diff(&host.handle, &repo.folder(), "filtered.txt", None, false)
        .await
        .expect("filtered diff");
    assert!(filtered.file_change.is_some());
    assert!(clean_mark.exists(), "clean filter mark missing");
    let renamed = read_diff(
        &host.handle,
        &repo.folder(),
        "new.txt",
        Some("old.txt"),
        false,
    )
    .await
    .expect("rename diff");
    let change = renamed.file_change.expect("rename change");
    assert_eq!(change.change_kind, FileChangeKind::Renamed);
    assert_eq!(change.previous_path.as_deref(), Some("old.txt"));
    let submodule = read_diff(&host.handle, &repo.folder(), "sub", None, false)
        .await
        .expect("submodule diff");
    assert!(submodule.file_change.is_some());
    assert!(submodule.patch.contains("Subproject commit"));
    assert!(!submodule.patch.contains("Submodule "));
}

async fn check_untracked_modes(host: &raktar_host::HostTask, repo: &TempRepo) {
    set_setting(repo.path(), "status.showUntrackedFiles", "no");
    let hidden = read_state(&host.handle, &repo.folder())
        .await
        .expect("state with untracked hidden");
    let names = changed_names(&hidden);
    assert!(names.contains(&"loose.txt".to_string()));
    assert!(names.contains(&"folder/".to_string()));
    assert!(!names.contains(&"folder/inner.txt".to_string()));
    let inside = read_diff(
        &host.handle,
        &repo.folder(),
        "folder/inner.txt",
        None,
        false,
    )
    .await
    .expect("untracked file inside folder");
    assert_eq!(
        inside.file_change.expect("inside change").change_kind,
        FileChangeKind::Added
    );
    set_setting(repo.path(), "status.showUntrackedFiles", "all");
    let listed = read_state(&host.handle, &repo.folder())
        .await
        .expect("state with untracked all");
    let names = changed_names(&listed);
    assert!(names.contains(&"loose.txt".to_string()));
    assert!(names.contains(&"folder/inner.txt".to_string()));
    assert!(!names.contains(&"folder/".to_string()));
}

fn add_submodule(repo: &TempRepo) {
    let sub = TempRepo::new("a15-sub");
    sub.write_text("sub.txt", "one\n");
    sub.commit("sub initial");
    repo.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        &sub.folder(),
        "sub",
    ]);
    repo.commit("add submodule");
    repo.git_in(
        "sub",
        &[
            "-c",
            "user.name=Raktar Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-m",
            "sub update",
        ],
    );
}

fn set_setting(folder: &Path, key: &str, value: &str) {
    let mut command = Command::new("git");
    command.current_dir(folder).args(["config", key, value]);
    for name in REMOVED_NAMES {
        command.env_remove(name);
    }
    let output = command.output().expect("run git config");
    assert!(
        output.status.success(),
        "git config failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn changed_names(state: &raktar_host::RepositoryState) -> Vec<String> {
    state
        .changed_files
        .iter()
        .map(|file| file.path.clone())
        .collect()
}

pub(crate) async fn a16_literal_paths_and_folder() {
    let repo = TempRepo::new("a16");
    repo.write_text("b[1].txt", "one\n");
    repo.write_text("b1.txt", "other\n");
    repo.write_text("old[1].txt", "same\nline\n");
    repo.write_text("dir/one.txt", "one\n");
    repo.write_text("dir/two.txt", "two\n");
    repo.commit("initial");
    repo.write_text("b[1].txt", "one changed\n");
    repo.write_text("b1.txt", "other changed\n");
    repo.git(&["mv", "old[1].txt", "new[1].txt"]);
    repo.write_text("new[1].txt", "same\nline\nchanged\n");
    repo.write_text("dir/one.txt", "one changed\n");
    repo.write_text("dir/two.txt", "two changed\n");
    let host = spawn_git_host();
    let bracket = read_diff(&host.handle, &repo.folder(), "b[1].txt", None, false)
        .await
        .expect("bracket diff");
    let change = bracket.file_change.expect("bracket change");
    assert_eq!(change.path, "b[1].txt");
    assert_eq!(bracket.patch.matches("diff --git ").count(), 1);
    assert!(!bracket.patch.contains("b/b1.txt"));
    let renamed = read_diff(
        &host.handle,
        &repo.folder(),
        "new[1].txt",
        Some("old[1].txt"),
        false,
    )
    .await
    .expect("special rename diff");
    let change = renamed.file_change.expect("special rename change");
    assert_eq!(change.change_kind, FileChangeKind::Renamed);
    assert_eq!(change.previous_path.as_deref(), Some("old[1].txt"));
    assert_eq!(renamed.patch.matches("diff --git ").count(), 1);
    let folder = read_diff(&host.handle, &repo.folder(), "dir", None, false)
        .await
        .expect("folder diff");
    assert_eq!(folder, raktar_host::FileDiff::no_change());
    if cfg!(unix) {
        check_unix_special_paths().await;
    }
}

async fn check_unix_special_paths() {
    let repo = TempRepo::new("a16-unix");
    for name in ["star*.txt", "q?.txt", ":colon.txt"] {
        repo.write_text(name, "one\n");
    }
    repo.write_text("old*.txt", "same\nline\n");
    repo.commit("initial");
    for name in ["star*.txt", "q?.txt", ":colon.txt"] {
        repo.write_text(name, "one changed\n");
        let host = spawn_git_host();
        let diff = read_diff(&host.handle, &repo.folder(), name, None, false)
            .await
            .expect("special path diff");
        let change = diff.file_change.expect("special path change");
        assert_eq!(change.path, name);
        assert_eq!(diff.patch.matches("diff --git ").count(), 1);
    }
    repo.git(&["mv", "old*.txt", "new*.txt"]);
    repo.write_text("new*.txt", "same\nline\nchanged\n");
    let host = spawn_git_host();
    let renamed = read_diff(
        &host.handle,
        &repo.folder(),
        "new*.txt",
        Some("old*.txt"),
        false,
    )
    .await
    .expect("special previous path diff");
    let change = renamed.file_change.expect("special previous change");
    assert_eq!(change.change_kind, FileChangeKind::Renamed);
    assert_eq!(change.previous_path.as_deref(), Some("old*.txt"));
    assert_eq!(renamed.patch.matches("diff --git ").count(), 1);
}
