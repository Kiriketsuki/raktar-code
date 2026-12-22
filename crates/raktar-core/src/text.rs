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
