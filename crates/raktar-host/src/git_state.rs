use std::collections::BTreeMap;
use std::path::Path;

use crate::error::{HostError, HostErrorTag};
use crate::git::{
    GitRunner, NO_EXTERNAL_HELPERS, RepositoryInfo, git_error, index_locked, read_branch,
    read_untracked_all, repository_has_head, repository_info, resolve_git, run_status,
    status_failure, validate_folder, with_globals,
};
use crate::git_parse::{StatusPath, parse_numstat, parse_status_paths};
use crate::messages::{ChangedFile, RepositoryState, RepositoryStateRequest};
use crate::task::HostConfig;

const EMPTY_TREE_HASH: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

pub async fn read_repository_state(
    config: &HostConfig,
    request: &RepositoryStateRequest,
) -> Result<RepositoryState, HostError> {
    validate_folder(&request.folder)?;
    let folder = Path::new(&request.folder);
    if !folder_is_directory(folder).await {
        return Ok(RepositoryState::not_a_repository());
    }
    let program = resolve_git(config, folder)
        .await
        .map_err(|_error| git_error())?;
    let git = GitRunner {
        config,
        program: &program,
    };
    let Some(info) = repository_info(&git, folder).await? else {
        return Ok(RepositoryState::not_a_repository());
    };
    state_for_repository(&git, &info).await
}

async fn folder_is_directory(folder: &Path) -> bool {
    let folder = folder.to_path_buf();
    tokio::task::spawn_blocking(move || folder.is_dir())
        .await
        .unwrap_or(false)
}

async fn state_for_repository(
    git: &GitRunner<'_>,
    info: &RepositoryInfo,
) -> Result<RepositoryState, HostError> {
    if index_locked(&info.git_dir)? {
        return Err(HostError::new(HostErrorTag::IndexLocked));
    }
    let branch_name = read_branch(git, &info.root).await?;
    let has_head = repository_has_head(git, &info.root).await?;
    let untracked_all = read_untracked_all(git, &info.root).await?;
    let status = run_status(git, &info.root, &[], untracked_all).await?;
    let entries = parse_status_paths(&status.stdout_text())?;
    let numstat = repository_numstat(git, &info.root, has_head).await?;
    let changed_files = build_changed_files(entries, &numstat);
    let added_lines = total_lines(&changed_files, |file| file.added_lines);
    let removed_lines = total_lines(&changed_files, |file| file.removed_lines);
    Ok(RepositoryState {
        is_repository: true,
        repository_root: Some(info.root_text.clone()),
        branch_name,
        has_working_tree_changes: !changed_files.is_empty(),
        changed_files,
        added_lines,
        removed_lines,
    })
}

async fn repository_numstat(
    git: &GitRunner<'_>,
    root: &Path,
    has_head: bool,
) -> Result<Vec<ChangedFile>, HostError> {
    let mut arguments = vec![
        "diff-index".to_string(),
        "--find-renames".to_string(),
        "--numstat".to_string(),
        "-z".to_string(),
    ];
    arguments.extend(NO_EXTERNAL_HELPERS.map(str::to_string));
    if has_head {
        arguments.push("HEAD".to_string());
    } else {
        arguments.push("--cached".to_string());
        arguments.push(EMPTY_TREE_HASH.to_string());
    }
    let output = git.run_list(root, with_globals(arguments)).await?;
    if !output.success() {
        return Err(status_failure(&output));
    }
    parse_numstat(&output.stdout_text())
}

fn build_changed_files(entries: Vec<StatusPath>, numstat: &[ChangedFile]) -> Vec<ChangedFile> {
    let counts: BTreeMap<String, (u64, u64)> = numstat
        .iter()
        .map(|file| (file.path.clone(), (file.added_lines, file.removed_lines)))
        .collect();
    let paths: BTreeMap<String, ()> = entries.into_iter().map(|entry| (entry.path, ())).collect();
    paths
        .into_keys()
        .map(|path| {
            let (added_lines, removed_lines) = counts.get(&path).copied().unwrap_or((0, 0));
            ChangedFile {
                path,
                added_lines,
                removed_lines,
            }
        })
        .collect()
}

fn total_lines(files: &[ChangedFile], select: impl Fn(&ChangedFile) -> u64) -> u64 {
    files
        .iter()
        .fold(0u64, |sum, file| sum.saturating_add(select(file)))
}
