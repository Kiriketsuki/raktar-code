//! Check that no captured Wayland activation token value leaks into logs or summary.

use std::fs;
use std::path::{Path, PathBuf};

use crate::walk_steps::WalkReport;

pub const CAPTURED_TOKENS_DIR_NAME: &str = "captured-tokens";
pub const LABWC_TOKEN_FILE_NAME: &str = "labwc.token";
pub const SWAY_TOKEN_FILE_NAME: &str = "sway.token";
const EXPECTED_TOKEN_FILES: [&str; 2] = [LABWC_TOKEN_FILE_NAME, SWAY_TOKEN_FILE_NAME];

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

/// Read captured tokens, delete the private token folder and scan all logs and summary.
pub fn run_token_leak_check(cfg: &TokenLeakConfig) -> WalkReport {
    let mut report = WalkReport::new();
    let _cleanup = TokenDirGuard {
        dir: cfg.token_dir.clone(),
    };
    report.note("## Activation token leak check");
    let tokens = match load_expected_tokens(&cfg.token_dir) {
        Ok(tokens) => tokens,
        Err(msg) => {
            report.fail(format!("token leak check setup failed: {msg}"));
            return report;
        }
    };
    let _ = fs::remove_dir_all(&cfg.token_dir);
    let mut files = Vec::new();
    collect_scannable_files(&cfg.scan_dir, &cfg.token_dir, &mut files);
    collect_work_log_files(&cfg.work_dir, &cfg.token_dir, &mut files);
    files.sort();
    files.dedup();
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

fn load_expected_tokens(token_dir: &Path) -> Result<Vec<Vec<u8>>, String> {
    let mut tokens = Vec::new();
    for name in EXPECTED_TOKEN_FILES {
        let path = token_dir.join(name);
        let bytes = fs::read(&path)
            .map_err(|_| format!("missing captured activation token file {name}"))?;
        let trimmed = trim_ascii_whitespace(&bytes);
        if trimmed.is_empty() {
            return Err(format!("captured activation token file {name} was empty"));
        }
        tokens.push(trimmed.to_vec());
    }
    Ok(tokens)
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

fn collect_work_log_files(root: &Path, skip_dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == skip_dir || !path.is_dir() {
            continue;
        }
        if path.file_name().and_then(|n| n.to_str()) == Some("logs") {
            collect_scannable_files(&path, skip_dir, out);
        } else {
            collect_work_log_files(&path, skip_dir, out);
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
