//! Check that no captured Wayland activation token value leaks into logs, state homes or summary.

use std::fs;
use std::path::{Path, PathBuf};

use crate::walk_steps::WalkReport;

pub const CAPTURED_TOKENS_DIR_NAME: &str = "captured-tokens";
pub const LABWC_TOKEN_FILE_NAME: &str = "labwc.token";
pub const SWAY_TOKEN_FILE_NAME: &str = "sway.token";
const EXPECTED_TOKEN_FILES: [&str; 2] = [LABWC_TOKEN_FILE_NAME, SWAY_TOKEN_FILE_NAME];
const FAILURES_FILE_NAME: &str = "failures.txt";
const STATE_HOME_DIR_NAME: &str = "raktar-code";

pub struct TokenLeakConfig {
    pub token_dir: PathBuf,
    pub scan_dir: PathBuf,
    pub work_dir: PathBuf,
}

struct TokenDirGuard {
    dir: PathBuf,
}

impl Drop for TokenDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Read captured tokens, delete the private token folder and scan logs, state homes and summary.
pub fn run_token_leak_check(cfg: &TokenLeakConfig) -> WalkReport {
    let mut report = WalkReport::new();
    let _cleanup = TokenDirGuard {
        dir: cfg.token_dir.clone(),
    };
    report.note("## Activation token leak check");
    let (tokens, missing) = load_captured_tokens(&cfg.token_dir);
    let _ = fs::remove_dir_all(&cfg.token_dir);
    for msg in missing {
        report.fail(format!("token leak check: {msg}"));
    }
    if tokens.is_empty() {
        return report;
    }
    let files = collect_all_scan_files(&cfg.scan_dir, &cfg.work_dir, &cfg.token_dir);
    match scan_files_for_tokens(&files, &tokens) {
        Ok(scanned) => report.note(format!(
            "- token leak check passed: scanned {scanned} files for {} captured tokens, 0 matches.",
            tokens.len()
        )),
        Err(hits) => {
            for hit in hits {
                report.fail(format!(
                    "token leak check found a captured activation token in {hit}"
                ));
            }
        }
    }
    report
}

/// Load every available token file and report missing or empty ones without stopping the scan.
pub fn load_captured_tokens(token_dir: &Path) -> (Vec<Vec<u8>>, Vec<String>) {
    let mut tokens = Vec::new();
    let mut problems = Vec::new();
    for name in EXPECTED_TOKEN_FILES {
        let path = token_dir.join(name);
        match fs::read(&path) {
            Ok(bytes) => {
                let trimmed = trim_ascii_whitespace(&bytes);
                if trimmed.is_empty() {
                    problems.push(format!("captured activation token file {name} was empty"));
                } else {
                    tokens.push(trimmed.to_vec());
                }
            }
            Err(_) => {
                problems.push(format!("missing captured activation token file {name}"));
            }
        }
    }
    (tokens, problems)
}

/// Collect non-PNG files in `scan_dir`, state homes under `work_dir`, and `work_dir/failures.txt`.
pub fn collect_all_scan_files(scan_dir: &Path, work_dir: &Path, skip_dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect_scannable_files(scan_dir, skip_dir, &mut files);
    collect_work_state_and_log_files(work_dir, skip_dir, &mut files);
    let failures = work_dir.join(FAILURES_FILE_NAME);
    if failures.is_file() {
        files.push(failures);
    }
    files.sort();
    files.dedup();
    files
}

fn trim_ascii_whitespace(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map_or(start, |idx| idx + 1);
    bytes.get(start..end).unwrap_or_default()
}

fn collect_scannable_files(root: &Path, skip_dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == skip_dir {
            continue;
        }
        if path.is_dir() {
            collect_scannable_files(&path, skip_dir, out);
        } else if path.is_file() && !is_image_file(&path) {
            out.push(path);
        }
    }
}

fn collect_work_state_and_log_files(root: &Path, skip_dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == skip_dir || !path.is_dir() {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str());
        if matches!(name, Some("logs") | Some(STATE_HOME_DIR_NAME)) {
            collect_scannable_files(&path, skip_dir, out);
        } else {
            collect_work_state_and_log_files(&path, skip_dir, out);
        }
    }
}

fn is_image_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
}

/// Return scanned file count when no token appears, or the matching file paths on a leak.
pub fn scan_files_for_tokens(files: &[PathBuf], tokens: &[Vec<u8>]) -> Result<usize, Vec<String>> {
    let mut hits = Vec::new();
    let mut scanned = 0usize;
    for path in files {
        let Ok(bytes) = fs::read(path) else {
            continue;
        };
        scanned += 1;
        if tokens
            .iter()
            .any(|needle| bytes_contain_subslice(&bytes, needle))
        {
            hits.push(path.display().to_string());
        }
    }
    if hits.is_empty() {
        Ok(scanned)
    } else {
        Err(hits)
    }
}

pub fn bytes_contain_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}
