use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::error::{HostError, HostErrorTag};
use crate::messages::EnvironmentVariable;

const HOME_MARKER: &str = "~";
const BATCH_EXTENSIONS: [&str; 2] = ["bat", "cmd"];
const NOT_TRIM_CHAR: char = '\u{0085}';
const BYTE_ORDER_MARK: char = '\u{FEFF}';
#[cfg(windows)]
const DEFAULT_PATH_EXTENSIONS: &str = ".COM;.EXE;.BAT;.CMD";
#[cfg(unix)]
const EXECUTE_BITS: u32 = 0o111;

#[cfg(windows)]
const PATH_SEPARATOR: char = ';';
#[cfg(not(windows))]
const PATH_SEPARATOR: char = ':';

pub fn trim_outer_white_space(value: &str) -> &str {
    value.trim_matches(is_trim_character)
}

fn is_trim_character(ch: char) -> bool {
    (ch.is_whitespace() && ch != NOT_TRIM_CHAR) || ch == BYTE_ORDER_MARK
}

/// Resolve a configured executable value to a runnable absolute file.
///
/// Reads the file system and blocks. Call it outside the async workers.
pub fn resolve_executable(
    executable: &str,
    path_value: &str,
    environment: &[EnvironmentVariable],
    home_folder: &Path,
    current_folder: &Path,
) -> Result<PathBuf, HostError> {
    let trimmed = trim_outer_white_space(executable);
    if trimmed.is_empty() {
        return Err(HostError::new(HostErrorTag::ExecutableEmpty));
    }
    #[cfg(windows)]
    let extensions = windows_extensions(environment);
    #[cfg(not(windows))]
    let extensions: Vec<String> = Vec::new();
    if is_path_value(trimmed) {
        let candidate = expand_home_marker(trimmed, home_folder);
        let candidate = make_absolute(&candidate, current_folder);
        return check_candidates(&candidate, &extensions);
    }
    let effective_path = environment_value("PATH", environment).unwrap_or(path_value);
    search_path(trimmed, effective_path, &extensions, current_folder)
}

fn is_path_value(value: &str) -> bool {
    has_home_marker(value)
        || value.chars().any(is_path_value_separator)
        || Path::new(value).is_absolute()
}

fn has_home_marker(value: &str) -> bool {
    let Some(rest) = value.strip_prefix(HOME_MARKER) else {
        return false;
    };
    rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\')
}

fn is_path_value_separator(ch: char) -> bool {
    ch == '/' || (cfg!(windows) && ch == '\\')
}

fn is_home_separator(ch: char) -> bool {
    ch == '/' || ch == '\\'
}

fn expand_home_marker(value: &str, home_folder: &Path) -> PathBuf {
    let Some(rest) = value.strip_prefix(HOME_MARKER) else {
        return PathBuf::from(value);
    };
    if rest.is_empty() {
        return home_folder.to_path_buf();
    }
    let Some(rest) = strip_separator_prefix(rest) else {
        return PathBuf::from(value);
    };
    let mut path = home_folder.to_path_buf();
    for component in rest
        .split(is_home_separator)
        .filter(|part| !part.is_empty())
    {
        path.push(component);
    }
    path
}

fn strip_separator_prefix(value: &str) -> Option<&str> {
    value.strip_prefix('/').or_else(|| value.strip_prefix('\\'))
}

fn make_absolute(path: &Path, current_folder: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        current_folder.join(path)
    }
}

fn search_path(
    name: &str,
    path_value: &str,
    extensions: &[String],
    current_folder: &Path,
) -> Result<PathBuf, HostError> {
    let mut saw_not_runnable = false;
    for directory in path_entries(path_value) {
        let base = make_absolute(&Path::new(directory).join(name), current_folder);
        match check_candidates(&base, extensions) {
            Ok(path) => return Ok(path),
            Err(error) if error.tag() == HostErrorTag::BatchFileUnsupported => return Err(error),
            Err(error) if error.tag() == HostErrorTag::ExecutableNotRunnable => {
                saw_not_runnable = true;
            }
            Err(_) => {}
        }
    }
    if saw_not_runnable {
        Err(HostError::new(HostErrorTag::ExecutableNotRunnable))
    } else {
        Err(HostError::new(HostErrorTag::ExecutableNotFound))
    }
}

fn path_entries(path_value: &str) -> Vec<&str> {
    // Spec 06 B5: an empty whole PATH searches no folder on any system.
    if path_value.trim().is_empty() {
        return Vec::new();
    }
    let entries = path_value.split(PATH_SEPARATOR).map(str::trim);
    #[cfg(windows)]
    let entries = entries.filter(|entry| !entry.is_empty());
    entries.collect()
}

fn check_candidates(base: &Path, extensions: &[String]) -> Result<PathBuf, HostError> {
    let mut saw_not_runnable = false;
    for candidate in candidate_paths(base, extensions) {
        let metadata = match fs::metadata(&candidate) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(_) => return Err(HostError::new(HostErrorTag::ExecutableCheckFailed)),
        };
        if is_batch_file(&candidate) {
            return Err(HostError::new(HostErrorTag::BatchFileUnsupported));
        }
        if is_runnable(&metadata, &candidate, extensions) {
            return Ok(candidate);
        }
        saw_not_runnable = true;
    }
    if saw_not_runnable {
        Err(HostError::new(HostErrorTag::ExecutableNotRunnable))
    } else {
        Err(HostError::new(HostErrorTag::ExecutableNotFound))
    }
}

fn candidate_paths(base: &Path, extensions: &[String]) -> Vec<PathBuf> {
    let mut paths = vec![base.to_path_buf()];
    if extensions.is_empty() {
        return paths;
    }
    let base_text = base.as_os_str().to_string_lossy().to_ascii_lowercase();
    for extension in extensions {
        if base_text.ends_with(&extension.to_ascii_lowercase()) {
            continue;
        }
        let mut candidate = base.as_os_str().to_os_string();
        candidate.push(extension);
        paths.push(PathBuf::from(candidate));
    }
    paths
}

pub(crate) fn is_batch_file(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
        return false;
    };
    BATCH_EXTENSIONS
        .iter()
        .any(|batch| extension.eq_ignore_ascii_case(batch))
}

#[cfg(windows)]
fn is_runnable(metadata: &fs::Metadata, path: &Path, extensions: &[String]) -> bool {
    if !metadata.is_file() {
        return false;
    }
    let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
        return false;
    };
    extensions.iter().any(|candidate| {
        let extension_name = candidate.trim_start_matches('.');
        !BATCH_EXTENSIONS
            .iter()
            .any(|batch| extension_name.eq_ignore_ascii_case(batch))
            && extension_name.eq_ignore_ascii_case(extension)
    })
}

#[cfg(not(windows))]
fn is_runnable(metadata: &fs::Metadata, _path: &Path, _extensions: &[String]) -> bool {
    is_executable_file(metadata)
}

#[cfg(unix)]
fn is_executable_file(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.is_file() && (metadata.permissions().mode() & EXECUTE_BITS) != 0
}

#[cfg(not(any(windows, unix)))]
fn is_executable_file(metadata: &fs::Metadata) -> bool {
    metadata.is_file()
}

#[cfg(windows)]
fn windows_extensions(environment: &[EnvironmentVariable]) -> Vec<String> {
    let raw = environment_value("PATHEXT", environment).unwrap_or(DEFAULT_PATH_EXTENSIONS);
    raw.split(PATH_SEPARATOR)
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            if entry.starts_with('.') {
                entry.to_string()
            } else {
                format!(".{entry}")
            }
        })
        .collect()
}

fn environment_value<'a>(name: &str, environment: &'a [EnvironmentVariable]) -> Option<&'a str> {
    environment
        .iter()
        .rev()
        .find(|variable| variable_name_matches(&variable.name, name))
        .map(|variable| variable.value.as_str())
}

fn variable_name_matches(candidate: &str, name: &str) -> bool {
    if cfg!(windows) {
        candidate.eq_ignore_ascii_case(name)
    } else {
        candidate == name
    }
}

#[cfg(test)]
mod tests {
    use super::path_entries;

    #[cfg(not(windows))]
    #[test]
    fn b5_a14_empty_path_entries_follow_unix_rules() {
        assert!(path_entries("").is_empty());
        assert!(path_entries("   ").is_empty());
        assert_eq!(path_entries("/bin::/usr"), vec!["/bin", "", "/usr"]);
        assert_eq!(path_entries(":/bin"), vec!["", "/bin"]);
        assert_eq!(path_entries("/bin:"), vec!["/bin", ""]);
    }

    #[cfg(windows)]
    #[test]
    fn b5_a14_empty_path_entries_follow_windows_rules() {
        assert!(path_entries("").is_empty());
        assert!(path_entries("   ").is_empty());
        assert!(path_entries(";;").is_empty());
        assert_eq!(
            path_entries(r"C:\bin;;C:\tools"),
            vec![r"C:\bin", r"C:\tools"]
        );
    }
}
