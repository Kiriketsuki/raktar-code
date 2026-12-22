//! Input limit bounds and UTF-16 text helpers of spec 05 B152, B153 and B155.

/// Maximum session configuration options from one agent reply.
pub const MAX_CONFIG_OPTIONS: usize = 16;
/// Maximum UTF-16 code units of a configuration option or choice id.
pub const MAX_OPTION_ID_CODE_UNITS: usize = 256;
/// Maximum UTF-16 code units of a configuration option or choice label.
pub const MAX_CONFIG_LABEL_CODE_UNITS: usize = 256;
/// Maximum UTF-16 code units of a configuration option or choice description.
pub const MAX_CONFIG_DESCRIPTION_CODE_UNITS: usize = 1_024;
/// Maximum choices of a mode or a configuration option.
pub const MAX_CHOICES: usize = 64;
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
/// Maximum UTF-16 code units of a tool output tail.
pub const MAX_TOOL_OUTPUT_TAIL_CODE_UNITS: usize = 8_000;
/// UTF-16 code units of the marker before a cut tool output tail.
pub const TOOL_OUTPUT_TAIL_MARKER_CODE_UNITS: usize = 28;
/// Marker before a cut tool output tail. Its length is 28 code units.
pub const TOOL_OUTPUT_TAIL_MARKER: &str = "[... earlier output cut ...]";
/// Maximum bytes of an agent line parsed before the initialize reply.
pub const MAX_INITIALIZE_REPLY_BYTES: usize = 64 * 1024;

/// Trim the ECMAScript white space and line terminator set at both ends.
pub(crate) fn trim_white_space(text: &str) -> &str {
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
pub(crate) fn utf16_length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Cut the text at a limit in UTF-16 code units.
/// A cut inside a character of two code units drops the whole character (B155).
pub(crate) fn cut_utf16(text: &str, limit: usize) -> &str {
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

/// Keep the tail of the text within a limit in UTF-16 code units.
/// A cut inside a character of two code units drops the whole character (B155).
pub(crate) fn tail_utf16(text: &str, limit: usize) -> &str {
    let mut units = 0usize;
    for (index, character) in text.char_indices().rev() {
        let next = units.saturating_add(character.len_utf16());
        if next > limit {
            let start = index.saturating_add(character.len_utf8());
            return text.get(start..).unwrap_or("");
        }
        units = next;
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{
        TOOL_OUTPUT_TAIL_MARKER, TOOL_OUTPUT_TAIL_MARKER_CODE_UNITS, cut_utf16, tail_utf16,
        trim_white_space, utf16_length,
    };

    #[test]
    fn b155_cut_drops_whole_edge_character() {
        let pair = "😀";
        assert_eq!(cut_utf16(&format!("a{pair}"), 2), "a");
        assert_eq!(cut_utf16(&format!("a{pair}"), 1), "a");
        assert_eq!(cut_utf16(&format!("a{pair}"), 3), format!("a{pair}"));
    }

    #[test]
    fn b155_tail_drops_whole_edge_character() {
        let pair = "😀";
        assert_eq!(tail_utf16(&format!("{pair}a"), 2), "a");
        assert_eq!(tail_utf16(&format!("{pair}a"), 1), "a");
        assert_eq!(tail_utf16(&format!("{pair}a"), 3), format!("{pair}a"));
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

    #[test]
    fn b153_marker_is_28_code_units() {
        assert_eq!(
            utf16_length(TOOL_OUTPUT_TAIL_MARKER),
            TOOL_OUTPUT_TAIL_MARKER_CODE_UNITS
        );
    }
}
