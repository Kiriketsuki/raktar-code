use std::fs;
use std::path::Path;

use crate::error::HostError;
use crate::git::{
    EXIT_SUCCESS, GitRunner, MAX_UNTRACKED_FILE_BYTES, RepositoryInfo, git_error,
    repository_has_head, repository_info, resolve_git, run_status, validate_folder, validate_path,
    with_globals,
};
use crate::git_parse::{
    MAX_PATCH_BYTES, parse_numstat, parse_status_paths, patch_change_kind, patch_from_bytes,
};
use crate::messages::{ChangedFile, FileChange, FileChangeKind, FileDiff, FileDiffRequest};
use crate::task::HostConfig;

const DIFF_PREFIX_ARGUMENTS: [&str; 2] = ["--src-prefix=a/", "--dst-prefix=b/"];
const DIFF_OPTION_ARGUMENTS: [&str; 4] = [
    "--no-color",
    "--submodule=short",
    "--no-ext-diff",
    "--no-textconv",
];
const NULL_PATH: &str = "/dev/null";
const EXIT_DIFF_FOUND: i32 = 1;

pub async fn read_file_diff(
    config: &HostConfig,
    request: &FileDiffRequest,
) -> Result<FileDiff, HostError> {
    validate_folder(&request.folder)?;
    validate_path(&request.file_path)?;
    if let Some(previous_path) = &request.previous_path {
        validate_path(previous_path)?;
    }
    if request.file_path.is_empty() {
        return Ok(FileDiff::no_change());
    }
    let folder = Path::new(&request.folder);
    let Ok(program) = resolve_git(config, folder).await else {
        return Ok(FileDiff::no_change());
    };
    let git = GitRunner {
        config,
        program: &program,
    };
    let Some(info) = repository_info(&git, folder).await? else {
        return Ok(FileDiff::no_change());
    };
    if is_plain_folder(&info.root, &request.file_path) {
        return Ok(FileDiff::no_change());
    }
    file_diff_for(&git, &info, request).await
}

fn is_plain_folder(root: &Path, file_path: &str) -> bool {
    let path = root.join(file_path);
    let is_directory = fs::symlink_metadata(&path)
        .map(|metadata| metadata.file_type().is_dir())
        .unwrap_or(false);
    is_directory && !path.join(".git").is_file()
}

async fn file_diff_for(
    git: &GitRunner<'_>,
    info: &RepositoryInfo,
    request: &FileDiffRequest,
) -> Result<FileDiff, HostError> {
    let previous_path = request
        .previous_path
        .as_deref()
        .filter(|path| !path.is_empty());
    let has_head = repository_has_head(git, &info.root).await?;
    if !has_head {
        return unborn_file_diff(git, info, request).await;
    }
    let tracked = tracked_diff(git, info, request, previous_path)
        .await?
        .unwrap_or_else(FileDiff::no_change);
    finish_file_diff(git, info, request, tracked).await
}

async fn finish_file_diff(
    git: &GitRunner<'_>,
    info: &RepositoryInfo,
    request: &FileDiffRequest,
    tracked: FileDiff,
) -> Result<FileDiff, HostError> {
    let status = match run_status(git, &info.root, &[request.file_path.as_str()], true).await {
        Ok(output) => output,
        Err(_error) => return Ok(partial_untracked_failure(tracked)),
    };
    let entries = match parse_status_paths(&status.stdout_text()) {
        Ok(entries) => entries,
        Err(_error) => return Ok(partial_untracked_failure(tracked)),
    };
    let is_untracked = entries
        .iter()
        .any(|entry| entry.is_untracked && entry.path == request.file_path);
    if tracked.file_change.is_none() && is_untracked {
        return untracked_file_diff(git, info, request).await;
    }
    Ok(tracked)
}

fn partial_untracked_failure(tracked: FileDiff) -> FileDiff {
    let file_change = tracked.file_change.map(|change| FileChange {
        added_lines: 0,
        removed_lines: 0,
        ..change
    });
    FileDiff {
        file_change,
        patch: tracked.patch,
        is_truncated: true,
    }
}

async fn tracked_diff(
    git: &GitRunner<'_>,
    info: &RepositoryInfo,
    request: &FileDiffRequest,
    previous_path: Option<&str>,
) -> Result<Option<FileDiff>, HostError> {
    let arguments = tracked_patch_arguments(request, previous_path);
    let output = git
        .run_patch(&info.root, arguments, MAX_PATCH_BYTES)
        .await?;
    if !output.stdout_overflow && !output.success() {
        return Err(git_error());
    }
    if output.stdout.is_empty() && !output.stdout_overflow {
        return Ok(None);
    }
    let (patch, is_truncated) = patch_from_bytes(&output.stdout, output.stdout_overflow);
    let numstat_arguments = tracked_numstat_arguments(request, previous_path);
    let numstat_output = git.run_list(&info.root, numstat_arguments).await?;
    if !numstat_output.success() {
        return Err(git_error());
    }
    let numstat = parse_numstat(&numstat_output.stdout_text())?;
    let change = build_file_change(request, previous_path, &patch, &numstat);
    Ok(Some(FileDiff {
        file_change: Some(change),
        patch,
        is_truncated,
    }))
}

fn tracked_patch_arguments(request: &FileDiffRequest, previous_path: Option<&str>) -> Vec<String> {
    let mut arguments = diff_arguments(request.ignore_white_space, previous_path);
    arguments.extend(DIFF_PREFIX_ARGUMENTS.map(str::to_string));
    arguments.push("HEAD".to_string());
    arguments.push("--".to_string());
    arguments.extend(diff_paths(request, previous_path));
    with_globals(arguments)
}

fn tracked_numstat_arguments(
    request: &FileDiffRequest,
    previous_path: Option<&str>,
) -> Vec<String> {
    let mut arguments = diff_arguments(request.ignore_white_space, previous_path);
    arguments.extend(["--numstat", "-z", "HEAD", "--"].map(str::to_string));
    arguments.extend(diff_paths(request, previous_path));
    with_globals(arguments)
}

fn diff_arguments(ignore_white_space: bool, previous_path: Option<&str>) -> Vec<String> {
    let mut arguments = vec!["diff".to_string()];
    arguments.extend(DIFF_OPTION_ARGUMENTS.map(str::to_string));
    if ignore_white_space {
        arguments.push("--ignore-all-space".to_string());
    }
    if previous_path.is_some() {
        arguments.push("--find-renames".to_string());
    } else {
        arguments.push("--no-renames".to_string());
    }
    arguments
}

fn diff_paths(request: &FileDiffRequest, previous_path: Option<&str>) -> Vec<String> {
    let mut paths = Vec::new();
    if let Some(previous_path) = previous_path {
        paths.push(previous_path.to_string());
    }
    paths.push(request.file_path.clone());
    paths
}

fn build_file_change(
    request: &FileDiffRequest,
    previous_path: Option<&str>,
    patch: &str,
    numstat: &[ChangedFile],
) -> FileChange {
    let change_kind = patch_change_kind(patch);
    let previous_path = if change_kind == FileChangeKind::Renamed {
        previous_path.map(str::to_string)
    } else {
        None
    };
    let counts = numstat
        .iter()
        .find(|file| file.path == request.file_path)
        .map(|file| (file.added_lines, file.removed_lines))
        .unwrap_or((0, 0));
    FileChange {
        path: request.file_path.clone(),
        previous_path,
        change_kind,
        added_lines: counts.0,
        removed_lines: counts.1,
    }
}

async fn untracked_file_diff(
    git: &GitRunner<'_>,
    info: &RepositoryInfo,
    request: &FileDiffRequest,
) -> Result<FileDiff, HostError> {
    if is_large_untracked(&info.root, &request.file_path) {
        return Ok(partial_untracked_failure(FileDiff::no_change()));
    }
    untracked_diff(git, info, request).await
}

fn is_large_untracked(root: &Path, file_path: &str) -> bool {
    fs::metadata(root.join(file_path))
        .map(|metadata| metadata.len() > MAX_UNTRACKED_FILE_BYTES)
        .unwrap_or(false)
}

async fn untracked_diff(
    git: &GitRunner<'_>,
    info: &RepositoryInfo,
    request: &FileDiffRequest,
) -> Result<FileDiff, HostError> {
    let arguments = no_index_arguments(
        request,
        &["diff", "--no-index"],
        &["--src-prefix=a/", "--dst-prefix=b/"],
    );
    let output = git
        .run_patch(&info.root, arguments, MAX_PATCH_BYTES)
        .await?;
    if !output.stdout_overflow && !matches!(output.exit_code, Some(EXIT_SUCCESS | EXIT_DIFF_FOUND))
    {
        return Err(git_error());
    }
    if output.stdout.is_empty() && !output.stdout_overflow {
        return Ok(FileDiff::no_change());
    }
    let (patch, is_truncated) = patch_from_bytes(&output.stdout, output.stdout_overflow);
    let numstat_arguments =
        no_index_arguments(request, &["diff", "--no-index"], &["--numstat", "-z"]);
    let numstat_output = git.run_list(&info.root, numstat_arguments).await?;
    if !matches!(
        numstat_output.exit_code,
        Some(EXIT_SUCCESS | EXIT_DIFF_FOUND)
    ) {
        return Err(git_error());
    }
    let numstat = parse_numstat(&numstat_output.stdout_text())?;
    let counts = numstat
        .iter()
        .find(|file| file.path == request.file_path)
        .map(|file| (file.added_lines, file.removed_lines))
        .unwrap_or((0, 0));
    Ok(FileDiff {
        file_change: Some(FileChange {
            path: request.file_path.clone(),
            previous_path: None,
            change_kind: FileChangeKind::Added,
            added_lines: counts.0,
            removed_lines: counts.1,
        }),
        patch,
        is_truncated,
    })
}

fn no_index_arguments(request: &FileDiffRequest, command: &[&str], mode: &[&str]) -> Vec<String> {
    let mut arguments: Vec<String> = command.iter().map(|value| (*value).to_string()).collect();
    arguments.extend(DIFF_OPTION_ARGUMENTS.map(str::to_string));
    if request.ignore_white_space {
        arguments.push("--ignore-all-space".to_string());
    }
    arguments.extend(mode.iter().map(|value| (*value).to_string()));
    arguments.push("--".to_string());
    arguments.push(NULL_PATH.to_string());
    arguments.push(request.file_path.clone());
    with_globals(arguments)
}

async fn unborn_file_diff(
    git: &GitRunner<'_>,
    info: &RepositoryInfo,
    request: &FileDiffRequest,
) -> Result<FileDiff, HostError> {
    let status = match run_status(git, &info.root, &[request.file_path.as_str()], true).await {
        Ok(output) => output,
        Err(_error) => return Ok(partial_untracked_failure(FileDiff::no_change())),
    };
    let entries = match parse_status_paths(&status.stdout_text()) {
        Ok(entries) => entries,
        Err(_error) => return Ok(partial_untracked_failure(FileDiff::no_change())),
    };
    if !entries.iter().any(|entry| entry.path == request.file_path) {
        return Ok(FileDiff::no_change());
    }
    untracked_file_diff(git, info, request).await
}
