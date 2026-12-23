//! Pure path rules of spec 07 B2, B5, B6, B8, B43, B44, B47 and E1 to E4.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathPlatform {
    Windows,
    Other,
}

impl PathPlatform {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Other
        }
    }
}

pub const HOME_MARKER: &str = "~";
const HOME_MARKER_PREFIXES: [&str; 2] = ["~/", "~\\"];
const RELATIVE_PREFIXES: [&str; 4] = ["./", "../", ".\\", "..\\"];

pub fn trim_path(text: &str) -> &str {
    text.trim()
}

pub fn is_home_marker_path(text: &str) -> bool {
    text == HOME_MARKER
        || HOME_MARKER_PREFIXES
            .iter()
            .any(|prefix| text.starts_with(prefix))
}

pub fn is_windows_style_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    let drive = bytes.len() >= 2
        && bytes
            .first()
            .copied()
            .is_some_and(|byte| byte.is_ascii_alphabetic())
        && bytes.get(1).copied() == Some(b':')
        && (bytes.len() == 2
            || bytes
                .get(2)
                .copied()
                .is_some_and(|byte| byte == b'\\' || byte == b'/'));
    drive || text.starts_with("\\\\") || text.starts_with("//")
}

pub fn is_relative_path(text: &str) -> bool {
    let text = trim_path(text);
    text == "."
        || text == ".."
        || RELATIVE_PREFIXES
            .iter()
            .any(|prefix| text.starts_with(prefix))
}

pub fn is_path(text: &str, platform: PathPlatform) -> bool {
    let text = trim_path(text);
    if text.is_empty() {
        return false;
    }
    if platform != PathPlatform::Windows && is_windows_style_path(text) {
        return false;
    }
    is_home_marker_path(text)
        || text.starts_with('/')
        || RELATIVE_PREFIXES
            .iter()
            .any(|prefix| text.starts_with(prefix))
        || (platform == PathPlatform::Windows && is_windows_style_path(text))
}

pub fn folder_part(text: &str, platform: PathPlatform) -> &str {
    let text = trim_path(text);
    let Some((index, ch)) = text
        .char_indices()
        .rev()
        .find(|(_, ch)| is_separator(*ch, platform))
    else {
        return text;
    };
    text.get(..index + ch.len_utf8()).unwrap_or(text)
}

pub fn project_title(text: &str, platform: PathPlatform) -> String {
    let text = trim_path(text);
    let trimmed = text.trim_end_matches(|ch| is_separator(ch, platform));
    if trimmed.is_empty() || is_drive_only(trimmed) {
        return text.to_string();
    }
    trimmed
        .rsplit(|ch| is_separator(ch, platform))
        .next()
        .unwrap_or(trimmed)
        .to_string()
}

pub fn project_title_for_path(
    text: &str,
    platform: PathPlatform,
    home_folder: Option<&str>,
    open_project_root: Option<&str>,
) -> String {
    let raw = trim_path(text);
    let resolved = target_for_probe(raw, platform, home_folder, open_project_root)
        .unwrap_or_else(|| raw.to_string());
    project_title(&resolved, platform)
}

pub fn last_name_ends_with_whitespace(text: &str, platform: PathPlatform) -> bool {
    let trimmed = text.trim_end_matches(|ch| is_separator(ch, platform));
    let name = match trimmed
        .char_indices()
        .rev()
        .find(|(_, ch)| is_separator(*ch, platform))
    {
        Some((index, ch)) => trimmed.get(index + ch.len_utf8()..).unwrap_or(trimmed),
        None => trimmed,
    };
    name.chars().last().is_some_and(char::is_whitespace)
}

pub fn submit_folder(
    text: &str,
    platform: PathPlatform,
    open_project_root: Option<&str>,
) -> Option<String> {
    let trimmed = trim_path(text);
    if trimmed.is_empty() {
        return None;
    }
    if is_relative_path(trimmed) {
        let root = open_project_root?;
        let joined = join_text(root, trimmed, platform);
        return Some(lexical_normalize(&joined, platform));
    }
    Some(trimmed.to_string())
}

pub fn target_for_probe(
    text: &str,
    platform: PathPlatform,
    home_folder: Option<&str>,
    open_project_root: Option<&str>,
) -> Option<String> {
    let trimmed = trim_path(text);
    if trimmed.is_empty() {
        return None;
    }
    let absolute = if is_relative_path(trimmed) {
        join_text(open_project_root?, trimmed, platform)
    } else if is_home_marker_path(trimmed) {
        expand_home(trimmed, home_folder?, platform)?
    } else {
        trimmed.to_string()
    };
    Some(lexical_normalize(&absolute, platform))
}

pub fn normalize_for_compare(
    text: &str,
    platform: PathPlatform,
    home_folder: Option<&str>,
    open_project_root: Option<&str>,
) -> Option<String> {
    let normalized = target_for_probe(text, platform, home_folder, open_project_root)?;
    if platform == PathPlatform::Windows {
        Some(normalized.to_lowercase())
    } else {
        Some(normalized)
    }
}

fn is_separator(ch: char, platform: PathPlatform) -> bool {
    ch == '/' || (platform == PathPlatform::Windows && ch == '\\')
}

fn is_drive_only(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 2
        && bytes
            .first()
            .copied()
            .is_some_and(|byte| byte.is_ascii_alphabetic())
        && bytes.get(1).copied() == Some(b':')
}

fn join_text(root: &str, rest: &str, platform: PathPlatform) -> String {
    let separator = if platform == PathPlatform::Windows {
        '\\'
    } else {
        '/'
    };
    let root_trimmed = root.trim_end_matches(|ch| is_separator(ch, platform));
    let rest_trimmed = rest.trim_start_matches(|ch| is_separator(ch, platform));
    if root_trimmed.is_empty() {
        format!("{separator}{rest_trimmed}")
    } else {
        format!("{root_trimmed}{separator}{rest_trimmed}")
    }
}

fn expand_home(text: &str, home: &str, platform: PathPlatform) -> Option<String> {
    if text == HOME_MARKER {
        return Some(home.to_string());
    }
    for prefix in HOME_MARKER_PREFIXES {
        if let Some(rest) = text.strip_prefix(prefix) {
            if rest.is_empty() {
                return Some(home.to_string());
            }
            return Some(join_text(home, rest, platform));
        }
    }
    None
}

fn lexical_normalize(text: &str, platform: PathPlatform) -> String {
    let separator = if platform == PathPlatform::Windows {
        '\\'
    } else {
        '/'
    };
    let canonical = if platform == PathPlatform::Windows {
        text.replace('/', "\\")
    } else {
        text.to_string()
    };
    let (prefix, remainder) = split_prefix(&canonical, platform);
    let root_locked = !prefix.is_empty();
    let mut parts: Vec<&str> = Vec::new();
    for part in remainder.split(separator) {
        match part {
            "" | "." => {}
            ".." => {
                if let Some(last) = parts.last() {
                    if *last != ".." {
                        parts.pop();
                    } else if !root_locked {
                        parts.push("..");
                    }
                } else if !root_locked {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    let joined = parts.join(&separator.to_string());
    if joined.is_empty() {
        return prefix;
    }
    if prefix.is_empty() {
        return joined;
    }
    if prefix.ends_with(separator) {
        format!("{prefix}{joined}")
    } else {
        format!("{prefix}{separator}{joined}")
    }
}

fn split_prefix(text: &str, platform: PathPlatform) -> (String, &str) {
    match platform {
        PathPlatform::Windows => split_windows_prefix(text),
        PathPlatform::Other => split_other_prefix(text),
    }
}

fn split_windows_prefix(text: &str) -> (String, &str) {
    let bytes = text.as_bytes();
    if let Some(rest) = text.strip_prefix("\\\\") {
        let mut parts = rest.splitn(3, '\\');
        let server = parts.next().unwrap_or("");
        let Some(share) = parts.next().filter(|share| !share.is_empty()) else {
            return ("\\\\".to_string(), rest);
        };
        let remainder = parts.next().unwrap_or("");
        let start = text.len() - remainder.len();
        return (
            format!("\\\\{server}\\{share}"),
            text.get(start..).unwrap_or(""),
        );
    }
    if bytes.len() >= 2
        && bytes
            .first()
            .copied()
            .is_some_and(|byte| byte.is_ascii_alphabetic())
        && bytes.get(1).copied() == Some(b':')
    {
        if bytes.get(2).copied() == Some(b'\\') {
            return (
                text.get(..3).unwrap_or(text).to_string(),
                text.get(3..).unwrap_or(""),
            );
        }
        return (
            text.get(..2).unwrap_or(text).to_string(),
            text.get(2..).unwrap_or(""),
        );
    }
    if let Some(rest) = text.strip_prefix('\\') {
        return ("\\".to_string(), rest);
    }
    (String::new(), text)
}

fn split_other_prefix(text: &str) -> (String, &str) {
    if text.starts_with('/') {
        ("/".to_string(), text.trim_start_matches('/'))
    } else {
        (String::new(), text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PathPlatform::{Other, Windows};

    #[test]
    fn b43_e1_is_path_table_for_both_platforms() {
        let cases = [
            ("", false, false),
            ("   ", false, false),
            ("~", true, true),
            ("~/work", true, true),
            ("~\\work", true, true),
            ("/work", true, true),
            ("./work", true, true),
            ("../work", true, true),
            (".\\work", true, true),
            ("..\\work", true, true),
            ("  ~/work  ", true, true),
            ("C:\\work", true, false),
            ("C:/work", true, false),
            ("C:", true, false),
            ("\\\\server\\share", true, false),
            ("//server/share", true, false),
            ("work", false, false),
            ("~user/work", false, false),
            (".", false, false),
            ("..", false, false),
            ("\\work", false, false),
        ];
        for (text, windows, other) in cases {
            assert_eq!(is_path(text, Windows), windows, "windows {text:?}");
            assert_eq!(is_path(text, Other), other, "other {text:?}");
        }
    }

    #[test]
    fn b47_b5_e3_explicit_relative_path_table_ignores_platform() {
        for text in [
            ".", "..", "./", "../", "./a", "../a", ".\\", "..\\", ".\\a", "..\\a",
        ] {
            assert!(is_relative_path(text), "{text:?}");
        }
        for text in ["", "~", "a", "./a/..", "a/./b"] {
            assert!(!is_relative_path(text), "{text:?}");
        }
    }

    #[test]
    fn b6_e2_windows_style_path_table_for_both_platforms() {
        for text in ["C:\\a", "C:/a", "C:", "c:\\a", "\\\\server\\share"] {
            assert!(is_windows_style_path(text), "{text:?}");
        }
        for text in ["/a", "~/a", "a", "C:a", "1:\\a"] {
            assert!(!is_windows_style_path(text), "{text:?}");
        }
    }

    #[test]
    fn b44_folder_part_table_for_both_platforms() {
        let cases = [
            ("~/work/project", "~/work/", "~/work/"),
            ("/home/person/work", "/home/person/", "/home/person/"),
            ("C:\\work\\project", "C:\\work\\", "C:\\work\\project"),
            ("C:/work/project", "C:/work/", "C:/work/"),
            ("~/work/", "~/work/", "~/work/"),
            ("~", "~", "~"),
            ("/", "/", "/"),
            ("C:\\", "C:\\", "C:\\"),
        ];
        for (text, windows, other) in cases {
            assert_eq!(folder_part(text, Windows), windows, "windows {text:?}");
            assert_eq!(folder_part(text, Other), other, "other {text:?}");
        }
    }

    #[test]
    fn e4_last_name_ends_with_whitespace_table_for_both_platforms() {
        let cases = [
            ("/home/name ", true, true),
            ("/home/name\\ ", true, true),
            ("C:\\work\\name ", true, true),
            ("/home/name/", false, false),
            ("/home/name", false, false),
            ("name\\ ", true, true),
        ];
        for (text, windows, other) in cases {
            assert_eq!(
                last_name_ends_with_whitespace(text, Windows),
                windows,
                "windows {text:?}"
            );
            assert_eq!(
                last_name_ends_with_whitespace(text, Other),
                other,
                "other {text:?}"
            );
        }
    }

    #[test]
    fn b2_title_from_last_folder_name_share_name_or_path() {
        assert_eq!(project_title("~/work/harbor", Other), "harbor");
        assert_eq!(project_title("/home/person/harbor/", Other), "harbor");
        assert_eq!(project_title("/", Other), "/");
        assert_eq!(project_title("~", Other), "~");
        assert_eq!(project_title("C:\\", Windows), "C:\\");
        assert_eq!(project_title("C:\\work\\Harbor\\", Windows), "Harbor");
        assert_eq!(project_title("\\\\server\\share", Windows), "share");
        assert_eq!(project_title("\\\\server\\share\\", Windows), "share");
        assert_eq!(
            project_title("\\\\server\\share\\harbor", Windows),
            "harbor"
        );
    }

    #[test]
    fn b2_a4_title_uses_the_resolved_folder_for_home_dot_and_dotdot() {
        assert_eq!(
            project_title_for_path("~", Windows, Some("C:\\home\\person"), None),
            "person"
        );
        assert_eq!(
            project_title_for_path(".", Other, Some("/home/person"), Some("/work/harbor")),
            "harbor"
        );
        assert_eq!(
            project_title_for_path("..", Other, Some("/home/person"), Some("/work/harbor")),
            "work"
        );
        assert_eq!(
            project_title_for_path("C:\\", Windows, Some("C:\\home\\person"), None),
            "C:\\"
        );
    }

    #[test]
    fn b5_b8_paths_resolve_against_project_root_and_compare_by_platform() {
        assert_eq!(
            submit_folder("./child/../other", Other, Some("/root/project")),
            Some("/root/project/other".to_string())
        );
        assert_eq!(
            target_for_probe("~/work", Other, Some("/home/me"), None),
            Some("/home/me/work".to_string())
        );
        assert_eq!(target_for_probe("./child", Other, None, None), None);
        assert_eq!(
            normalize_for_compare("c:/Work/Project/", Windows, None, None),
            normalize_for_compare("C:\\work\\project", Windows, None, None)
        );
        assert_ne!(
            normalize_for_compare("/work/Project", Other, None, None),
            normalize_for_compare("/work/project", Other, None, None)
        );
    }
}
