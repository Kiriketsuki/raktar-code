//! Activation token length and printable ASCII validation.

const MIN_TOKEN_LEN: usize = 1;
const MAX_TOKEN_LEN: usize = 256;
const MIN_PRINTABLE_NON_SPACE: u8 = b'!';
const MAX_PRINTABLE_NON_SPACE: u8 = b'~';

/// Accept only 1 to 256 printable non-space ASCII bytes.
/// This excludes NUL so wayland-scanner CString conversion never panics.
pub(crate) fn is_valid_token(token: &str) -> bool {
    let bytes = token.as_bytes();
    (MIN_TOKEN_LEN..=MAX_TOKEN_LEN).contains(&bytes.len())
        && bytes
            .iter()
            .all(|byte| (MIN_PRINTABLE_NON_SPACE..=MAX_PRINTABLE_NON_SPACE).contains(byte))
}

#[cfg(test)]
mod tests {
    use super::{MAX_TOKEN_LEN, is_valid_token};

    #[test]
    fn token_rule_accepts_bounds_and_rejects_bad_bytes() {
        assert!(!is_valid_token(""));
        assert!(is_valid_token("a"));
        assert!(is_valid_token(&"x".repeat(MAX_TOKEN_LEN)));
        assert!(!is_valid_token(&"x".repeat(MAX_TOKEN_LEN + 1)));
        assert!(!is_valid_token("abc\0def"));
        assert!(!is_valid_token("abc def"));
        assert!(!is_valid_token("abc\ndef"));
        assert!(!is_valid_token("abc\rdef"));
        assert!(!is_valid_token("abc\tdef"));
        assert!(!is_valid_token("abc\x7fdef"));
        assert!(!is_valid_token("abcé"));
        assert!(!is_valid_token("abc中"));
    }
}
