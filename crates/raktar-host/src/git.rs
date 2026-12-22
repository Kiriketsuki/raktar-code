use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::error::{HostError, HostErrorTag};
use crate::messages::{EnvironmentVariable, StartProcess};
use crate::process_capture::{CaptureLimits, capture_process};
use crate::resolve::resolve_executable;
use crate::task::HostConfig;

pub const DEFAULT_GIT_TIMEOUT_MS: u64 = 30_000;
pub const MAX_GIT_LIST_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_GIT_SHORT_OUTPUT_BYTES: usize = 1_000_000;
pub const MAX_UNTRACKED_FILE_BYTES: u64 = 256 * 1024 * 1024;
pub(crate) const NO_EXTERNAL_HELPERS: [&str; 2] = ["--no-ext-diff", "--no-textconv"];
const GIT_GLOBAL_ARGUMENTS: [&str; 16] = [
    "--no-optional-locks",
    "--no-pager",
    "-c",
    "core.quotepath=false",
    "-c",
    "color.ui=false",
    "-c",
    "color.diff=false",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "safe.bareRepository=explicit",
    "-c",
    "diff.suppressBlankEmpty=false",
    "-c",
    "diff.submodule=short",
];
const GIT_ENVIRONMENT: [(&str, &str); 4] = [
    ("LC_ALL", "C"),
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_LITERAL_PATHSPECS", "1"),
];
const GIT_REMOVED_ENVIRONMENT: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
];
pub(crate) const EXIT_SUCCESS: i32 = 0;
const EXIT_DETACHED: i32 = 1;
const EXIT_FATAL: i32 = 128;

pub(crate) struct GitOutput {
    pub(crate) exit_code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    stderr: Vec<u8>,
    pub(crate) stdout_overflow: bool,
    stderr_overflow: bool,
}

impl GitOutput {
    pub(crate) fn success(&self) -> bool {
        self.exit_code == Some(EXIT_SUCCESS)
    }

    pub(crate) fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

pub(crate) struct RepositoryInfo {
    pub(crate) root: PathBuf,
    pub(crate) root_text: String,
    pub(crate) git_dir: PathBuf,
}

pub(crate) struct GitRunner<'a> {
    pub(crate) config: &'a HostConfig,
    pub(crate) program: &'a Path,
}

impl GitRunner<'_> {
    async fn run_with_limits(
        &self,
        folder: &Path,
        arguments: Vec<String>,
        limits: CaptureLimits,
    ) -> Result<GitOutput, HostError> {
        let request = StartProcess {
            program: self.program.to_string_lossy().into_owned(),
            arguments,
            environment: git_environment(),
            remove_environment: git_removed_environment(),
            working_folder: folder.to_string_lossy().into_owned(),
        };
        let capture = capture_process(&request, self.config, self.config.git_timeout_ms, limits)
            .await
            .map_err(|_error| git_error())?;
        Ok(GitOutput {
            exit_code: capture.exit_code,
            stdout: capture.stdout,
            stderr: capture.stderr,
            stdout_overflow: capture.stdout_overflow,
            stderr_overflow: capture.stderr_overflow,
        })
    }

    pub(crate) async fn run_short(
        &self,
        folder: &Path,
        arguments: Vec<String>,
    ) -> Result<GitOutput, HostError> {
        let limits = CaptureLimits::bounded(MAX_GIT_SHORT_OUTPUT_BYTES);
        let output = self.run_with_limits(folder, arguments, limits).await?;
        if output.stdout_overflow || output.stderr_overflow {
            return Err(git_error());
        }
        Ok(output)
    }

    pub(crate) async fn run_list(
        &self,
        folder: &Path,
        arguments: Vec<String>,
    ) -> Result<GitOutput, HostError> {
        let limits = CaptureLimits::bounded(MAX_GIT_LIST_OUTPUT_BYTES);
        let output = self.run_with_limits(folder, arguments, limits).await?;
        if output.stdout_overflow || output.stderr_overflow {
            return Err(git_error());
        }
        Ok(output)
    }

    pub(crate) async fn run_patch(
        &self,
        folder: &Path,
        arguments: Vec<String>,
        limit: usize,
    ) -> Result<GitOutput, HostError> {
        self.run_with_limits(folder, arguments, CaptureLimits::patch(limit))
            .await
    }
}

pub(crate) async fn repository_info(
    git: &GitRunner<'_>,
    folder: &Path,
) -> Result<Option<RepositoryInfo>, HostError> {
    let arguments = with_globals(vec![
        "rev-parse".to_string(),
        "--show-toplevel".to_string(),
        "--absolute-git-dir".to_string(),
    ]);
    let output = git.run_short(folder, arguments).await?;
    if !output.success() {
        if is_not_repository(&output) {
            return Ok(None);
        }
        return Err(git_error());
    }
    Ok(Some(parse_repository_info(&output.stdout_text())?))
}

fn parse_repository_info(text: &str) -> Result<RepositoryInfo, HostError> {
    let mut lines = text.lines().map(|line| line.trim_end_matches('\r'));
    let root_text = lines.next().ok_or_else(git_error)?;
    let git_dir_text = lines.next().ok_or_else(git_error)?;
    if root_text.is_empty() || git_dir_text.is_empty() || lines.any(|line| !line.is_empty()) {
        return Err(git_error());
    }
    Ok(RepositoryInfo {
        root: PathBuf::from(root_text),
        root_text: root_text.to_string(),
        git_dir: PathBuf::from(git_dir_text),
    })
}

fn is_not_repository(output: &GitOutput) -> bool {
    output.exit_code == Some(EXIT_FATAL)
        && output
            .stderr_text()
            .to_ascii_lowercase()
            .contains("not a git repository")
}

pub(crate) async fn read_branch(
    git: &GitRunner<'_>,
    root: &Path,
) -> Result<Option<String>, HostError> {
    let arguments = with_globals(vec![
        "symbolic-ref".to_string(),
        "--quiet".to_string(),
        "--short".to_string(),
        "HEAD".to_string(),
    ]);
    let output = git.run_short(root, arguments).await?;
    match output.exit_code {
        Some(EXIT_SUCCESS) => {
            let name = output.stdout_text().trim().to_string();
            if name.is_empty() {
                return Err(git_error());
            }
            Ok(Some(name))
        }
        Some(EXIT_DETACHED) => Ok(None),
        _ => Err(git_error()),
    }
}

pub(crate) async fn repository_has_head(
    git: &GitRunner<'_>,
    root: &Path,
) -> Result<bool, HostError> {
    let arguments = with_globals(vec![
        "rev-parse".to_string(),
        "--quiet".to_string(),
        "--verify".to_string(),
        "HEAD".to_string(),
    ]);
    let output = git.run_short(root, arguments).await?;
    match output.exit_code {
        Some(EXIT_SUCCESS) => Ok(true),
        Some(EXIT_DETACHED) => Ok(false),
        _ => Err(git_error()),
    }
}

pub(crate) fn index_locked(git_dir: &Path) -> Result<bool, HostError> {
    match fs::metadata(git_dir.join("index.lock")) {
        Ok(_metadata) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(_error) => Err(git_error()),
    }
}

pub(crate) async fn run_status(
    git: &GitRunner<'_>,
    folder: &Path,
    paths: &[&str],
    untracked_all: bool,
) -> Result<GitOutput, HostError> {
    let untracked_mode = if untracked_all {
        "--untracked-files=all"
    } else {
        "--untracked-files=normal"
    };
    let mut arguments = vec![
        "status".to_string(),
        "--porcelain=v1".to_string(),
        "-z".to_string(),
        untracked_mode.to_string(),
        "--find-renames".to_string(),
    ];
    if !paths.is_empty() {
        arguments.push("--".to_string());
        arguments.extend(paths.iter().map(|path| (*path).to_string()));
    }
    let output = git.run_list(folder, with_globals(arguments)).await?;
    if output.success() {
        return Ok(output);
    }
    if is_index_lock_error(&output) {
        return Err(HostError::new(HostErrorTag::IndexLocked));
    }
    Err(git_error())
}

pub(crate) async fn read_untracked_all(
    git: &GitRunner<'_>,
    root: &Path,
) -> Result<bool, HostError> {
    let arguments = with_globals(vec![
        "config".to_string(),
        "--get".to_string(),
        "status.showUntrackedFiles".to_string(),
    ]);
    let output = git.run_short(root, arguments).await?;
    match output.exit_code {
        Some(EXIT_SUCCESS) => Ok(output.stdout_text().trim().eq_ignore_ascii_case("all")),
        Some(EXIT_DETACHED) => Ok(false),
        _ => Err(git_error()),
    }
}

fn is_index_lock_error(output: &GitOutput) -> bool {
    let stderr = output.stderr_text().to_ascii_lowercase();
    stderr.contains("index.lock") && stderr.contains("file exists")
}

pub(crate) fn status_failure(output: &GitOutput) -> HostError {
    if is_index_lock_error(output) {
        HostError::new(HostErrorTag::IndexLocked)
    } else {
        git_error()
    }
}

pub(crate) async fn resolve_git(config: &HostConfig, folder: &Path) -> Result<PathBuf, HostError> {
    let executable = config.git_executable.clone();
    let folder = folder.to_path_buf();
    tokio::task::spawn_blocking(move || resolve_git_blocking(&executable, &folder))
        .await
        .map_err(|_error| git_error())?
}

fn resolve_git_blocking(executable: &str, folder: &Path) -> Result<PathBuf, HostError> {
    let path_value = std::env::var("PATH").unwrap_or_default();
    let home = home_folder(folder);
    resolve_executable(executable, &path_value, &[], &home, folder)
}

fn home_folder(fallback: &Path) -> PathBuf {
    for name in ["USERPROFILE", "HOME"] {
        if let Some(value) = std::env::var_os(name)
            && !value.is_empty()
        {
            return PathBuf::from(value);
        }
    }
    fallback.to_path_buf()
}

pub(crate) fn validate_folder(folder: &str) -> Result<(), HostError> {
    if folder.trim().is_empty() || folder.contains('\0') || !Path::new(folder).is_absolute() {
        return Err(HostError::new(HostErrorTag::InvalidWorkingFolder));
    }
    Ok(())
}

pub(crate) fn validate_path(path: &str) -> Result<(), HostError> {
    if path.contains('\0') {
        return Err(HostError::new(HostErrorTag::InvalidArgument));
    }
    Ok(())
}

fn git_environment() -> Vec<EnvironmentVariable> {
    GIT_ENVIRONMENT
        .iter()
        .map(|(name, value)| EnvironmentVariable {
            name: (*name).to_string(),
            value: (*value).to_string(),
        })
        .collect()
}

fn git_removed_environment() -> Vec<String> {
    GIT_REMOVED_ENVIRONMENT
        .iter()
        .map(|name| (*name).to_string())
        .collect()
}

fn global_arguments() -> Vec<String> {
    GIT_GLOBAL_ARGUMENTS
        .iter()
        .map(|value| (*value).to_string())
        .collect()
}

pub(crate) fn with_globals(mut arguments: Vec<String>) -> Vec<String> {
    let mut values = global_arguments();
    values.append(&mut arguments);
    values
}

pub(crate) fn git_error() -> HostError {
    HostError::new(HostErrorTag::GitError)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_environment_and_arguments_enforce_safety_rules() {
        let environment = git_environment();
        assert!(
            environment
                .iter()
                .any(|variable| variable.name == "GIT_LITERAL_PATHSPECS" && variable.value == "1")
        );
        let removed = git_removed_environment();
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_NAMESPACE",
        ] {
            assert!(removed.iter().any(|removed_name| removed_name == name));
        }
        let arguments = with_globals(Vec::new());
        for expected in [
            "core.fsmonitor=false",
            "safe.bareRepository=explicit",
            "diff.suppressBlankEmpty=false",
            "diff.submodule=short",
            "--no-optional-locks",
        ] {
            assert!(arguments.iter().any(|argument| argument == expected));
        }
    }
}
