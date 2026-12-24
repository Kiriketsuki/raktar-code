//! Control pictures for command text of spec 11 B66.

const ASCII_CONTROL_FIRST: u32 = 0x0000;
const ASCII_CONTROL_LAST: u32 = 0x001F;
const CONTROL_PICTURE_FIRST: u32 = 0x2400;
const DELETE_CODE: u32 = 0x007F;
pub const DELETE_PICTURE: char = '\u{2421}';

/// Replace each ASCII control character with its Unicode control picture.
pub fn control_pictures(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for ch in text.chars() {
        shown.push(control_picture_of(ch).unwrap_or(ch));
    }
    shown
}

fn control_picture_of(ch: char) -> Option<char> {
    if matches!(ch, '\t' | '\n' | '\r') {
        return None;
    }
    let code = u32::from(ch);
    if (ASCII_CONTROL_FIRST..=ASCII_CONTROL_LAST).contains(&code) {
        return char::from_u32(CONTROL_PICTURE_FIRST + (code - ASCII_CONTROL_FIRST));
    }
    if code == DELETE_CODE {
        return Some(DELETE_PICTURE);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b66_every_ascii_control_has_its_control_picture() {
        for code in ASCII_CONTROL_FIRST..=ASCII_CONTROL_LAST {
            let ch = char::from_u32(code).expect("control char");
            let expected = match code {
                0x09 | 0x0A | 0x0D => ch,
                _ => char::from_u32(CONTROL_PICTURE_FIRST + (code - ASCII_CONTROL_FIRST))
                    .expect("picture"),
            };
            assert_eq!(control_pictures(&ch.to_string()), expected.to_string());
        }
    }

    #[test]
    fn b66_del_has_its_picture_and_other_chars_stay() {
        assert_eq!(control_pictures("\u{007F}"), DELETE_PICTURE.to_string());
        assert_eq!(
            control_pictures("cargo\u{0000}test\tok\r\n"),
            "cargo\u{2400}test\tok\r\n"
        );
        assert_eq!(control_pictures("plain 12 é"), "plain 12 é");
    }
}
