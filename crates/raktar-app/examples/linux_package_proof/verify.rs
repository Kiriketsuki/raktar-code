//! Verifies Linux release archive entries, unpacked file permissions and desktop metadata.

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::parse::{
    DESKTOP_FILE_NAME, EXPECTED_ARCHIVE_ENTRIES, EXPECTED_DATA_FILES, EXPECTED_EXECUTABLES,
    verify_archive_entries, verify_desktop_entry,
};

pub fn verify_package(archive_path: &Path, app_dir: &Path) -> Result<(), String> {
    let entries = list_tar_entries(archive_path)?;
    verify_archive_entries(&entries)?;
    verify_executables(app_dir)?;
    verify_data_files(app_dir)?;
    let desktop_path = app_dir.join(DESKTOP_FILE_NAME);
    let desktop_text = fs::read_to_string(&desktop_path)
        .map_err(|err| format!("could not read {}: {err}", desktop_path.display()))?;
    verify_desktop_entry(&desktop_text)?;
    println!(
        "package_verified=true entries={}",
        EXPECTED_ARCHIVE_ENTRIES.len()
    );
    Ok(())
}

fn list_tar_entries(archive_path: &Path) -> Result<Vec<String>, String> {
    let output = Command::new("tar")
        .arg("-tzf")
        .arg(archive_path)
        .output()
        .map_err(|err| format!("could not run tar on {}: {err}", archive_path.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("tar -tzf failed: {}", stderr.trim()));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(stdout.lines().map(str::to_string).collect())
}

fn verify_executables(app_dir: &Path) -> Result<(), String> {
    for name in EXPECTED_EXECUTABLES {
        let path = app_dir.join(name);
        if !is_executable(&path) {
            return Err(format!(
                "missing executable after unpack: {}",
                path.display()
            ));
        }
    }
    Ok(())
}

fn verify_data_files(app_dir: &Path) -> Result<(), String> {
    for name in EXPECTED_DATA_FILES {
        let path = app_dir.join(name);
        let meta = fs::metadata(&path)
            .map_err(|err| format!("missing file after unpack {}: {err}", path.display()))?;
        if !meta.is_file() || meta.len() == 0 {
            return Err(format!("empty file after unpack: {}", path.display()));
        }
    }
    Ok(())
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    const EXEC_MASK: u32 = 0o111;
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    meta.is_file() && (meta.permissions().mode() & EXEC_MASK) != 0
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    meta.is_file() && meta.len() > 0
}
