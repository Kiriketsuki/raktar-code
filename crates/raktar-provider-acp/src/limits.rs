//! Input limit bounds and UTF-16 text helpers of spec 05 B152, B153 and B155.

/// Maximum UTF-16 code units of an agent message chunk.
pub const MAX_MESSAGE_CHUNK_CODE_UNITS: usize = 65_536;
/// Maximum UTF-16 code units of the text of a resource content block.
pub const MAX_RESOURCE_TEXT_CODE_UNITS: usize = 65_536;
/// Maximum UTF-16 code units of a content block title or name.
pub const MAX_TITLE_OR_NAME_CODE_UNITS: usize = 512;
/// Maximum UTF-16 code units of a resource link description.
pub const MAX_LINK_DESCRIPTION_CODE_UNITS: usize = 2_048;
/// Maximum UTF-16 code units of an address in a content block.
pub const MAX_ADDRESS_CODE_UNITS: usize = 4_096;
/// Maximum UTF-16 code units of a media type in a content block.
pub const MAX_MEDIA_TYPE_CODE_UNITS: usize = 256;
/// Maximum UTF-16 code units of an unknown content block kind.
pub const MAX_UNKNOWN_KIND_CODE_UNITS: usize = 128;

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

/// Cut the text at a limit in UTF-16 code units.
/// A cut inside a character of two code units drops the whole character (B155).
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

#[cfg(test)]
mod tests {
    use super::{cut_utf16, trim_white_space, utf16_length};

    #[test]
    fn b155_cut_drops_whole_edge_character() {
        let pair = "😀";
        assert_eq!(cut_utf16(&format!("a{pair}"), 2), "a");
        assert_eq!(cut_utf16(&format!("a{pair}"), 1), "a");
        assert_eq!(cut_utf16(&format!("a{pair}"), 3), format!("a{pair}"));
    }

    #[test]
    fn b152_length_counts_utf16_code_units() {
        assert_eq!(utf16_length("😀"), 2);
        assert_eq!(utf16_length("Desk"), 4);
    }

    #[test]
    fn b152_trim_uses_the_shared_white_space_set() {
        assert_eq!(trim_white_space("\u{00A0} Desk \u{FEFF}"), "Desk");
    }
}
