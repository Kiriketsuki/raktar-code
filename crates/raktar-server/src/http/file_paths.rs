//! Pure path rules shared by the file routes of spec 16 and spec 19.

#[cfg(windows)]
use std::path::Prefix;
use std::path::{Component, Path, PathBuf};

#[cfg(not(windows))]
const UNIX_DOUBLE_SLASH_ROOT: &str = "//";
#[cfg(not(windows))]
const UNIX_TRIPLE_SLASH_ROOT: &str = "///";
#[cfg(not(windows))]
const UNIX_SEPARATOR: char = '/';
#[cfg(windows)]
const WINDOWS_UNC_PREFIX: &str = r"\\";
#[cfg(windows)]
const VERBATIM_PREFIX_BACKSLASH: &str = r"\\?\";
#[cfg(windows)]
const VERBATIM_PREFIX_SLASH: &str = "//?/";
const CUR_DIR_SEGMENT: &str = ".";
const PARENT_DIR_SEGMENT: &str = "..";
const QUESTION_SEGMENT: &str = "?";
const ROOT_COMPONENT_KEY: &str = "root";
const NETWORK_ROOT_KEY: &str = "network";
const PARENT_COMPONENT_KEY: &str = "..";
const NETWORK_PREFIX_KEY_COUNT: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum HostPathForm {
    LocalAbsolute(PathBuf),
    Relative(PathBuf),
    Network {
        server: String,
        share: String,
        rest: Vec<String>,
    },
    Invalid,
}

impl HostPathForm {
    pub(super) fn to_path_buf(&self) -> PathBuf {
        match self {
            Self::LocalAbsolute(path) | Self::Relative(path) => path.clone(),
            Self::Network {
                server,
                share,
                rest,
            } => build_network_path(server, share, rest),
            Self::Invalid => PathBuf::new(),
        }
    }
}

pub(super) enum RelativePath {
    Parts(Vec<String>),
    NamesFolder,
}

pub(super) fn classify_path(text: &str) -> HostPathForm {
    if text.is_empty() {
        return HostPathForm::Invalid;
    }
    #[cfg(not(windows))]
    {
        classify_unix_path(text)
    }
    #[cfg(windows)]
    {
        classify_windows_path(text)
    }
}

pub(super) fn classify_resolved_path(path: &Path) -> HostPathForm {
    #[cfg(windows)]
    {
        let Some(text) = path.to_str() else {
            return HostPathForm::Invalid;
        };
        if let Some(stripped) = strip_windows_verbatim_for_resolved(text) {
            return classify_path(&stripped);
        }
        classify_path(text)
    }
    #[cfg(not(windows))]
    {
        if let Some(text) = path.to_str() {
            return classify_path(text);
        }
        classify_non_utf8_unix_path(path)
    }
}

pub(super) fn normalize_lexical(path: &Path) -> PathBuf {
    #[cfg(not(windows))]
    if let Some((server, share, tail)) = path.to_str().and_then(parse_unix_network_prefix) {
        return normalize_unix_network_clamped(server, share, tail);
    }
    normalize_standard_lexical(path)
}

pub(super) fn relative_parts(candidate: &Path) -> Option<RelativePath> {
    let mut parts: Vec<String> = Vec::new();
    for component in candidate.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                let _ = parts.pop()?;
            }
            Component::Normal(part) => {
                parts.push(part.to_string_lossy().into_owned());
            }
            Component::Prefix(_) | Component::RootDir => return None,
        }
    }
    if parts.is_empty() {
        Some(RelativePath::NamesFolder)
    } else {
        Some(RelativePath::Parts(parts))
    }
}

pub(super) fn relative_into_folder(folder: &Path, candidate: &Path) -> Option<(PathBuf, String)> {
    let RelativePath::Parts(parts) = relative_parts(candidate)? else {
        return None;
    };
    let mut target = folder.to_path_buf();
    for part in &parts {
        target.push(part);
    }
    Some((target, parts.join("/")))
}

pub(super) fn convert_windows_drive_form(text: &str) -> String {
    #[cfg(windows)]
    if let Some(converted) = windows_drive_form(text) {
        return converted;
    }
    text.to_string()
}

#[cfg(windows)]
pub(super) fn windows_drive_form(text: &str) -> Option<String> {
    let rest = text.strip_prefix('/')?;
    let mut chars = rest.chars();
    let letter = chars.next()?;
    if !letter.is_ascii_alphabetic() {
        return None;
    }
    let tail = chars.as_str();
    if tail.is_empty() {
        return Some(format!("{}:\\", letter.to_ascii_uppercase()));
    }
    let tail = tail.strip_prefix('/')?;
    Some(format!(
        "{}:\\{}",
        letter.to_ascii_uppercase(),
        tail.replace('/', "\\")
    ))
}

pub(super) fn is_absolute_host_path(path: &Path) -> bool {
    #[cfg(windows)]
    {
        path.has_root()
    }
    #[cfg(not(windows))]
    {
        path.is_absolute()
    }
}

pub(super) fn host_path_is_within(candidate: &HostPathForm, base: &HostPathForm) -> bool {
    let (Some(candidate_keys), Some(base_keys)) = (component_keys(candidate), component_keys(base))
    else {
        return false;
    };
    candidate_keys.starts_with(&base_keys)
}

pub(super) fn path_is_same(left: &Path, right: &Path) -> bool {
    let left_form = classify_resolved_path(left);
    let right_form = classify_resolved_path(right);
    let (Some(left_keys), Some(right_keys)) =
        (component_keys(&left_form), component_keys(&right_form))
    else {
        return false;
    };
    left_keys == right_keys
}

#[cfg(test)]
pub(super) fn path_is_within(candidate: &Path, base: &Path) -> bool {
    let candidate_form = classify_resolved_path(candidate);
    let base_form = classify_resolved_path(base);
    host_path_is_within(&candidate_form, &base_form)
}

pub(super) fn path_is_strictly_within(candidate: &Path, base: &Path) -> bool {
    let candidate_form = classify_resolved_path(candidate);
    let base_form = classify_resolved_path(base);
    let (Some(candidate_keys), Some(base_keys)) =
        (component_keys(&candidate_form), component_keys(&base_form))
    else {
        return false;
    };
    candidate_keys.len() > base_keys.len() && candidate_keys.starts_with(&base_keys)
}

pub(super) fn relative_path_from_root(root: &Path, target: &Path) -> Option<String> {
    let root_form = classify_resolved_path(root);
    let target_form = classify_resolved_path(target);
    let (Some(root_keys), Some(target_keys)) =
        (component_keys(&root_form), component_keys(&target_form))
    else {
        return None;
    };
    if target_keys.len() < root_keys.len() || !target_keys.starts_with(&root_keys) {
        return None;
    }
    match target_form {
        HostPathForm::Network { rest, .. } => {
            let start = root_keys.len().checked_sub(NETWORK_PREFIX_KEY_COUNT)?;
            Some(rest.get(start..)?.join("/"))
        }
        HostPathForm::LocalAbsolute(path) | HostPathForm::Relative(path) => {
            relative_local_names(&path, root_keys.len(), target_keys.len())
        }
        HostPathForm::Invalid => None,
    }
}

pub(super) fn normalized_key(text: &str) -> String {
    if cfg!(windows) {
        text.replace('/', "\\").to_ascii_lowercase()
    } else {
        text.to_string()
    }
}

fn starts_with_two_separators(text: &str) -> bool {
    let mut chars = text.chars();
    matches!(chars.next(), Some('/' | '\\')) && matches!(chars.next(), Some('/' | '\\'))
}

fn is_valid_network_segment(segment: &str) -> bool {
    !segment.is_empty() && segment != CUR_DIR_SEGMENT && segment != PARENT_DIR_SEGMENT
}

fn is_valid_network_server(server: &str) -> bool {
    is_valid_network_segment(server) && server != QUESTION_SEGMENT
}

fn build_network_path(server: &str, share: &str, rest: &[String]) -> PathBuf {
    #[cfg(windows)]
    let mut path = PathBuf::from(format!("{WINDOWS_UNC_PREFIX}{server}\\{share}"));
    #[cfg(not(windows))]
    let mut path = PathBuf::from(format!("{UNIX_DOUBLE_SLASH_ROOT}{server}/{share}"));
    for part in rest {
        path.push(part);
    }
    path
}

fn normalize_standard_lexical(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                let _ = normalized.pop();
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    normalized
}

#[cfg(not(windows))]
fn classify_unix_path(text: &str) -> HostPathForm {
    if text.starts_with(UNIX_TRIPLE_SLASH_ROOT) {
        return HostPathForm::LocalAbsolute(PathBuf::from(text));
    }
    if starts_with_two_separators(text) {
        return classify_unix_network(text);
    }
    if text.starts_with(UNIX_SEPARATOR) {
        return HostPathForm::LocalAbsolute(PathBuf::from(text));
    }
    HostPathForm::Relative(PathBuf::from(text))
}

#[cfg(not(windows))]
fn classify_unix_network(text: &str) -> HostPathForm {
    let Some((server, share, tail)) = parse_unix_network_prefix(text) else {
        return HostPathForm::Invalid;
    };
    let mut rest = Vec::new();
    for segment in tail.split(UNIX_SEPARATOR) {
        if segment.is_empty() || segment == CUR_DIR_SEGMENT {
            continue;
        }
        if segment == PARENT_DIR_SEGMENT {
            if rest.pop().is_none() {
                return HostPathForm::Invalid;
            }
            continue;
        }
        rest.push(segment.to_string());
    }
    HostPathForm::Network {
        server: server.to_string(),
        share: share.to_string(),
        rest,
    }
}

#[cfg(not(windows))]
fn parse_unix_network_prefix(text: &str) -> Option<(&str, &str, &str)> {
    let rest = text.strip_prefix(UNIX_DOUBLE_SLASH_ROOT)?;
    if rest.starts_with(UNIX_SEPARATOR) {
        return None;
    }
    let (server, after_server) = rest.split_once(UNIX_SEPARATOR)?;
    if !is_valid_network_server(server) {
        return None;
    }
    let (share, tail) = match after_server.split_once(UNIX_SEPARATOR) {
        Some((share, tail)) => (share, tail),
        None => (after_server, ""),
    };
    if !is_valid_network_segment(share) {
        return None;
    }
    Some((server, share, tail))
}

#[cfg(not(windows))]
fn normalize_unix_network_clamped(server: &str, share: &str, tail: &str) -> PathBuf {
    let mut rest = Vec::new();
    for segment in tail.split(UNIX_SEPARATOR) {
        if segment.is_empty() || segment == CUR_DIR_SEGMENT {
            continue;
        }
        if segment == PARENT_DIR_SEGMENT {
            let _ = rest.pop();
            continue;
        }
        rest.push(segment.to_string());
    }
    build_network_path(server, share, &rest)
}

#[cfg(not(windows))]
fn classify_non_utf8_unix_path(path: &Path) -> HostPathForm {
    let bytes = path.as_os_str().as_encoded_bytes();
    if bytes.is_empty() {
        return HostPathForm::Invalid;
    }
    if bytes.starts_with(UNIX_TRIPLE_SLASH_ROOT.as_bytes()) {
        return HostPathForm::LocalAbsolute(path.to_path_buf());
    }
    if matches!(
        (bytes.first(), bytes.get(1)),
        (Some(b'/' | b'\\'), Some(b'/' | b'\\'))
    ) {
        return HostPathForm::Invalid;
    }
    if bytes.starts_with(b"/") {
        HostPathForm::LocalAbsolute(path.to_path_buf())
    } else {
        HostPathForm::Relative(path.to_path_buf())
    }
}

#[cfg(windows)]
fn classify_windows_path(text: &str) -> HostPathForm {
    if starts_with_two_separators(text) {
        return classify_windows_network(text);
    }
    let converted = convert_windows_drive_form(text);
    let candidate = PathBuf::from(converted);
    if candidate.has_root() {
        HostPathForm::LocalAbsolute(candidate)
    } else {
        HostPathForm::Relative(candidate)
    }
}

#[cfg(windows)]
fn classify_windows_network(text: &str) -> HostPathForm {
    let mut components = Path::new(text).components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return HostPathForm::Invalid;
    };
    let Prefix::UNC(server_os, share_os) = prefix.kind() else {
        return HostPathForm::Invalid;
    };
    let (Some(server), Some(share)) = (server_os.to_str(), share_os.to_str()) else {
        return HostPathForm::Invalid;
    };
    if !is_valid_network_server(server) || !is_valid_network_segment(share) {
        return HostPathForm::Invalid;
    }
    let Some(rest) = collect_windows_network_rest(components) else {
        return HostPathForm::Invalid;
    };
    HostPathForm::Network {
        server: server.to_string(),
        share: share.to_string(),
        rest,
    }
}

#[cfg(windows)]
fn collect_windows_network_rest(components: std::path::Components<'_>) -> Option<Vec<String>> {
    let mut rest = Vec::new();
    for component in components {
        match component {
            Component::RootDir | Component::CurDir => {}
            Component::ParentDir => {
                rest.pop()?;
            }
            Component::Normal(part) => {
                rest.push(part.to_str()?.to_string());
            }
            Component::Prefix(_) => return None,
        }
    }
    Some(rest)
}

#[cfg(windows)]
fn strip_windows_verbatim_for_resolved(text: &str) -> Option<String> {
    let rest = text
        .strip_prefix(VERBATIM_PREFIX_BACKSLASH)
        .or_else(|| text.strip_prefix(VERBATIM_PREFIX_SLASH))?;
    let mut chars = rest.chars();
    let first = chars.next()?;
    let second = chars.next()?;
    if first.is_ascii_alphabetic() && second == ':' {
        let tail = chars.as_str();
        if tail.is_empty() || tail.starts_with('\\') || tail.starts_with('/') {
            return Some(rest.to_string());
        }
    }
    let third = chars.next()?;
    let is_unc =
        matches!(first, 'u' | 'U') && matches!(second, 'n' | 'N') && matches!(third, 'c' | 'C');
    if is_unc && let Some(tail) = chars.as_str().strip_prefix(['\\', '/']) {
        return Some(format!("{WINDOWS_UNC_PREFIX}{tail}"));
    }
    None
}

fn component_keys(form: &HostPathForm) -> Option<Vec<String>> {
    match form {
        HostPathForm::Invalid => None,
        HostPathForm::Network {
            server,
            share,
            rest,
        } => {
            let mut keys = Vec::with_capacity(rest.len() + NETWORK_PREFIX_KEY_COUNT);
            keys.push(NETWORK_ROOT_KEY.to_string());
            keys.push(format!("s:{}", normalized_key(server)));
            keys.push(format!("h:{}", normalized_key(share)));
            for part in rest {
                keys.push(format!("n:{}", normalized_key(part)));
            }
            Some(keys)
        }
        HostPathForm::LocalAbsolute(path) | HostPathForm::Relative(path) => {
            let keys = local_component_keys(path);
            if keys.is_empty() { None } else { Some(keys) }
        }
    }
}

fn local_component_keys(path: &Path) -> Vec<String> {
    let mut keys = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => keys.push(format!(
                "p:{}",
                normalized_key(prefix.as_os_str().to_string_lossy().as_ref())
            )),
            Component::RootDir => keys.push(ROOT_COMPONENT_KEY.to_string()),
            Component::Normal(name) => keys.push(format!(
                "n:{}",
                normalized_key(name.to_string_lossy().as_ref())
            )),
            Component::ParentDir => keys.push(PARENT_COMPONENT_KEY.to_string()),
            Component::CurDir => {}
        }
    }
    keys
}

fn relative_local_names(path: &Path, root_len: usize, target_len: usize) -> Option<String> {
    let mut names = Vec::new();
    let mut seen = 0_usize;
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(name) => {
                if seen >= root_len {
                    names.push(name.to_string_lossy().into_owned());
                }
                seen += 1;
            }
            Component::ParentDir => {
                if seen >= root_len {
                    return None;
                }
                seen += 1;
            }
            Component::Prefix(_) | Component::RootDir => {
                seen += 1;
            }
        }
    }
    if seen != target_len {
        return None;
    }
    Some(names.join("/"))
}
