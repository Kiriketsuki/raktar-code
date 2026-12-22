/// Maximum length of a client supplied id in UTF-16 code units after the trim.
/// Spec 02 B189.
pub const ID_MAX_LENGTH: usize = 256;

/// Trim the ECMAScript white space and line terminator set at both ends.
pub fn trim_white_space(text: &str) -> &str {
    text.trim_matches(|character| {
        matches!(
            character,
            '\u{0009}'
                | '\u{000A}'
                | '\u{000B}'
                | '\u{000C}'
                | '\u{000D}'
                | '\u{0020}'
                | '\u{00A0}'
                | '\u{1680}'
                | '\u{2000}'
                ..='\u{200A}'
                    | '\u{2028}'
                    | '\u{2029}'
                    | '\u{202F}'
                    | '\u{205F}'
                    | '\u{3000}'
                    | '\u{FEFF}'
        )
    })
}

/// Count the UTF-16 code units of the text.
pub fn utf16_length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Check one client supplied id against the limit after the trim.
/// Spec 02 B189 and the spec 07 input table.
pub fn id_within_limit(id: &str) -> bool {
    let trimmed = trim_white_space(id);
    let units = utf16_length(trimmed);
    (1..=ID_MAX_LENGTH).contains(&units)
}

/// Cut the text at a limit in UTF-16 code units.
/// A cut inside a character of two code units drops the whole character.
pub fn cut_utf16(text: &str, limit: usize) -> &str {
    let mut units = 0usize;
    for (index, character) in text.char_indices() {
        let next = units.saturating_add(character.len_utf16());
        if next > limit {
            return text.get(..index).unwrap_or_default();
        }
        units = next;
    }
    text
}
