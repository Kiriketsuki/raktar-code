//! Streamed text for the by-hand `answer` and `long` words.

use std::time::Duration;

pub const ANSWER_GROWTH: Duration = Duration::from_secs(6);
pub const LONG_GROWTH: Duration = Duration::from_secs(30);
pub const ANSWER_CHUNK_COUNT: usize = 12;
pub const LONG_CHUNK_COUNT: usize = 30;
const LONG_LINE_COUNT: usize = 220;

const ANSWER_TEXT: &str = r#"This answer shows **bold**, *slanted*, and ~~struck~~ words with `inline code`.

> This is a quote.

| Step | Result |
| --- | --- |
| One | Ready |
| Two | Done |

- [x] Ticked box
- [ ] Open box

```rust
fn main() {
    println!("hello");
}
```

See [the example site](https://example.com) and the note in `notes.md:3`.
"#;

const ANSWER_UNICODE_LINE: &str = "\u{4e2d}\u{6587}\u{6d4b}\u{8bd5} \u{1f600}";

pub fn answer_text() -> String {
    format!("{ANSWER_TEXT}{ANSWER_UNICODE_LINE}\n")
}

pub fn long_text() -> String {
    let mut text = String::new();
    for number in 1..=LONG_LINE_COUNT {
        text.push_str(&format!(
            "Line {number} of the long answer grows over time.\n"
        ));
    }
    text
}

pub fn split_chunks(text: &str, chunk_count: usize) -> Vec<String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let per_chunk = lines.len().div_ceil(chunk_count.max(1)).max(1);
    lines
        .chunks(per_chunk)
        .map(|lines| lines.concat())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn growth_constants_match_the_issue() {
        assert_eq!(ANSWER_GROWTH, Duration::from_secs(6));
        assert_eq!(LONG_GROWTH, Duration::from_secs(30));
    }

    #[test]
    fn split_chunks_keeps_all_text() {
        let text = long_text();
        let chunks = split_chunks(&text, LONG_CHUNK_COUNT);
        assert_eq!(chunks.concat(), text);
        assert!(chunks.len() > 1);
    }

    #[test]
    fn answer_text_holds_the_unicode_line() {
        let text = answer_text();
        assert!(text.lines().any(|line| line == ANSWER_UNICODE_LINE));
    }
}
