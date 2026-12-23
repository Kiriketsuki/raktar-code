//! Line by line colour tokens for code blocks, file previews and diffs.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeLanguage {
    Plain,
    Rust,
    Toml,
    Json,
    Python,
    Shell,
    JavaScript,
    Markdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Plain,
    Keyword,
    String,
    Number,
    Comment,
    Type,
    Function,
    Constant,
    Operator,
    Punctuation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token<'a> {
    pub text: &'a str,
    pub kind: TokenKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StringMode {
    Single(char),
    Triple(char),
    RustRaw { hashes: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MarkdownFence {
    marker: char,
    len: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CodeState {
    block_comment_depth: u16,
    string: Option<StringMode>,
    fence: Option<MarkdownFence>,
}

const NESTED: u8 = 1;
const TRIPLE: u8 = 2;
const CARRY: u8 = 4;
const RAW: u8 = 8;
const CHAR_LITERAL: u8 = 16;
const DOLLAR: u8 = 32;
const BOUNDARY: u8 = 64;
const CAPS: u8 = 128;

struct LanguageSpec {
    keywords: &'static [&'static str],
    constants: &'static [&'static str],
    types: &'static [&'static str],
    line_comment: &'static str,
    block_comment: Option<(&'static str, &'static str)>,
    quote_chars: &'static [char],
    flags: u8,
}

const PLAIN_SPEC: LanguageSpec = LanguageSpec {
    keywords: &[],
    constants: &[],
    types: &[],
    line_comment: "",
    block_comment: None,
    quote_chars: &[],
    flags: 0,
};

const RUST_SPEC: LanguageSpec = LanguageSpec {
    keywords: &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
        "extern", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut",
        "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "type",
        "unsafe", "use", "where", "while", "yield",
    ],
    constants: &["true", "false", "None"],
    types: &[
        "bool", "char", "str", "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32",
        "u64", "u128", "usize", "f32", "f64", "String", "Vec", "Option", "Result", "Box",
    ],
    line_comment: "//",
    block_comment: Some(("/*", "*/")),
    quote_chars: &['"'],
    flags: NESTED | CARRY | RAW | CHAR_LITERAL | CAPS,
};

const TOML_SPEC: LanguageSpec = LanguageSpec {
    keywords: &[],
    constants: &["true", "false"],
    types: &[],
    line_comment: "#",
    block_comment: None,
    quote_chars: &['"', '\''],
    flags: TRIPLE,
};

const JSON_SPEC: LanguageSpec = LanguageSpec {
    keywords: &[],
    constants: &["true", "false", "null"],
    types: &[],
    line_comment: "",
    block_comment: None,
    quote_chars: &['"'],
    flags: 0,
};

const PYTHON_SPEC: LanguageSpec = LanguageSpec {
    keywords: &[
        "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
        "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is",
        "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with",
        "yield", "match", "case",
    ],
    constants: &["True", "False", "None"],
    types: &[
        "int", "str", "float", "bool", "list", "dict", "set", "tuple", "bytes", "object",
    ],
    line_comment: "#",
    block_comment: None,
    quote_chars: &['"', '\''],
    flags: TRIPLE | CAPS,
};

const SHELL_SPEC: LanguageSpec = LanguageSpec {
    keywords: &[
        "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
        "function", "in", "select", "time", "coproc",
    ],
    constants: &["true", "false"],
    types: &[],
    line_comment: "#",
    block_comment: None,
    quote_chars: &['"', '\''],
    flags: CARRY | DOLLAR | BOUNDARY,
};

const JAVASCRIPT_SPEC: LanguageSpec = LanguageSpec {
    keywords: &[
        "abstract",
        "as",
        "async",
        "await",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "constructor",
        "continue",
        "debugger",
        "declare",
        "default",
        "delete",
        "do",
        "else",
        "enum",
        "export",
        "extends",
        "finally",
        "for",
        "from",
        "function",
        "get",
        "if",
        "implements",
        "import",
        "in",
        "instanceof",
        "interface",
        "let",
        "namespace",
        "new",
        "of",
        "private",
        "protected",
        "public",
        "readonly",
        "return",
        "set",
        "static",
        "super",
        "switch",
        "this",
        "throw",
        "try",
        "type",
        "typeof",
        "var",
        "void",
        "while",
        "with",
        "yield",
    ],
    constants: &["true", "false", "null", "undefined", "NaN", "Infinity"],
    types: &[
        "string", "number", "boolean", "any", "unknown", "never", "object", "symbol", "bigint",
        "Array", "Promise", "Record", "Map", "Set", "Date",
    ],
    line_comment: "//",
    block_comment: Some(("/*", "*/")),
    quote_chars: &['"', '\'', '`'],
    flags: CARRY | CAPS,
};

const MARKDOWN_SPEC: LanguageSpec = LanguageSpec {
    keywords: &[],
    constants: &[],
    types: &[],
    line_comment: "",
    block_comment: None,
    quote_chars: &[],
    flags: 0,
};

impl CodeLanguage {
    fn spec(self) -> &'static LanguageSpec {
        match self {
            Self::Plain => &PLAIN_SPEC,
            Self::Rust => &RUST_SPEC,
            Self::Toml => &TOML_SPEC,
            Self::Json => &JSON_SPEC,
            Self::Python => &PYTHON_SPEC,
            Self::Shell => &SHELL_SPEC,
            Self::JavaScript => &JAVASCRIPT_SPEC,
            Self::Markdown => &MARKDOWN_SPEC,
        }
    }
}

pub fn language_from_info(info: &str) -> CodeLanguage {
    let word = info.split_whitespace().next().unwrap_or("");
    match word.to_ascii_lowercase().as_str() {
        "rust" | "rs" => CodeLanguage::Rust,
        "toml" => CodeLanguage::Toml,
        "json" | "jsonc" => CodeLanguage::Json,
        "python" | "py" => CodeLanguage::Python,
        "sh" | "bash" | "zsh" | "shell" | "shellscript" => CodeLanguage::Shell,
        "javascript" | "js" | "jsx" | "typescript" | "ts" | "tsx" => CodeLanguage::JavaScript,
        "markdown" | "md" => CodeLanguage::Markdown,
        _ => CodeLanguage::Plain,
    }
}

pub fn tokenize_line<'a>(
    language: CodeLanguage,
    line: &'a str,
    state: CodeState,
) -> (Vec<Token<'a>>, CodeState) {
    if language == CodeLanguage::Markdown {
        return tokenize_markdown_line(line, state);
    }
    let mut out = Vec::new();
    let mut state = state;
    let spec = language.spec();
    let pos = carry_state(line, spec, &mut out, &mut state);
    if state.block_comment_depth > 0 || state.string.is_some() {
        return (out, state);
    }
    scan_normal(line, pos, spec, &mut out, &mut state);
    (out, state)
}

fn carry_state<'a>(
    line: &'a str,
    spec: &LanguageSpec,
    out: &mut Vec<Token<'a>>,
    state: &mut CodeState,
) -> usize {
    let mut pos = 0usize;
    if state.block_comment_depth > 0 {
        let rest = line.get(pos..).unwrap_or("");
        pos += consume_block_comment(rest, state, spec, out);
        if state.block_comment_depth > 0 {
            return pos;
        }
    }
    if let Some(mode) = state.string.take() {
        let rest = line.get(pos..).unwrap_or("");
        pos += consume_string(rest, 0, mode, spec, out, state);
    }
    pos
}

fn scan_normal<'a>(
    line: &'a str,
    mut pos: usize,
    spec: &LanguageSpec,
    out: &mut Vec<Token<'a>>,
    state: &mut CodeState,
) {
    while pos < line.len() {
        let Some(used) = scan_token(line, pos, spec, out, state) else {
            break;
        };
        pos += used.max(1);
    }
}

fn scan_token<'a>(
    line: &'a str,
    pos: usize,
    spec: &LanguageSpec,
    out: &mut Vec<Token<'a>>,
    state: &mut CodeState,
) -> Option<usize> {
    let rest = line.get(pos..).unwrap_or("");
    let ch = rest.chars().next()?;
    if let Some(used) = scan_comment_or_string(line, pos, rest, spec, out, state) {
        return Some(used);
    }
    if ch.is_ascii_digit() {
        let len = number_len(rest);
        out.push(Token {
            text: rest.get(..len).unwrap_or(""),
            kind: TokenKind::Number,
        });
        return Some(len);
    }
    if (spec.flags & DOLLAR) != 0 && ch == '$' {
        let len = shell_variable_len(rest);
        out.push(Token {
            text: rest.get(..len).unwrap_or(""),
            kind: TokenKind::Type,
        });
        return Some(len);
    }
    if is_ident_start(ch) {
        let len = ident_len(rest);
        let word = rest.get(..len).unwrap_or("");
        let tail = line.get(pos + len..).unwrap_or("").trim_start();
        let kind = classify_word(word, tail.starts_with('('), spec);
        out.push(Token { text: word, kind });
        return Some(len);
    }
    if ch.is_whitespace() {
        let len: usize = rest
            .chars()
            .take_while(|item| item.is_whitespace())
            .map(char::len_utf8)
            .sum();
        out.push(Token {
            text: rest.get(..len).unwrap_or(""),
            kind: TokenKind::Plain,
        });
        return Some(len);
    }
    let kind = if is_punctuation(ch) {
        TokenKind::Punctuation
    } else if is_operator(ch) {
        TokenKind::Operator
    } else {
        TokenKind::Plain
    };
    let len = ch.len_utf8();
    out.push(Token {
        text: rest.get(..len).unwrap_or(""),
        kind,
    });
    Some(len)
}

fn scan_comment_or_string<'a>(
    line: &'a str,
    pos: usize,
    rest: &'a str,
    spec: &LanguageSpec,
    out: &mut Vec<Token<'a>>,
    state: &mut CodeState,
) -> Option<usize> {
    if !spec.line_comment.is_empty()
        && rest.starts_with(spec.line_comment)
        && comment_boundary_ok(line, pos, spec)
    {
        out.push(Token {
            text: rest,
            kind: TokenKind::Comment,
        });
        return Some(rest.len());
    }
    if let Some((open, _)) = spec.block_comment
        && rest.starts_with(open)
    {
        state.block_comment_depth = 1;
        out.push(Token {
            text: rest.get(..open.len()).unwrap_or(""),
            kind: TokenKind::Comment,
        });
        let tail = rest.get(open.len()..).unwrap_or("");
        let used = consume_block_comment(tail, state, spec, out);
        return Some(open.len() + used);
    }
    if (spec.flags & CHAR_LITERAL) != 0
        && rest.starts_with('\'')
        && let Some(len) = char_literal_len(rest)
    {
        out.push(Token {
            text: rest.get(..len).unwrap_or(""),
            kind: TokenKind::String,
        });
        return Some(len);
    }
    if let Some((open_len, mode)) = string_opener(rest, spec) {
        let used = consume_string(rest, open_len, mode, spec, out, state);
        return Some(used.max(1));
    }
    None
}

fn consume_block_comment<'a>(
    rest: &'a str,
    state: &mut CodeState,
    spec: &LanguageSpec,
    out: &mut Vec<Token<'a>>,
) -> usize {
    let Some((open, close)) = spec.block_comment else {
        state.block_comment_depth = 0;
        return 0;
    };
    let nested = (spec.flags & NESTED) != 0;
    let mut i = 0usize;
    while i < rest.len() {
        let slice = rest.get(i..).unwrap_or("");
        if nested && slice.starts_with(open) {
            state.block_comment_depth = state.block_comment_depth.saturating_add(1);
            i += open.len();
            continue;
        }
        if slice.starts_with(close) {
            state.block_comment_depth = state.block_comment_depth.saturating_sub(1);
            i += close.len();
            if state.block_comment_depth == 0 {
                break;
            }
            continue;
        }
        let Some(ch) = slice.chars().next() else {
            break;
        };
        i += ch.len_utf8();
    }
    out.push(Token {
        text: rest.get(..i).unwrap_or(""),
        kind: TokenKind::Comment,
    });
    i
}

fn consume_string<'a>(
    rest: &'a str,
    open_len: usize,
    mode: StringMode,
    spec: &LanguageSpec,
    out: &mut Vec<Token<'a>>,
    state: &mut CodeState,
) -> usize {
    let mut i = open_len;
    let mut closed = false;
    let raw = matches!(mode, StringMode::RustRaw { .. });
    while i < rest.len() {
        let slice = rest.get(i..).unwrap_or("");
        let Some(ch) = slice.chars().next() else {
            break;
        };
        if !raw && ch == '\\' {
            i += ch.len_utf8();
            if let Some(next) = rest.get(i..).and_then(|s| s.chars().next()) {
                i += next.len_utf8();
            }
            continue;
        }
        if string_closes(mode, slice, ch) {
            i += string_close_len(mode);
            closed = true;
            break;
        }
        i += ch.len_utf8();
    }
    if !closed && string_carries(mode, spec) {
        state.string = Some(mode);
    }
    out.push(Token {
        text: rest.get(..i).unwrap_or(""),
        kind: TokenKind::String,
    });
    i
}

fn string_closes(mode: StringMode, slice: &str, ch: char) -> bool {
    match mode {
        StringMode::Single(quote) => ch == quote,
        StringMode::Triple(quote) => three_quotes(slice, quote),
        StringMode::RustRaw { hashes } => {
            if ch != '"' {
                return false;
            }
            let count = slice
                .get(1..)
                .unwrap_or("")
                .chars()
                .take_while(|item| *item == '#')
                .count();
            count >= usize::from(hashes)
        }
    }
}

fn string_close_len(mode: StringMode) -> usize {
    match mode {
        StringMode::Single(quote) => quote.len_utf8(),
        StringMode::Triple(_) => 3,
        StringMode::RustRaw { hashes } => 1 + usize::from(hashes),
    }
}

fn string_carries(mode: StringMode, spec: &LanguageSpec) -> bool {
    match mode {
        StringMode::Single(_) => (spec.flags & CARRY) != 0,
        StringMode::Triple(_) | StringMode::RustRaw { .. } => true,
    }
}

fn string_opener(rest: &str, spec: &LanguageSpec) -> Option<(usize, StringMode)> {
    if (spec.flags & TRIPLE) != 0 {
        if three_quotes(rest, '"') {
            return Some((3, StringMode::Triple('"')));
        }
        if three_quotes(rest, '\'') {
            return Some((3, StringMode::Triple('\'')));
        }
    }
    if (spec.flags & RAW) != 0
        && let Some((len, hashes)) = rust_raw_prefix(rest)
    {
        return Some((len, StringMode::RustRaw { hashes }));
    }
    let ch = rest.chars().next()?;
    if spec.quote_chars.contains(&ch) {
        return Some((1, StringMode::Single(ch)));
    }
    None
}

fn three_quotes(slice: &str, quote: char) -> bool {
    let mut chars = slice.chars();
    matches!(
        (chars.next(), chars.next(), chars.next()),
        (Some(a), Some(b), Some(c)) if a == quote && b == quote && c == quote
    )
}

fn rust_raw_prefix(rest: &str) -> Option<(usize, u8)> {
    if !rest.starts_with('r') {
        return None;
    }
    let mut i = 1usize;
    let mut hashes = 0u8;
    while rest.get(i..).is_some_and(|s| s.starts_with('#')) {
        hashes = hashes.saturating_add(1);
        i += 1;
    }
    if rest.get(i..).is_some_and(|s| s.starts_with('"')) {
        return Some((i + 1, hashes));
    }
    None
}

fn char_literal_len(rest: &str) -> Option<usize> {
    let mut i = 1usize;
    let first = rest.get(i..)?.chars().next()?;
    if first == '\'' || first == '\n' || first == '\r' {
        return None;
    }
    if first == '\\' {
        i += first.len_utf8();
        let escaped = rest.get(i..)?.chars().next()?;
        i += escaped.len_utf8();
        if escaped == 'u' && rest.get(i..).is_some_and(|s| s.starts_with('{')) {
            let close = rest.get(i..).and_then(|s| s.find('}'))?;
            i += close + 1;
        }
    } else {
        i += first.len_utf8();
    }
    rest.get(i..)
        .is_some_and(|s| s.starts_with('\''))
        .then_some(i + 1)
}

fn comment_boundary_ok(line: &str, pos: usize, spec: &LanguageSpec) -> bool {
    if (spec.flags & BOUNDARY) == 0 {
        return true;
    }
    match line.get(..pos).and_then(|s| s.chars().next_back()) {
        None => true,
        Some(ch) => ch.is_whitespace() || matches!(ch, ';' | '|' | '&' | '(' | '{'),
    }
}

fn number_len(rest: &str) -> usize {
    let mut end = 0usize;
    let mut prev = None;
    for (index, ch) in rest.char_indices() {
        let keep = if ch.is_ascii_alphanumeric() || ch == '_' {
            true
        } else if ch == '.' {
            rest.get(index + 1..)
                .and_then(|s| s.chars().next())
                .is_some_and(|next| next.is_ascii_digit())
        } else {
            (ch == '+' || ch == '-') && matches!(prev, Some('e' | 'E'))
        };
        if !keep {
            break;
        }
        end = index + ch.len_utf8();
        prev = Some(ch);
    }
    end
}

fn ident_len(rest: &str) -> usize {
    rest.chars()
        .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
        .map(char::len_utf8)
        .sum()
}

fn shell_variable_len(rest: &str) -> usize {
    if rest.starts_with("${")
        && let Some(close) = rest.find('}')
    {
        return close + 1;
    }
    let mut len = 1usize;
    while let Some(ch) = rest.get(len..).and_then(|s| s.chars().next()) {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            len += ch.len_utf8();
        } else {
            break;
        }
    }
    len
}

fn is_ident_start(ch: char) -> bool {
    ch.is_alphabetic() || ch == '_'
}

fn classify_word(word: &str, next_is_call: bool, spec: &LanguageSpec) -> TokenKind {
    if spec.constants.contains(&word) {
        return TokenKind::Constant;
    }
    if spec.keywords.contains(&word) {
        return TokenKind::Keyword;
    }
    if spec.types.contains(&word) {
        return TokenKind::Type;
    }
    if next_is_call {
        return TokenKind::Function;
    }
    if (spec.flags & CAPS) != 0 && word.chars().next().is_some_and(char::is_uppercase) {
        return TokenKind::Type;
    }
    TokenKind::Plain
}

fn is_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '(' | ')' | '{' | '}' | '[' | ']' | '.' | ',' | ';' | '@' | '#'
    )
}

fn is_operator(ch: char) -> bool {
    matches!(
        ch,
        '+' | '-'
            | '*'
            | '/'
            | '%'
            | '='
            | '!'
            | '<'
            | '>'
            | '&'
            | '|'
            | '^'
            | '~'
            | '?'
            | ':'
            | '\\'
    )
}

fn tokenize_markdown_line<'a>(line: &'a str, mut state: CodeState) -> (Vec<Token<'a>>, CodeState) {
    let mut out = Vec::new();
    if let Some(fence) = state.fence {
        if markdown_fence_closes(line, fence) {
            out.push(Token {
                text: line,
                kind: TokenKind::Keyword,
            });
            state.fence = None;
        } else {
            out.push(Token {
                text: line,
                kind: TokenKind::String,
            });
        }
        return (out, state);
    }
    if let Some(fence) = markdown_fence_open(line) {
        out.push(Token {
            text: line,
            kind: TokenKind::Keyword,
        });
        state.fence = Some(fence);
        return (out, state);
    }
    markdown_inline_tokens(line, &mut out);
    (out, state)
}

fn markdown_fence_open(line: &str) -> Option<MarkdownFence> {
    let trimmed = line.trim_start();
    let marker = trimmed.chars().next()?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let len = trimmed.chars().take_while(|ch| *ch == marker).count();
    if len >= 3 {
        Some(MarkdownFence { marker, len })
    } else {
        None
    }
}

fn markdown_fence_closes(line: &str, fence: MarkdownFence) -> bool {
    let trimmed = line.trim_start();
    let count = trimmed.chars().take_while(|ch| *ch == fence.marker).count();
    count >= fence.len
        && trimmed
            .get(count..)
            .is_none_or(|rest| rest.trim().is_empty())
}

fn markdown_inline_tokens<'a>(line: &'a str, out: &mut Vec<Token<'a>>) {
    let trimmed = line.trim_start();
    let leading_len = line.len() - trimmed.len();
    if let Some(leading) = line.get(..leading_len)
        && !leading.is_empty()
    {
        out.push(Token {
            text: leading,
            kind: TokenKind::Plain,
        });
    }
    let marker_len = markdown_line_marker_len(trimmed);
    if marker_len > 0 {
        out.push(Token {
            text: trimmed.get(..marker_len).unwrap_or(""),
            kind: TokenKind::Keyword,
        });
        markdown_code_spans(trimmed.get(marker_len..).unwrap_or(""), out);
    } else {
        markdown_code_spans(trimmed, out);
    }
}

fn markdown_line_marker_len(line: &str) -> usize {
    let Some(first) = line.chars().next() else {
        return 0;
    };
    if first == '#' {
        let count = line.chars().take_while(|ch| *ch == '#').count();
        let after = line.get(count..).unwrap_or("");
        let spaced = after.is_empty() || after.starts_with(' ') || after.starts_with('\t');
        if (1..=6).contains(&count) && spaced {
            return count;
        }
    }
    if first == '>' {
        return 1;
    }
    if matches!(first, '-' | '*' | '+') {
        if line.get(1..).is_some_and(|rest| rest.starts_with(' ')) {
            return 1;
        }
    }
    let digits = line.chars().take_while(|ch| ch.is_ascii_digit()).count();
    if digits > 0 {
        let after = line.get(digits..).unwrap_or("");
        if after.starts_with(". ") || after.starts_with(") ") {
            return digits + 1;
        }
    }
    0
}

fn markdown_code_spans<'a>(line: &'a str, out: &mut Vec<Token<'a>>) {
    let mut pos = 0usize;
    while pos < line.len() {
        let rest = line.get(pos..).unwrap_or("");
        let Some(ch) = rest.chars().next() else {
            break;
        };
        if ch == '`' {
            if let Some(len) = rest
                .get(1..)
                .and_then(|tail| tail.find('`'))
                .map(|index| index + 2)
            {
                out.push(Token {
                    text: rest.get(..len).unwrap_or(""),
                    kind: TokenKind::String,
                });
                pos += len;
            } else {
                out.push(Token {
                    text: rest,
                    kind: TokenKind::String,
                });
                pos = line.len();
            }
        } else {
            let next = rest.find('`').unwrap_or(rest.len());
            out.push(Token {
                text: rest.get(..next).unwrap_or(""),
                kind: TokenKind::Plain,
            });
            pos += next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(tokens: &[Token<'_>]) -> String {
        tokens.iter().map(|token| token.text).collect()
    }

    fn kind_of(language: CodeLanguage, line: &str, wanted: &str) -> Option<TokenKind> {
        let (tokens, _) = tokenize_line(language, line, CodeState::default());
        tokens
            .into_iter()
            .find(|token| token.text == wanted)
            .map(|token| token.kind)
    }

    #[test]
    fn b49_code_tokenizer_colours_known_languages() {
        let cases = [
            (
                CodeLanguage::Rust,
                "fn main() { let x = 42; // hi",
                "fn",
                TokenKind::Keyword,
            ),
            (
                CodeLanguage::Toml,
                "key = \"value\" # c",
                "value",
                TokenKind::String,
            ),
            (
                CodeLanguage::Json,
                "{\"a\": 1, \"b\": true}",
                "true",
                TokenKind::Constant,
            ),
            (
                CodeLanguage::Python,
                "def f(): return \"x\" # c",
                "def",
                TokenKind::Keyword,
            ),
            (
                CodeLanguage::Shell,
                "if true; then echo \"$HOME\"; fi # c",
                "if",
                TokenKind::Keyword,
            ),
            (
                CodeLanguage::JavaScript,
                "const x: number = 1; // c",
                "number",
                TokenKind::Type,
            ),
            (
                CodeLanguage::Markdown,
                "# title `code`",
                "`code`",
                TokenKind::String,
            ),
        ];
        for (language, line, wanted, kind) in cases {
            assert_eq!(kind_of(language, line, wanted), Some(kind), "{line}");
            let (tokens, _) = tokenize_line(language, line, CodeState::default());
            assert_eq!(text_of(&tokens), line);
        }
        assert_eq!(
            kind_of(CodeLanguage::Rust, "fn main() { let x = 42; // hi", "main"),
            Some(TokenKind::Function)
        );
        assert_eq!(
            kind_of(CodeLanguage::Rust, "fn main() { let x = 42; // hi", "42"),
            Some(TokenKind::Number)
        );
        assert_eq!(
            kind_of(CodeLanguage::Rust, "fn main() { let x = 42; // hi", "// hi"),
            Some(TokenKind::Comment)
        );
    }

    #[test]
    fn b49_code_tokenizer_unknown_language_is_plain() {
        assert_eq!(language_from_info("unknown"), CodeLanguage::Plain);
        let (tokens, _) = tokenize_line(
            CodeLanguage::Plain,
            "let x = \"a\" // 1",
            CodeState::default(),
        );
        assert!(tokens.iter().all(|token| token.kind == TokenKind::Plain));
        assert_eq!(text_of(&tokens), "let x = \"a\" // 1");
    }

    #[test]
    fn b49_code_tokenizer_keeps_state_across_lines() {
        let (first, state) = tokenize_line(
            CodeLanguage::Rust,
            "/* outer /* inner */",
            CodeState::default(),
        );
        assert_eq!(
            first.last().map(|token| token.kind),
            Some(TokenKind::Comment)
        );
        let (second, state) = tokenize_line(CodeLanguage::Rust, "still comment */ code", state);
        assert_eq!(
            second.first().map(|token| token.kind),
            Some(TokenKind::Comment)
        );
        assert!(
            second
                .iter()
                .any(|token| token.text == "code" && token.kind == TokenKind::Plain)
        );
        let (_, state) = tokenize_line(CodeLanguage::Python, "\"\"\"start", CodeState::default());
        let (closed, state) = tokenize_line(CodeLanguage::Python, "end\"\"\" x = 1", state);
        assert_eq!(
            closed.first().map(|token| token.kind),
            Some(TokenKind::String)
        );
        assert!(
            closed
                .iter()
                .any(|token| token.text == "1" && token.kind == TokenKind::Number)
        );
        assert_eq!(state, CodeState::default());
        let (_, state) = tokenize_line(
            CodeLanguage::JavaScript,
            "const s = `line",
            CodeState::default(),
        );
        let (closed, _) = tokenize_line(CodeLanguage::JavaScript, "end`;", state);
        assert_eq!(
            closed.first().map(|token| token.kind),
            Some(TokenKind::String)
        );
        let (open, state) = tokenize_line(CodeLanguage::Markdown, "```rust", CodeState::default());
        assert_eq!(
            open.first().map(|token| token.kind),
            Some(TokenKind::Keyword)
        );
        let (body, state) = tokenize_line(CodeLanguage::Markdown, "fn main() {}", state);
        assert_eq!(
            body.first().map(|token| token.kind),
            Some(TokenKind::String)
        );
        let (close, state) = tokenize_line(CodeLanguage::Markdown, "```", state);
        assert_eq!(
            close.first().map(|token| token.kind),
            Some(TokenKind::Keyword)
        );
        assert_eq!(state, CodeState::default());
    }

    #[test]
    fn b49_code_tokenizer_never_fails_or_loops_on_odd_input() {
        let inputs = [
            "",
            "é😀",
            "\\",
            "\"",
            "'",
            "`",
            "/*",
            "*/",
            "//",
            "#",
            "0x",
            "1.",
            "r##\"",
            "\u{0}\u{1f}",
            "'''",
            "\"\"\"",
            "a\r\nb",
        ];
        for language in [
            CodeLanguage::Plain,
            CodeLanguage::Rust,
            CodeLanguage::Toml,
            CodeLanguage::Json,
            CodeLanguage::Python,
            CodeLanguage::Shell,
            CodeLanguage::JavaScript,
            CodeLanguage::Markdown,
        ] {
            for input in inputs {
                let (tokens, state) = tokenize_line(language, input, CodeState::default());
                assert_eq!(text_of(&tokens), input);
                let mut next = state;
                for line in input.split('\n') {
                    let (again, more) = tokenize_line(language, line, next);
                    assert_eq!(text_of(&again), line);
                    next = more;
                }
            }
        }
        let mut seed = 7u64;
        for _ in 0..120 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let alphabet = [
                'a', '1', ' ', '"', '\'', '`', '/', '*', '#', '\\', '%', 'é', '.',
            ];
            let mut line = String::new();
            let mut value = seed;
            for _ in 0..(value % 30) {
                value /= 13;
                line.push(alphabet[(value % alphabet.len() as u64) as usize]);
            }
            let (tokens, _) = tokenize_line(CodeLanguage::Rust, &line, CodeState::default());
            assert_eq!(text_of(&tokens), line);
        }
    }
}
