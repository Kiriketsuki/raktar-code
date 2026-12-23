//! Letter tile of spec 07 B34 to B40.

use crate::texts::LETTER_TILE_FALLBACK;
use crate::theme::LETTER_TILE_COLOR_COUNT;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

// Mark ranges cover the diacritics and joining signs that the spec tests.
// Other scripts join letters according to the cut rule of B36.
const COMBINING_RANGES: &[(char, char)] = &[
    ('\u{0300}', '\u{036F}'),
    ('\u{0483}', '\u{0489}'),
    ('\u{0591}', '\u{05BD}'),
    ('\u{05BF}', '\u{05BF}'),
    ('\u{05C1}', '\u{05C2}'),
    ('\u{05C4}', '\u{05C5}'),
    ('\u{05C7}', '\u{05C7}'),
    ('\u{0610}', '\u{061A}'),
    ('\u{064B}', '\u{065F}'),
    ('\u{0670}', '\u{0670}'),
    ('\u{06D6}', '\u{06DC}'),
    ('\u{06DF}', '\u{06E4}'),
    ('\u{06E7}', '\u{06E8}'),
    ('\u{06EA}', '\u{06ED}'),
    ('\u{0711}', '\u{0711}'),
    ('\u{0730}', '\u{074A}'),
    ('\u{07A6}', '\u{07B0}'),
    ('\u{07EB}', '\u{07F3}'),
    ('\u{0816}', '\u{082D}'),
    ('\u{0859}', '\u{085B}'),
    ('\u{08D3}', '\u{0903}'),
    ('\u{093A}', '\u{094F}'),
    ('\u{0951}', '\u{0957}'),
    ('\u{0962}', '\u{0963}'),
    ('\u{0981}', '\u{0983}'),
    ('\u{09BC}', '\u{09BC}'),
    ('\u{09BE}', '\u{09CD}'),
    ('\u{09D7}', '\u{09D7}'),
    ('\u{09E2}', '\u{09E3}'),
    ('\u{0A01}', '\u{0A03}'),
    ('\u{0A3C}', '\u{0A3C}'),
    ('\u{0A3E}', '\u{0A4D}'),
    ('\u{0A51}', '\u{0A51}'),
    ('\u{0A70}', '\u{0A71}'),
    ('\u{0A75}', '\u{0A75}'),
    ('\u{0A81}', '\u{0A83}'),
    ('\u{0ABC}', '\u{0ABC}'),
    ('\u{0ABE}', '\u{0ACD}'),
    ('\u{0AE2}', '\u{0AE3}'),
    ('\u{0AFA}', '\u{0AFF}'),
    ('\u{0B01}', '\u{0B03}'),
    ('\u{0B3C}', '\u{0B3C}'),
    ('\u{0B3E}', '\u{0B4D}'),
    ('\u{0B55}', '\u{0B57}'),
    ('\u{0B62}', '\u{0B63}'),
    ('\u{0B82}', '\u{0B82}'),
    ('\u{0BBE}', '\u{0BCD}'),
    ('\u{0BD7}', '\u{0BD7}'),
    ('\u{0C00}', '\u{0C04}'),
    ('\u{0C3C}', '\u{0C3C}'),
    ('\u{0C3E}', '\u{0C4D}'),
    ('\u{0C55}', '\u{0C56}'),
    ('\u{0C62}', '\u{0C63}'),
    ('\u{0C81}', '\u{0C83}'),
    ('\u{0CBC}', '\u{0CBC}'),
    ('\u{0CBE}', '\u{0CCD}'),
    ('\u{0CD5}', '\u{0CD6}'),
    ('\u{0CE2}', '\u{0CE3}'),
    ('\u{0D00}', '\u{0D03}'),
    ('\u{0D3B}', '\u{0D3C}'),
    ('\u{0D3E}', '\u{0D4D}'),
    ('\u{0D57}', '\u{0D57}'),
    ('\u{0D62}', '\u{0D63}'),
    ('\u{0D81}', '\u{0D83}'),
    ('\u{0DCA}', '\u{0DCA}'),
    ('\u{0DCF}', '\u{0DD4}'),
    ('\u{0DD6}', '\u{0DD6}'),
    ('\u{0DD8}', '\u{0DDF}'),
    ('\u{0E31}', '\u{0E31}'),
    ('\u{0E34}', '\u{0E3A}'),
    ('\u{0E47}', '\u{0E4E}'),
    ('\u{0EB1}', '\u{0EB1}'),
    ('\u{0EB4}', '\u{0EBC}'),
    ('\u{0EC8}', '\u{0ECD}'),
    ('\u{0F18}', '\u{0F19}'),
    ('\u{0F35}', '\u{0F35}'),
    ('\u{0F37}', '\u{0F37}'),
    ('\u{0F39}', '\u{0F39}'),
    ('\u{0F3E}', '\u{0F3F}'),
    ('\u{0F71}', '\u{0F84}'),
    ('\u{0F86}', '\u{0F87}'),
    ('\u{102B}', '\u{103E}'),
    ('\u{1056}', '\u{1059}'),
    ('\u{105E}', '\u{1060}'),
    ('\u{1062}', '\u{1064}'),
    ('\u{1067}', '\u{106D}'),
    ('\u{1071}', '\u{1074}'),
    ('\u{1082}', '\u{108D}'),
    ('\u{108F}', '\u{108F}'),
    ('\u{109A}', '\u{109D}'),
    ('\u{135D}', '\u{135F}'),
    ('\u{17B4}', '\u{17D3}'),
    ('\u{17DD}', '\u{17DD}'),
    ('\u{180B}', '\u{180D}'),
    ('\u{1AB0}', '\u{1AFF}'),
    ('\u{1DC0}', '\u{1DFF}'),
    ('\u{20D0}', '\u{20F0}'),
    ('\u{FE00}', '\u{FE0F}'),
    ('\u{FE20}', '\u{FE2F}'),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LetterTile {
    pub signs: String,
    pub color_index: usize,
}

pub fn letter_tile(title: &str) -> LetterTile {
    let trimmed = title.trim();
    let words = title_words(trimmed);
    LetterTile {
        signs: tile_signs(&words),
        color_index: color_index(trimmed),
    }
}

fn title_words(title: &str) -> Vec<Vec<String>> {
    let mut words: Vec<Vec<String>> = Vec::new();
    let mut word: Vec<String> = Vec::new();
    let mut sign = String::new();
    let mut join_next = false;
    for character in title.chars() {
        if is_combining_mark(character) || is_joiner(character) {
            if !sign.is_empty() {
                sign.push(character);
                join_next = is_joiner(character);
            }
            continue;
        }
        if join_next && character.is_alphanumeric() {
            sign.push(character);
            join_next = false;
            continue;
        }
        if character.is_alphanumeric() {
            flush_sign(&mut sign, &mut word);
            sign.push(character);
            join_next = false;
            continue;
        }
        flush_sign(&mut sign, &mut word);
        flush_word(&mut word, &mut words);
        join_next = false;
    }
    flush_sign(&mut sign, &mut word);
    flush_word(&mut word, &mut words);
    words
}

fn flush_sign(sign: &mut String, word: &mut Vec<String>) {
    if !sign.is_empty() {
        word.push(std::mem::take(sign));
    }
}

fn flush_word(word: &mut Vec<String>, words: &mut Vec<Vec<String>>) {
    if !word.is_empty() {
        words.push(std::mem::take(word));
    }
}

fn tile_signs(words: &[Vec<String>]) -> String {
    let Some(first_word) = words.first() else {
        return LETTER_TILE_FALLBACK.to_string();
    };
    let Some(first_sign) = first_word.first() else {
        return LETTER_TILE_FALLBACK.to_string();
    };
    if first_sign.chars().next().is_some_and(is_cjk) {
        return first_sign.to_uppercase();
    }
    let single_joined = words.len() == 1 && first_word.len() == 1 && has_joiner(first_sign);
    if single_joined {
        return first_sign.to_uppercase();
    }
    let digit = first_word
        .iter()
        .skip(1)
        .find(|sign| sign.chars().next().is_some_and(|c| c.is_ascii_digit()));
    let second = match digit {
        Some(sign) => sign.clone(),
        None if words.len() > 1 => words
            .last()
            .and_then(|last| last.first())
            .cloned()
            .unwrap_or_else(|| first_sign.clone()),
        None => first_word
            .last()
            .cloned()
            .unwrap_or_else(|| first_sign.clone()),
    };
    let mut signs = first_sign.to_uppercase();
    signs.push_str(&second.to_uppercase());
    signs
}

fn is_combining_mark(character: char) -> bool {
    COMBINING_RANGES
        .iter()
        .any(|(start, end)| (*start..=*end).contains(&character))
}

fn is_joiner(character: char) -> bool {
    matches!(
        character,
        '\u{094D}'
            | '\u{09CD}'
            | '\u{0A4D}'
            | '\u{0ACD}'
            | '\u{0B4D}'
            | '\u{0BCD}'
            | '\u{0C4D}'
            | '\u{0CCD}'
            | '\u{0D4D}'
            | '\u{0DCA}'
            | '\u{1039}'
            | '\u{17D2}'
            | '\u{200D}'
    )
}

fn has_joiner(sign: &str) -> bool {
    sign.chars().any(is_joiner)
}

fn is_cjk(character: char) -> bool {
    matches!(
        character as u32,
        0x1100..=0x11FF
            | 0x3040..=0x30FF
            | 0x3130..=0x318F
            | 0x31F0..=0x31FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0x20000..=0x2FA1F
    )
}

fn color_index(title: &str) -> usize {
    let normalized = title.trim().to_lowercase();
    let count = u64::try_from(LETTER_TILE_COLOR_COUNT).unwrap_or(1);
    let count = count.max(1);
    usize::try_from(stable_hash(&normalized) % count).unwrap_or(0)
}

fn stable_hash(text: &str) -> u64 {
    let mut hash = FNV_OFFSET;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texts::LETTER_TILE_FALLBACK;
    use crate::theme::{LETTER_TILE_COLORS, letter_tile_color};

    #[test]
    fn b34_b35_b36_b37_b38_a17_tile_signs_follow_the_title_words() {
        let cases = [
            ("Harbor", "HR"),
            ("harbor lights", "HL"),
            ("Harbor Light Works", "HW"),
            ("map7 tools", "M7"),
            ("élan-vital", "ÉV"),
            ("q", "QQ"),
            ("中文 title", "中"),
            ("क्त", "क्त"),
            ("---", LETTER_TILE_FALLBACK),
            ("  harbor  ", "HR"),
        ];
        for (title, expected) in cases {
            assert_eq!(letter_tile(title).signs, expected, "title {title:?}");
        }
        assert_eq!(LETTER_TILE_FALLBACK.chars().count(), 2);
    }

    #[test]
    fn b39_a17_tile_colour_is_stable_for_case_and_outer_white_space() {
        let base = letter_tile("Harbor").color_index;
        assert_eq!(letter_tile("harbor").color_index, base);
        assert_eq!(letter_tile("  HARBOR  ").color_index, base);
        assert_eq!(letter_tile("harbor").color_index, base);
        assert!(base < LETTER_TILE_COLORS.len());
        assert!(LETTER_TILE_COLORS.contains(&letter_tile_color(base)));
        // A second start does not touch global state or a random source.
        assert_eq!(letter_tile("Harbor").color_index, base);
    }

    #[test]
    fn b37_a17_decomposed_accent_stays_one_sign() {
        let tile = letter_tile("e\u{0301}lan-vital");
        assert_eq!(tile.signs, "E\u{0301}V");
    }
}
