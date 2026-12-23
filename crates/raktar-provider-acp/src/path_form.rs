//! Pure path form rules for changed and guard paths.
//!
//! Rules: spec 05 B191.

use std::path::Path;

/// Spec 05 B191: path forms that make the paths of a tool call unknown.
pub fn path_form_unknown(raw: &str) -> bool {
    if raw.trim().is_empty() || raw.contains('\0') {
        return true;
    }
    if cfg!(windows) && (has_alternate_colon(raw) || has_windows_trailing_dot_or_space(raw)) {
        return true;
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return false;
    }
    path.has_root()
        || raw.starts_with('~')
        || has_drive_letter(raw)
        || has_address_scheme(raw)
        || (!cfg!(windows) && raw.contains('\\'))
}

fn has_drive_letter(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let Some(&first) = bytes.first() else {
        return false;
    };
    first.is_ascii_alphabetic() && bytes.get(1) == Some(&b':')
}

fn has_alternate_colon(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive_colon = if bytes.len() >= 2
        && bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes.get(1) == Some(&b':')
    {
        Some(1)
    } else if bytes.len() >= 6
        && (bytes.starts_with(b"\\\\?\\") || bytes.starts_with(b"\\\\.\\"))
        && bytes.get(4).is_some_and(u8::is_ascii_alphabetic)
        && bytes.get(5) == Some(&b':')
    {
        Some(5)
    } else {
        None
    };
    bytes
        .iter()
        .enumerate()
        .any(|(index, &byte)| byte == b':' && Some(index) != drive_colon)
}

fn has_windows_trailing_dot_or_space(path: &str) -> bool {
    path.split(['/', '\\'])
        .any(|part| part != "." && part != ".." && (part.ends_with('.') || part.ends_with(' ')))
}

fn has_address_scheme(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let Some(&first) = bytes.first() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    for &byte in bytes.iter().skip(1) {
        if byte == b':' {
            return true;
        }
        if !(byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')) {
            return false;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b191_blank_nul_and_tilde_forms_are_unknown() {
        assert!(path_form_unknown(""));
        assert!(path_form_unknown("   "));
        assert!(path_form_unknown("file\0.txt"));
        assert!(path_form_unknown("~/x"));
    }

    #[test]
    fn b191_address_and_drive_without_root_are_unknown() {
        assert!(path_form_unknown("https://example.com/file.txt"));
        assert!(path_form_unknown("C:relative.txt"));
    }

    #[test]
    fn b191_backslash_colon_and_trim_follow_the_system() {
        if cfg!(windows) {
            assert!(!path_form_unknown("sub\\file.txt"));
            assert!(path_form_unknown("file.txt:hidden"));
            assert!(path_form_unknown("out.\\x"));
        } else {
            assert!(path_form_unknown("sub\\file.txt"));
            assert!(!path_form_unknown("/tmp/file.txt:hidden"));
            assert!(!path_form_unknown("out./x"));
        }
        assert!(!path_form_unknown("./x"));
    }

    #[test]
    // Spec 05 B191: a root without a drive letter is not an unknown form.
    fn b191_root_without_a_drive_is_not_unknown() {
        assert!(!path_form_unknown("/tmp/inside.txt"));
    }
}
