use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use raktar_host::{EnvironmentVariable, HostErrorTag, resolve_executable, trim_outer_white_space};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-host-resolve-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write_runnable(path: &Path) {
    fs::write(path, b"").expect("write runnable file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions).expect("set executable bit");
    }
}

fn same_file(left: &Path, right: &Path) {
    let left = fs::canonicalize(left).expect("canonical left");
    let right = fs::canonicalize(right).expect("canonical right");
    assert_eq!(left, right);
}

#[test]
fn a2_resolves_name_on_path_path_and_home_marker() {
    let dir = TempDir::new("available");
    let path_bin = dir.path.join("path-bin");
    let home = dir.path.join("home");
    let home_bin = home.join("bin");
    fs::create_dir_all(&path_bin).expect("create path bin");
    fs::create_dir_all(&home_bin).expect("create home bin");
    let file_name = if cfg!(windows) { "agent.exe" } else { "agent" };
    let path_executable = path_bin.join(file_name);
    let home_executable = home_bin.join(file_name);
    write_runnable(&path_executable);
    write_runnable(&home_executable);
    let path_value = path_bin.to_string_lossy().into_owned();
    let by_name = resolve_executable("agent", &path_value, &[], &dir.path, &dir.path)
        .expect("resolve on PATH");
    assert!(by_name.is_absolute());
    same_file(&by_name, &path_executable);
    let by_path = resolve_executable(
        &path_executable.to_string_lossy(),
        "",
        &[],
        &dir.path,
        &dir.path,
    )
    .expect("resolve path");
    assert!(by_path.is_absolute());
    same_file(&by_path, &path_executable);
    let by_home =
        resolve_executable("~/bin/agent", "", &[], &home, &dir.path).expect("resolve home marker");
    assert!(by_home.is_absolute());
    same_file(&by_home, &home_executable);
    let environment = vec![EnvironmentVariable {
        name: "PATH".to_string(),
        value: path_value.clone(),
    }];
    let empty_path = dir.path.join("empty-bin").to_string_lossy().into_owned();
    let by_provider = resolve_executable("agent", &empty_path, &environment, &dir.path, &dir.path)
        .expect("provider PATH resolves");
    assert!(by_provider.is_absolute());
    same_file(&by_provider, &path_executable);
}

#[test]
fn a2_missing_batch_and_non_runnable_files_are_errors() {
    let dir = TempDir::new("errors");
    let bin = dir.path.join("bin");
    fs::create_dir_all(&bin).expect("create bin");
    let path_value = bin.to_string_lossy().into_owned();
    let missing = resolve_executable("missing-agent", &path_value, &[], &dir.path, &dir.path)
        .expect_err("missing name");
    assert_eq!(missing.tag(), HostErrorTag::ExecutableNotFound);
    assert!(missing.message().contains("PATH"));
    let missing_path = bin.join("missing-agent.exe");
    let missing_path_error = resolve_executable(
        &missing_path.to_string_lossy(),
        "",
        &[],
        &dir.path,
        &dir.path,
    )
    .expect_err("missing path");
    assert_eq!(missing_path_error.tag(), HostErrorTag::ExecutableNotFound);
    let batch = bin.join("agent.bat");
    fs::write(&batch, b"@echo off\r\n").expect("write batch file");
    let batch_error = resolve_executable(&batch.to_string_lossy(), "", &[], &dir.path, &dir.path)
        .expect_err("batch path");
    assert_eq!(batch_error.tag(), HostErrorTag::BatchFileUnsupported);
    assert!(batch_error.message().contains("underlying executable"));
    let cmd = bin.join("agent.cmd");
    fs::write(&cmd, b"@echo off\r\n").expect("write cmd file");
    let cmd_error = resolve_executable(&cmd.to_string_lossy(), "", &[], &dir.path, &dir.path)
        .expect_err("cmd path");
    assert_eq!(cmd_error.tag(), HostErrorTag::BatchFileUnsupported);
    if cfg!(windows) {
        let error = resolve_executable("agent", &path_value, &[], &dir.path, &dir.path)
            .expect_err("batch on PATH");
        assert_eq!(error.tag(), HostErrorTag::BatchFileUnsupported);
    }
    let non_runnable_name = if cfg!(windows) { "plain.txt" } else { "plain" };
    let non_runnable = bin.join(non_runnable_name);
    fs::write(&non_runnable, b"data").expect("write non-runnable file");
    let error = resolve_executable(
        &non_runnable.to_string_lossy(),
        "",
        &[],
        &dir.path,
        &dir.path,
    )
    .expect_err("non-runnable file");
    assert_eq!(error.tag(), HostErrorTag::ExecutableNotRunnable);
}

#[test]
fn b3_trims_executable_with_b42_character_set() {
    let padded = "\u{0009}\u{000A}\u{000B}\u{000C}\u{000D} \u{00A0}\u{3000}\u{2028}\u{2029}\u{FEFF}value\u{FEFF} \u{2003}";
    assert_eq!(trim_outer_white_space(padded), "value");
    assert_eq!(
        trim_outer_white_space("\u{0085}value\u{0085}"),
        "\u{0085}value\u{0085}"
    );
    let dir = TempDir::new("trim");
    let file_name = if cfg!(windows) { "agent.exe" } else { "agent" };
    let executable = dir.path.join(file_name);
    write_runnable(&executable);
    let padded_path = format!("\u{FEFF}\t{}\u{2028} ", executable.to_string_lossy());
    let resolved = resolve_executable(&padded_path, "", &[], &dir.path, &dir.path)
        .expect("trimmed path resolves");
    same_file(&resolved, &executable);
    let error = resolve_executable(" \t\u{FEFF}\u{00A0}", "", &[], &dir.path, &dir.path)
        .expect_err("empty executable");
    assert_eq!(error.tag(), HostErrorTag::ExecutableEmpty);
}

#[test]
fn a4_path_search_skips_unreadable_entries_and_non_runnable_files() {
    let dir = TempDir::new("skip-path");
    let bin = dir.path.join("bin");
    let not_runnable_dir = dir.path.join("not-runnable");
    fs::create_dir_all(&bin).expect("create bin");
    fs::create_dir_all(&not_runnable_dir).expect("create not runnable dir");
    let file_name = if cfg!(windows) { "agent.exe" } else { "agent" };
    let executable = bin.join(file_name);
    write_runnable(&executable);
    fs::write(not_runnable_dir.join("agent"), b"data").expect("write non-runnable file");
    let blocked = dir.path.join("blocked-entry");
    fs::write(&blocked, b"blocked").expect("write blocked entry");
    let invalid = format!("{}\0", dir.path.join("invalid-entry").display());
    let separator = if cfg!(windows) { ';' } else { ':' };
    let path_value = format!(
        "{}{}{}{}{}{}{}",
        blocked.display(),
        separator,
        invalid,
        separator,
        not_runnable_dir.display(),
        separator,
        bin.display()
    );
    let resolved = resolve_executable("agent", &path_value, &[], &dir.path, &dir.path)
        .expect("search skips blocked and non-runnable entries");
    assert!(resolved.is_absolute());
    same_file(&resolved, &executable);
    let invalid_path = format!("{}\0agent", dir.path.display());
    let error = resolve_executable(&invalid_path, "", &[], &dir.path, &dir.path)
        .expect_err("path value keeps the check error");
    assert_eq!(error.tag(), HostErrorTag::ExecutableCheckFailed);
}

#[test]
fn a5_home_marker_forms_and_user_name() {
    let dir = TempDir::new("home-marker");
    let home = dir.path.join("home");
    let bin = home.join("bin");
    fs::create_dir_all(&bin).expect("create bin");
    let file_name = if cfg!(windows) { "agent.exe" } else { "agent" };
    let executable = bin.join(file_name);
    write_runnable(&executable);
    for marker in ["~/bin/agent", "~\\bin\\agent"] {
        let resolved = resolve_executable(marker, "", &[], &home, &dir.path).expect("home marker");
        assert!(resolved.is_absolute());
        same_file(&resolved, &executable);
    }
    let alone = resolve_executable("~", "", &[], &executable, &dir.path).expect("tilde alone");
    same_file(&alone, &executable);
    let user_bin = dir.path.join("~name").join("bin");
    fs::create_dir_all(&user_bin).expect("create user name folder");
    let relative_target = user_bin.join(file_name);
    write_runnable(&relative_target);
    let resolved = resolve_executable("~name/bin/agent", "", &[], &home, &dir.path)
        .expect("user name path stays relative");
    same_file(&resolved, &relative_target);
}

#[cfg(unix)]
#[test]
fn a5_empty_path_entry_searches_current_folder_in_order() {
    let dir = TempDir::new("empty-path");
    let bin = dir.path.join("bin");
    fs::create_dir_all(&bin).expect("create bin");
    let current_executable = dir.path.join("agent");
    let other_executable = bin.join("agent");
    write_runnable(&current_executable);
    write_runnable(&other_executable);
    let current_first = format!(":{}", bin.display());
    let resolved = resolve_executable("agent", &current_first, &[], &dir.path, &dir.path)
        .expect("empty first entry finds current folder");
    assert!(resolved.is_absolute());
    same_file(&resolved, &current_executable);
    let other_first = format!("{}:", bin.display());
    let resolved = resolve_executable("agent", &other_first, &[], &dir.path, &dir.path)
        .expect("non-empty entry keeps its place");
    same_file(&resolved, &other_executable);
}

#[cfg(unix)]
#[test]
fn a14_b5_empty_path_entry_between_others_searches_current_folder() {
    let dir = TempDir::new("empty-path-between");
    let before = dir.path.join("before");
    let after = dir.path.join("after");
    fs::create_dir_all(&before).expect("create before folder");
    fs::create_dir_all(&after).expect("create after folder");
    let executable = dir.path.join("agent");
    write_runnable(&executable);
    let path_value = format!("{}::{}", before.display(), after.display());
    let resolved = resolve_executable("agent", &path_value, &[], &dir.path, &dir.path)
        .expect("empty middle entry finds current folder");
    same_file(&resolved, &executable);
}

#[test]
fn a14_b5_empty_whole_path_searches_no_folder() {
    let dir = TempDir::new("empty-whole-path");
    let file_name = if cfg!(windows) { "agent.exe" } else { "agent" };
    let executable = dir.path.join(file_name);
    write_runnable(&executable);
    let error = resolve_executable("agent", "", &[], &dir.path, &dir.path)
        .expect_err("empty PATH searches no folder");
    assert_eq!(error.tag(), HostErrorTag::ExecutableNotFound);
    let environment = vec![EnvironmentVariable {
        name: "PATH".to_string(),
        value: String::new(),
    }];
    let error = resolve_executable("agent", "missing-path", &environment, &dir.path, &dir.path)
        .expect_err("empty provider PATH searches no folder");
    assert_eq!(error.tag(), HostErrorTag::ExecutableNotFound);
}

#[cfg(windows)]
#[test]
fn a5_empty_path_entry_skips_current_folder_on_windows() {
    let dir = TempDir::new("empty-path");
    let executable = dir.path.join("agent.exe");
    write_runnable(&executable);
    let error = resolve_executable("agent", ";;", &[], &dir.path, &dir.path)
        .expect_err("Windows skips empty PATH entries");
    assert_eq!(error.tag(), HostErrorTag::ExecutableNotFound);
}

#[test]
fn a3_relative_path_value_becomes_absolute_against_current_folder() {
    let dir = TempDir::new("relative");
    let tools = dir.path.join("tools");
    fs::create_dir_all(&tools).expect("create tools");
    let file_name = if cfg!(windows) { "agent.exe" } else { "agent" };
    let executable = tools.join(file_name);
    write_runnable(&executable);
    let resolved = resolve_executable("tools/agent", "", &[], &dir.path, &dir.path)
        .expect("relative path resolves");
    assert!(resolved.is_absolute());
    same_file(&resolved, &executable);
}

#[cfg(unix)]
#[test]
fn b5_backslash_is_a_name_character_on_unix() {
    let dir = TempDir::new("backslash-name");
    let bin = dir.path.join("bin");
    fs::create_dir_all(&bin).expect("create bin");
    let executable = bin.join("dir\\agent");
    write_runnable(&executable);
    let path_value = bin.to_string_lossy().into_owned();
    let resolved = resolve_executable("dir\\agent", &path_value, &[], &dir.path, &dir.path)
        .expect("backslash name resolves on PATH");
    assert!(resolved.is_absolute());
    same_file(&resolved, &executable);
}

#[cfg(windows)]
#[test]
fn b5_backslash_is_a_path_separator_on_windows() {
    let dir = TempDir::new("backslash-path");
    let sub = dir.path.join("sub");
    fs::create_dir_all(&sub).expect("create sub folder");
    let executable = sub.join("agent.exe");
    write_runnable(&executable);
    let resolved = resolve_executable("sub\\agent.exe", "", &[], &dir.path, &dir.path)
        .expect("backslash path resolves");
    assert!(resolved.is_absolute());
    same_file(&resolved, &executable);
}
