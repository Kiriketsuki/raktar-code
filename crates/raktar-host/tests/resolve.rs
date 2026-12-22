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
    let by_name =
        resolve_executable("agent", &path_value, &[], &dir.path).expect("resolve on PATH");
    same_file(&by_name, &path_executable);
    let by_path = resolve_executable(&path_executable.to_string_lossy(), "", &[], &dir.path)
        .expect("resolve path");
    same_file(&by_path, &path_executable);
    let by_home = resolve_executable("~/bin/agent", "", &[], &home).expect("resolve home marker");
    same_file(&by_home, &home_executable);
    let environment = vec![EnvironmentVariable {
        name: "PATH".to_string(),
        value: path_value.clone(),
    }];
    let empty_path = dir.path.join("empty-bin").to_string_lossy().into_owned();
    let by_provider = resolve_executable("agent", &empty_path, &environment, &dir.path)
        .expect("provider PATH resolves");
    same_file(&by_provider, &path_executable);
}

#[test]
fn a2_missing_batch_and_non_runnable_files_are_errors() {
    let dir = TempDir::new("errors");
    let bin = dir.path.join("bin");
    fs::create_dir_all(&bin).expect("create bin");
    let path_value = bin.to_string_lossy().into_owned();
    let missing =
        resolve_executable("missing-agent", &path_value, &[], &dir.path).expect_err("missing name");
    assert_eq!(missing.tag(), HostErrorTag::ExecutableNotFound);
    assert!(missing.message().contains("PATH"));
    let missing_path = bin.join("missing-agent.exe");
    let missing_path_error =
        resolve_executable(&missing_path.to_string_lossy(), "", &[], &dir.path)
            .expect_err("missing path");
    assert_eq!(missing_path_error.tag(), HostErrorTag::ExecutableNotFound);
    let batch = bin.join("agent.bat");
    fs::write(&batch, b"@echo off\r\n").expect("write batch file");
    let batch_error =
        resolve_executable(&batch.to_string_lossy(), "", &[], &dir.path).expect_err("batch path");
    assert_eq!(batch_error.tag(), HostErrorTag::BatchFileUnsupported);
    assert!(batch_error.message().contains("underlying executable"));
    let cmd = bin.join("agent.cmd");
    fs::write(&cmd, b"@echo off\r\n").expect("write cmd file");
    let cmd_error =
        resolve_executable(&cmd.to_string_lossy(), "", &[], &dir.path).expect_err("cmd path");
    assert_eq!(cmd_error.tag(), HostErrorTag::BatchFileUnsupported);
    if cfg!(windows) {
        let error =
            resolve_executable("agent", &path_value, &[], &dir.path).expect_err("batch on PATH");
        assert_eq!(error.tag(), HostErrorTag::BatchFileUnsupported);
    }
    let non_runnable_name = if cfg!(windows) { "plain.txt" } else { "plain" };
    let non_runnable = bin.join(non_runnable_name);
    fs::write(&non_runnable, b"data").expect("write non-runnable file");
    let error = resolve_executable(&non_runnable.to_string_lossy(), "", &[], &dir.path)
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
    let resolved =
        resolve_executable(&padded_path, "", &[], &dir.path).expect("trimmed path resolves");
    same_file(&resolved, &executable);
    let error = resolve_executable(" \t\u{FEFF}\u{00A0}", "", &[], &dir.path)
        .expect_err("empty executable");
    assert_eq!(error.tag(), HostErrorTag::ExecutableEmpty);
}
