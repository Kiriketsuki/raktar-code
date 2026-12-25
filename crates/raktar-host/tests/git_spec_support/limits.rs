use std::fs;
use std::path::Path;

use raktar_host::{
    DEFAULT_GIT_TIMEOUT_MS, HostConfig, HostErrorTag, MAX_GIT_LIST_OUTPUT_BYTES,
    MAX_GIT_SHORT_OUTPUT_BYTES, MAX_PATCH_BYTES, MAX_UNTRACKED_FILE_BYTES, spawn_host,
};

use crate::git_spec_support::{standin_program, write_control};
use crate::git_support::{TempDir, host_config_with_git_timeout, read_diff, read_state};

const EXPECTED_DEFAULT_GIT_TIMEOUT_MS: u64 = 30_000;
const NORMAL_TIMEOUT_MS: u64 = 5_000;
const SHORT_TIMEOUT_MS: u64 = 150;
const SKIPPED_QUERY_TIMEOUT_MS: u64 = 750;
const SLEEP_PAST_LIMIT_MS: &str = "sleep:1000";
const LONG_SLEEP_PAST_LIMIT_MS: &str = "sleep:30000";
const STATE_FILE: &str = "tracked.txt";
const UNTRACKED_FILE: &str = "untracked.txt";

pub(crate) async fn a11_repository_state_bounds() {
    let dir = TempDir::new("a11");
    let host = spawn_host(host_config_with_git_timeout(
        &standin_program(),
        NORMAL_TIMEOUT_MS,
    ));
    for (key, mode, bound) in [
        ("status_repo", "fill_status", MAX_GIT_LIST_OUTPUT_BYTES),
        ("numstat_repo", "fill_numstat", MAX_GIT_LIST_OUTPUT_BYTES),
        ("info", "pad_info", MAX_GIT_SHORT_OUTPUT_BYTES),
    ] {
        check_state_bound(&host.handle, &dir, key, mode, bound).await;
        check_state_error_bound(&host.handle, &dir, key, bound).await;
    }
}

async fn check_state_bound(
    handle: &raktar_host::HostHandle,
    dir: &TempDir,
    key: &str,
    mode: &str,
    bound: usize,
) {
    let exact = format!("{mode}:{bound}");
    write_control(dir.path(), &[(key, exact.as_str())]);
    let state = read_state(handle, &dir.folder())
        .await
        .expect("exact bound passes");
    assert!(state.is_repository);
    let over = format!("{mode}:{}", bound + 1);
    write_control(dir.path(), &[(key, over.as_str())]);
    let error = read_state(handle, &dir.folder())
        .await
        .expect_err("one byte over bound fails");
    assert_eq!(error.tag(), HostErrorTag::GitError);
}

async fn check_state_error_bound(
    handle: &raktar_host::HostHandle,
    dir: &TempDir,
    key: &str,
    bound: usize,
) {
    let exact = format!("stderr_fill:{bound}");
    write_control(dir.path(), &[(key, exact.as_str())]);
    let state = read_state(handle, &dir.folder())
        .await
        .expect("exact error bound passes");
    assert!(state.is_repository);
    let over = format!("stderr_fill:{}", bound + 1);
    write_control(dir.path(), &[(key, over.as_str())]);
    let error = read_state(handle, &dir.folder())
        .await
        .expect_err("one byte over error bound fails");
    assert_eq!(error.tag(), HostErrorTag::GitError);
}

pub(crate) async fn a12_file_diff_bounds_and_sizes() {
    let dir = TempDir::new("a12");
    let host = spawn_host(host_config_with_git_timeout(
        &standin_program(),
        NORMAL_TIMEOUT_MS,
    ));
    let folder = dir.folder();
    check_line_count_bound(&host.handle, &folder).await;
    check_untracked_list_bound(&host.handle, &folder).await;
    check_patch_bound(&host.handle, &folder).await;
    check_patch_stderr_and_exit(&host.handle, &folder).await;
    check_untracked_file_size(&host, dir).await;
}

async fn check_line_count_bound(handle: &raktar_host::HostHandle, folder: &str) {
    let exact = format!("fill_numstat:{MAX_GIT_LIST_OUTPUT_BYTES}");
    write_control(Path::new(folder), &[("numstat_file", exact.as_str())]);
    let diff = read_diff(handle, folder, STATE_FILE, None, false)
        .await
        .expect("exact line count passes");
    assert!(diff.file_change.is_some());
    let over = format!("fill_numstat:{}", MAX_GIT_LIST_OUTPUT_BYTES + 1);
    write_control(Path::new(folder), &[("numstat_file", over.as_str())]);
    let error = read_diff(handle, folder, STATE_FILE, None, false)
        .await
        .expect_err("line count over bound fails");
    assert_eq!(error.tag(), HostErrorTag::GitError);
}

async fn check_untracked_list_bound(handle: &raktar_host::HostHandle, folder: &str) {
    let exact = format!("fill_status:{MAX_GIT_LIST_OUTPUT_BYTES}");
    write_control(Path::new(folder), &[("status_file", exact.as_str())]);
    let diff = read_diff(handle, folder, STATE_FILE, None, false)
        .await
        .expect("exact untracked list passes");
    assert!(diff.file_change.is_some());
    let over = format!("fill_status:{}", MAX_GIT_LIST_OUTPUT_BYTES + 1);
    write_control(Path::new(folder), &[("status_file", over.as_str())]);
    let partial = read_diff(handle, folder, STATE_FILE, None, false)
        .await
        .expect("untracked list over bound gives partial result");
    assert!(partial.is_truncated);
    assert!(!partial.patch.is_empty());
    let change = partial.file_change.expect("tracked change");
    assert_eq!((change.added_lines, change.removed_lines), (0, 0));
}

async fn check_patch_bound(handle: &raktar_host::HostHandle, folder: &str) {
    let exact = format!("fill:x:{MAX_PATCH_BYTES}");
    write_control(Path::new(folder), &[("patch_file", exact.as_str())]);
    let complete = read_diff(handle, folder, STATE_FILE, None, false)
        .await
        .expect("exact patch completes");
    assert_eq!(complete.patch.len(), MAX_PATCH_BYTES);
    assert!(!complete.is_truncated);
    let over = format!("fill:x:{}", MAX_PATCH_BYTES + 1);
    write_control(Path::new(folder), &[("patch_file", over.as_str())]);
    let cut = read_diff(handle, folder, STATE_FILE, None, false)
        .await
        .expect("longer patch is cut");
    assert_eq!(cut.patch.len(), MAX_PATCH_BYTES);
    assert!(cut.is_truncated);
}

async fn check_patch_stderr_and_exit(handle: &raktar_host::HostHandle, folder: &str) {
    for size in [MAX_PATCH_BYTES, MAX_PATCH_BYTES + 1] {
        let mode = format!("stderr_fill:{size}");
        write_control(Path::new(folder), &[("patch_file", mode.as_str())]);
        let diff = read_diff(handle, folder, STATE_FILE, None, false)
            .await
            .expect("long patch error output is cut");
        assert!(!diff.is_truncated);
        assert!(diff.file_change.is_some());
    }
    write_control(Path::new(folder), &[("patch_file", "exit:2")]);
    let error = read_diff(handle, folder, STATE_FILE, None, false)
        .await
        .expect_err("patch error exit fails");
    assert_eq!(error.tag(), HostErrorTag::GitError);
    let short_over = format!("pad_info:{}", MAX_GIT_SHORT_OUTPUT_BYTES + 1);
    write_control(Path::new(folder), &[("info", short_over.as_str())]);
    let error = read_diff(handle, folder, STATE_FILE, None, false)
        .await
        .expect_err("short query over bound fails file diff");
    assert_eq!(error.tag(), HostErrorTag::GitError);
}

async fn check_untracked_file_size(host: &raktar_host::HostTask, dir: TempDir) {
    write_control(
        dir.path(),
        &[
            ("patch_file", "empty"),
            ("status_file", "untracked_echo"),
            ("patch_untracked", "valid"),
            ("numstat_untracked", "valid"),
        ],
    );
    let folder = dir.folder();
    let inside = dir.path().join("inside.bin");
    create_sized_file(&inside, MAX_UNTRACKED_FILE_BYTES).expect("create 256 MiB file");
    let included = read_diff(&host.handle, &folder, "inside.bin", None, false)
        .await
        .expect("256 MiB untracked file is in diff");
    let change = included.file_change.expect("untracked change");
    assert_eq!(change.path, "inside.bin");
    assert!(!included.patch.is_empty());
    fs::remove_file(&inside).expect("remove 256 MiB file");
    let outside = dir.path().join("outside.bin");
    create_sized_file(&outside, MAX_UNTRACKED_FILE_BYTES + 1).expect("create larger file");
    let partial = read_diff(&host.handle, &folder, "outside.bin", None, false)
        .await
        .expect("larger untracked file gives partial result");
    assert!(partial.is_truncated);
    assert!(partial.file_change.is_none());
    assert!(partial.patch.is_empty());
    fs::remove_file(&outside).expect("remove larger file");
}

fn create_sized_file(path: &Path, size: u64) -> std::io::Result<()> {
    let file = fs::File::create(path)?;
    file.set_len(size)
}

pub(crate) async fn a13_time_limits_and_overflow_ends() {
    let dir = TempDir::new("a13");
    let host = spawn_host(host_config_with_git_timeout(
        &standin_program(),
        SHORT_TIMEOUT_MS,
    ));
    let folder = dir.folder();
    check_timeouts(&host, &dir, &folder).await;
    let overflow_dir = TempDir::new("a13-over");
    let overflow_host = spawn_host(host_config_with_git_timeout(
        &standin_program(),
        NORMAL_TIMEOUT_MS,
    ));
    check_overflow_ends(&overflow_host, overflow_dir).await;
}

async fn check_timeouts(host: &raktar_host::HostTask, dir: &TempDir, folder: &str) {
    let handle = &host.handle;
    for key in ["status_repo", "numstat_repo", "info"] {
        write_control(dir.path(), &[(key, SLEEP_PAST_LIMIT_MS)]);
        let error = read_state(handle, folder)
            .await
            .expect_err("state query timeout fails");
        assert_eq!(error.tag(), HostErrorTag::GitError);
    }
    write_control(dir.path(), &[("numstat_file", SLEEP_PAST_LIMIT_MS)]);
    let error = read_diff(handle, folder, STATE_FILE, None, false)
        .await
        .expect_err("line count timeout fails");
    assert_eq!(error.tag(), HostErrorTag::GitError);
    write_control(dir.path(), &[("info", SLEEP_PAST_LIMIT_MS)]);
    let error = read_diff(handle, folder, STATE_FILE, None, false)
        .await
        .expect_err("short query timeout fails file diff");
    assert_eq!(error.tag(), HostErrorTag::GitError);
    write_control(dir.path(), &[("patch_file", SLEEP_PAST_LIMIT_MS)]);
    let error = read_diff(handle, folder, STATE_FILE, None, false)
        .await
        .expect_err("patch timeout fails");
    assert_eq!(error.tag(), HostErrorTag::GitError);
    write_control(
        dir.path(),
        &[
            ("patch_file", "empty"),
            ("status_file", "untracked_echo"),
            ("patch_untracked", SLEEP_PAST_LIMIT_MS),
        ],
    );
    let error = read_diff(handle, folder, "untracked.txt", None, false)
        .await
        .expect_err("untracked patch timeout fails");
    assert_eq!(error.tag(), HostErrorTag::GitError);
    write_control(dir.path(), &[("status_file", SLEEP_PAST_LIMIT_MS)]);
    let partial = read_diff(handle, folder, STATE_FILE, None, false)
        .await
        .expect("untracked list timeout gives partial result");
    assert!(partial.is_truncated);
}

async fn check_overflow_ends(host: &raktar_host::HostTask, dir: TempDir) {
    let handle = &host.handle;
    let folder = dir.folder();
    for (key, mode, bound) in [
        ("status_repo", "fill_status", MAX_GIT_LIST_OUTPUT_BYTES),
        ("numstat_repo", "fill_numstat", MAX_GIT_LIST_OUTPUT_BYTES),
        ("info", "pad_info", MAX_GIT_SHORT_OUTPUT_BYTES),
    ] {
        let over = format!("{mode}:{}", bound + 1);
        write_control(dir.path(), &[(key, over.as_str())]);
        let error = read_state(handle, &folder)
            .await
            .expect_err("state query over bound fails");
        assert_eq!(error.tag(), HostErrorTag::GitError);
    }
    let over = format!("fill_numstat:{}", MAX_GIT_LIST_OUTPUT_BYTES + 1);
    write_control(dir.path(), &[("numstat_file", over.as_str())]);
    let error = read_diff(handle, &folder, STATE_FILE, None, false)
        .await
        .expect_err("file line count over bound fails");
    assert_eq!(error.tag(), HostErrorTag::GitError);
    let over = format!("fill_status:{}", MAX_GIT_LIST_OUTPUT_BYTES + 1);
    write_control(dir.path(), &[("status_file", over.as_str())]);
    let partial = read_diff(handle, &folder, STATE_FILE, None, false)
        .await
        .expect("untracked list over bound gives partial result");
    assert!(partial.is_truncated);
}

fn logged_kinds(log_path: &Path) -> Vec<String> {
    let text = fs::read_to_string(log_path).expect("read standin log");
    text.lines()
        .filter_map(|line| {
            line.split('\t')
                .next()
                .and_then(|field| field.strip_prefix("kind="))
                .map(str::to_string)
        })
        .collect()
}

fn assert_timed_out_at_target(log_path: &Path, expected_kind: &str) {
    let kinds = logged_kinds(log_path);
    assert_eq!(
        kinds.last().map(String::as_str),
        Some(expected_kind),
        "expected timeout on {expected_kind}, saw {kinds:?}"
    );
}

// 19-A13-01 and 19-A13-02 (spec 19 A13): 30s default timeout and skipped query timeouts.
pub(crate) async fn task_476_19_a13_01_02_default_timeout_and_skipped_queries() {
    assert_eq!(DEFAULT_GIT_TIMEOUT_MS, EXPECTED_DEFAULT_GIT_TIMEOUT_MS);
    assert_eq!(
        HostConfig::default().git_timeout_ms,
        EXPECTED_DEFAULT_GIT_TIMEOUT_MS
    );
    let dir = TempDir::new("task-476-a13-skipped");
    fs::write(dir.path().join(UNTRACKED_FILE), "new\n").expect("write untracked file");
    let host = spawn_host(host_config_with_git_timeout(
        &standin_program(),
        SKIPPED_QUERY_TIMEOUT_MS,
    ));
    let folder = dir.folder();
    for key in ["branch", "head", "config"] {
        let log_path = dir.path().join(format!("state-{key}.log"));
        let log_text = log_path.to_string_lossy().into_owned();
        write_control(
            dir.path(),
            &[("log", &log_text), (key, LONG_SLEEP_PAST_LIMIT_MS)],
        );
        let error = read_state(&host.handle, &folder)
            .await
            .expect_err("state query timeout fails");
        assert_eq!(error.tag(), HostErrorTag::GitError, "state query {key}");
        assert_timed_out_at_target(&log_path, key);
    }
    check_skipped_diff_timeouts(&host.handle, &dir, &folder).await;
}

async fn check_skipped_diff_timeouts(
    handle: &raktar_host::HostHandle,
    dir: &TempDir,
    folder: &str,
) {
    let head_log = dir.path().join("diff-head.log");
    let head_log_text = head_log.to_string_lossy().into_owned();
    write_control(
        dir.path(),
        &[("log", &head_log_text), ("head", LONG_SLEEP_PAST_LIMIT_MS)],
    );
    let error = read_diff(handle, folder, STATE_FILE, None, false)
        .await
        .expect_err("head timeout fails file diff");
    assert_eq!(error.tag(), HostErrorTag::GitError);
    assert_timed_out_at_target(&head_log, "head");

    let numstat_log = dir.path().join("diff-numstat-untracked.log");
    let numstat_log_text = numstat_log.to_string_lossy().into_owned();
    write_control(
        dir.path(),
        &[
            ("log", &numstat_log_text),
            ("patch_file", "empty"),
            ("status_file", "untracked_echo"),
            ("patch_untracked", "valid"),
            ("numstat_untracked", LONG_SLEEP_PAST_LIMIT_MS),
        ],
    );
    let error = read_diff(handle, folder, UNTRACKED_FILE, None, false)
        .await
        .expect_err("numstat_untracked timeout fails file diff");
    assert_eq!(error.tag(), HostErrorTag::GitError);
    assert_timed_out_at_target(&numstat_log, "numstat_untracked");
}
