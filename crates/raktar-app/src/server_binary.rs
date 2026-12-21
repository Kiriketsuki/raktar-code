use std::path::{Path, PathBuf};

/// Environment variable that overrides the server binary path.
pub const SERVER_BINARY_ENV: &str = "RAKTAR_SERVER_BIN";

const SERVER_BINARY_STEM: &str = "raktar-server";
const MAX_ANCESTOR_DEPTH: usize = 6;

/// Error from finding the server executable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerBinaryError {
    EmptyOverride,
    OverrideNotFound(PathBuf),
    NotFound,
}

impl ServerBinaryError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::EmptyOverride => "empty-server-binary-override",
            Self::OverrideNotFound(_) => "server-binary-override-not-found",
            Self::NotFound => "server-binary-not-found",
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::EmptyOverride => "RAKTAR_SERVER_BIN is set but empty",
            Self::OverrideNotFound(_) => "the server binary named by RAKTAR_SERVER_BIN is missing",
            Self::NotFound => "could not find the raktar-server executable",
        }
    }
}

/// Name of the server executable on this platform.
pub fn server_executable_name() -> String {
    format!("{SERVER_BINARY_STEM}{}", std::env::consts::EXE_SUFFIX)
}

/// Find the server binary: environment override, sibling, then Cargo target folder.
pub fn resolve_server_binary<F>(
    override_path: Option<&Path>,
    current_exe: Option<&Path>,
    is_file: &F,
) -> Result<PathBuf, ServerBinaryError>
where
    F: Fn(&Path) -> bool,
{
    if let Some(path) = override_path {
        if path.as_os_str().is_empty() {
            return Err(ServerBinaryError::EmptyOverride);
        }
        if is_file(path) {
            return Ok(path.to_path_buf());
        }
        return Err(ServerBinaryError::OverrideNotFound(path.to_path_buf()));
    }
    let name = server_executable_name();
    let Some(directory) = current_exe.and_then(Path::parent) else {
        return Err(ServerBinaryError::NotFound);
    };
    for ancestor in directory.ancestors().take(MAX_ANCESTOR_DEPTH) {
        let candidate = ancestor.join(&name);
        if is_file(&candidate) {
            return Ok(candidate);
        }
    }
    Err(ServerBinaryError::NotFound)
}

/// Find the server binary for the current process environment.
pub fn find_server_binary() -> Result<PathBuf, ServerBinaryError> {
    let override_value = std::env::var_os(SERVER_BINARY_ENV);
    let override_path = override_value.as_deref().map(Path::new);
    // A missing current executable path leaves only the environment override.
    let current = std::env::current_exe().ok();
    resolve_server_binary(override_path, current.as_deref(), &|path| path.is_file())
}
