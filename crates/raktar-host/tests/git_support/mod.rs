#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use raktar_host::{
    FileDiff, FileDiffRequest, HostCall, HostConfig, HostError, HostHandle, HostReply, HostTask,
    RepositoryState, RepositoryStateRequest, resolve_executable, spawn_host,
};
use tokio::time::timeout;

const GIT_NAME: &str = "git";
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-host-git-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp folder");
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn folder(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub struct TempRepo {
    dir: TempDir,
}

impl TempRepo {
    pub fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        let repo = Self { dir };
        repo.git(&["init", "-q", "-b", "main"]);
        repo.git(&["config", "user.email", "test@example.com"]);
        repo.git(&["config", "user.name", "Raktar Test"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo.git(&["config", "commit.gpgsign", "false"]);
        repo
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    pub fn folder(&self) -> String {
        self.dir.folder()
    }

    pub fn write(&self, relative: &str, bytes: &[u8]) {
        let path = self.path().join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent folder");
        }
        fs::write(&path, bytes).expect("write repo file");
    }

    pub fn write_text(&self, relative: &str, text: &str) {
        self.write(relative, text.as_bytes());
    }

    pub fn read(&self, relative: &str) -> Vec<u8> {
        fs::read(self.path().join(relative)).expect("read repo file")
    }

    pub fn git(&self, arguments: &[&str]) -> String {
        self.git_in("", arguments)
    }

    pub fn git_in(&self, relative: &str, arguments: &[&str]) -> String {
        let mut command = Command::new(GIT_NAME);
        command
            .current_dir(self.path().join(relative))
            .args(arguments);
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_NAMESPACE",
        ] {
            command.env_remove(name);
        }
        let output = command.output().expect("run git");
        assert!(
            output.status.success(),
            "git {arguments:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    pub fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }

    pub fn snapshot(&self) -> RepoSnapshot {
        let mut files = Vec::new();
        collect_files(self.path(), "", &mut files);
        files.sort();
        let index = fs::read(self.path().join(".git/index")).expect("read index");
        let branch = self
            .git(&["symbolic-ref", "--short", "HEAD"])
            .trim()
            .to_string();
        let head = self.git(&["rev-parse", "HEAD"]).trim().to_string();
        let staged = self.git(&["ls-files", "--stage"]);
        RepoSnapshot {
            files,
            index,
            branch,
            head,
            staged,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct RepoSnapshot {
    pub files: Vec<(String, Vec<u8>)>,
    pub index: Vec<u8>,
    pub branch: String,
    pub head: String,
    pub staged: String,
}

fn collect_files(folder: &Path, prefix: &str, files: &mut Vec<(String, Vec<u8>)>) {
    let entries = fs::read_dir(folder).expect("read repo folder");
    for entry in entries {
        let entry = entry.expect("read repo entry");
        let name = entry.file_name().to_string_lossy().into_owned();
        if prefix.is_empty() && name == ".git" {
            continue;
        }
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let path = entry.path();
        if entry.file_type().expect("entry type").is_dir() {
            collect_files(&path, &relative, files);
        } else {
            files.push((relative, fs::read(path).expect("read repo file")));
        }
    }
}

pub fn git_program() -> String {
    let path_value = std::env::var("PATH").unwrap_or_default();
    let current = std::env::current_dir().expect("current folder");
    let resolved = resolve_executable(GIT_NAME, &path_value, &[], &current, &current)
        .unwrap_or_else(|error| panic!("resolve git: {}", error.message()));
    resolved.to_string_lossy().into_owned()
}

pub fn missing_git_program() -> String {
    let mut path =
        std::env::temp_dir().join(format!("raktar-host-missing-git-{}", std::process::id()));
    if cfg!(windows) {
        path = path.with_extension("exe");
    }
    path.to_string_lossy().into_owned()
}

pub fn git_host_config() -> HostConfig {
    HostConfig {
        git_executable: git_program(),
        ..HostConfig::default()
    }
}

pub fn host_config_with_git(git_executable: &str) -> HostConfig {
    HostConfig {
        git_executable: git_executable.to_string(),
        ..HostConfig::default()
    }
}

pub fn host_config_with_git_timeout(git_executable: &str, timeout_ms: u64) -> HostConfig {
    HostConfig {
        git_executable: git_executable.to_string(),
        git_timeout_ms: timeout_ms,
        ..HostConfig::default()
    }
}

pub fn spawn_git_host() -> HostTask {
    spawn_host(git_host_config())
}

pub async fn call(handle: &HostHandle, request: HostCall) -> HostReply {
    timeout(CALL_TIMEOUT, handle.call(request))
        .await
        .expect("host call completed")
}

pub async fn read_state(handle: &HostHandle, folder: &str) -> Result<RepositoryState, HostError> {
    let request = HostCall::ReadRepositoryState(RepositoryStateRequest {
        folder: folder.to_string(),
    });
    match call(handle, request).await {
        HostReply::RepositoryState { state } => Ok(state),
        HostReply::Error { error } => Err(error),
        reply => panic!("unexpected state reply: {reply:?}"),
    }
}

pub async fn read_diff(
    handle: &HostHandle,
    folder: &str,
    file_path: &str,
    previous_path: Option<&str>,
    ignore_white_space: bool,
) -> Result<FileDiff, HostError> {
    let request = HostCall::ReadFileDiff(FileDiffRequest {
        folder: folder.to_string(),
        file_path: file_path.to_string(),
        previous_path: previous_path.map(str::to_string),
        ignore_white_space,
    });
    match call(handle, request).await {
        HostReply::FileDiff { diff } => Ok(diff),
        HostReply::Error { error } => Err(error),
        reply => panic!("unexpected diff reply: {reply:?}"),
    }
}

pub fn assert_path_eq(actual: &str, expected: &Path) {
    let actual = fs::canonicalize(actual).expect("canonical actual path");
    let expected = fs::canonicalize(expected).expect("canonical expected path");
    assert_eq!(actual, expected);
}
