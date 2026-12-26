//! Linux-only activation token file transfer for a second app start (#750).

use std::path::Path;

use crate::second_start_rule::ActivationToken;

pub const SHOW_TOKEN_FILE: &str = "second-start.token";
#[cfg(target_os = "linux")]
pub const SHOW_TOKEN_TEMP_PREFIX: &str = "second-start.token.";

#[cfg(target_os = "linux")]
mod platform {
    use std::fs::{self, OpenOptions};
    use std::io::{self, Read, Write};
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    use std::path::{Path, PathBuf};

    use super::{SHOW_TOKEN_FILE, SHOW_TOKEN_TEMP_PREFIX};
    use crate::second_start_rule::{ActivationToken, MAX_ACTIVATION_TOKEN_READ_BYTES};

    const XDG_ACTIVATION_TOKEN_ENV_VAR: &str = "XDG_ACTIVATION_TOKEN";
    const UNIX_TOKEN_FILE_MODE: u32 = 0o600;

    pub(super) fn read_env_token() -> Option<ActivationToken> {
        let raw = std::env::var(XDG_ACTIVATION_TOKEN_ENV_VAR).ok()?;
        ActivationToken::parse(&raw)
    }

    pub(super) fn write_or_clear_token(
        state_home: &Path,
        pid: u32,
        token: Option<&ActivationToken>,
    ) {
        match token {
            Some(token) => write_token_atomic(state_home, pid, token),
            None => {
                remove_path_if_present(&state_home.join(SHOW_TOKEN_FILE), "clear_without_token")
            }
        }
    }

    pub(super) fn take_token(state_home: &Path) -> Option<ActivationToken> {
        let path = state_home.join(SHOW_TOKEN_FILE);
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return None,
            Err(err) => {
                log_token_error("stat", err.kind());
                return None;
            }
        };
        if !meta.file_type().is_file() {
            remove_path_if_present(&path, "remove_non_file");
            return None;
        }
        let bytes = read_verified_regular_file(&path, meta.dev(), meta.ino());
        remove_path_if_present(&path, "remove_after_read");
        bytes.and_then(|raw| ActivationToken::from_bytes(&raw))
    }

    pub(super) fn remove_token_file(state_home: &Path) {
        remove_path_if_present(&state_home.join(SHOW_TOKEN_FILE), "remove_token");
    }

    pub(super) fn cleanup_second_process_files(state_home: &Path, pid: u32) {
        remove_path_if_present(&temp_token_path(state_home, pid), "cleanup_temp");
        remove_path_if_present(&state_home.join(SHOW_TOKEN_FILE), "cleanup_token");
    }

    fn write_token_atomic(state_home: &Path, pid: u32, token: &ActivationToken) {
        let temp = temp_token_path(state_home, pid);
        let target = state_home.join(SHOW_TOKEN_FILE);
        remove_path_if_present(&temp, "remove_stale_temp");
        let write_result = create_and_write_temp(&temp, token);
        if let Err((step, err)) = write_result {
            remove_path_if_present(&temp, "cleanup_failed_temp");
            log_token_error(step, err.kind());
            return;
        }
        if let Err(err) = fs::rename(&temp, &target) {
            remove_path_if_present(&temp, "cleanup_failed_rename");
            log_token_error("rename", err.kind());
        }
    }

    fn create_and_write_temp(
        temp: &Path,
        token: &ActivationToken,
    ) -> Result<(), (&'static str, io::Error)> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(UNIX_TOKEN_FILE_MODE)
            .open(temp)
            .map_err(|err| ("create_temp", err))?;
        file.write_all(token.as_str().as_bytes())
            .map_err(|err| ("write_temp", err))?;
        file.flush().map_err(|err| ("flush_temp", err))
    }

    fn read_verified_regular_file(
        path: &Path,
        expected_dev: u64,
        expected_ino: u64,
    ) -> Option<Vec<u8>> {
        let mut file = match OpenOptions::new().read(true).open(path) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return None,
            Err(err) => {
                log_token_error("open", err.kind());
                return None;
            }
        };
        let open_meta = match file.metadata() {
            Ok(meta) => meta,
            Err(err) => {
                log_token_error("fstat", err.kind());
                return None;
            }
        };
        if !open_meta.file_type().is_file()
            || open_meta.dev() != expected_dev
            || open_meta.ino() != expected_ino
        {
            return None;
        }
        let mut bytes = Vec::new();
        match Read::take(&mut file, MAX_ACTIVATION_TOKEN_READ_BYTES as u64).read_to_end(&mut bytes)
        {
            Ok(_) => Some(bytes),
            Err(err) => {
                log_token_error("read", err.kind());
                None
            }
        }
    }

    fn temp_token_path(state_home: &Path, pid: u32) -> PathBuf {
        state_home.join(format!("{SHOW_TOKEN_TEMP_PREFIX}{pid}"))
    }

    fn remove_path_if_present(path: &Path, step: &str) {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return,
            Err(err) => {
                log_token_error(step, err.kind());
                return;
            }
        };
        let result = if meta.file_type().is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        };
        if let Err(err) = result
            && err.kind() != io::ErrorKind::NotFound
        {
            log_token_error(step, err.kind());
        }
    }

    fn log_token_error(step: &str, kind: io::ErrorKind) {
        let kind_tag = error_kind_tag(kind);
        crate::app_log_writer::log_event(
            "second_start_token_io_failed",
            &[("step", step), ("kind", kind_tag)],
        );
        eprintln!(
            "{}",
            crate::app_log::format_event_line(
                "second_start_token_io_failed",
                &[("step", step), ("kind", kind_tag)],
            )
        );
    }

    fn error_kind_tag(kind: io::ErrorKind) -> &'static str {
        match kind {
            io::ErrorKind::NotFound => "not_found",
            io::ErrorKind::PermissionDenied => "permission_denied",
            io::ErrorKind::AlreadyExists => "already_exists",
            io::ErrorKind::IsADirectory => "is_a_directory",
            io::ErrorKind::NotADirectory => "not_a_directory",
            io::ErrorKind::InvalidInput => "invalid_input",
            _ => "io_error",
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use std::path::Path;

    use crate::second_start_rule::ActivationToken;

    pub(super) fn read_env_token() -> Option<ActivationToken> {
        None
    }

    pub(super) fn write_or_clear_token(
        _state_home: &Path,
        _pid: u32,
        _token: Option<&ActivationToken>,
    ) {
    }

    pub(super) fn take_token(_state_home: &Path) -> Option<ActivationToken> {
        None
    }

    pub(super) fn remove_token_file(_state_home: &Path) {}

    pub(super) fn cleanup_second_process_files(_state_home: &Path, _pid: u32) {}
}

pub(crate) fn read_env_token() -> Option<ActivationToken> {
    platform::read_env_token()
}

pub(crate) fn write_or_clear_token(state_home: &Path, pid: u32, token: Option<&ActivationToken>) {
    platform::write_or_clear_token(state_home, pid, token);
}

pub(crate) fn take_token(state_home: &Path) -> Option<ActivationToken> {
    platform::take_token(state_home)
}

pub(crate) fn remove_token_file(state_home: &Path) {
    platform::remove_token_file(state_home);
}

pub(crate) fn cleanup_second_process_files(state_home: &Path, pid: u32) {
    platform::cleanup_second_process_files(state_home, pid);
}
