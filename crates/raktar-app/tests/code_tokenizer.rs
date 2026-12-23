use raktar_app::code_tokenizer::{
    CodeLanguage, CodeState, Token, TokenKind, language_from_info, tokenize_line,
};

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

fn assert_kind(language: CodeLanguage, line: &str, wanted: &str, kind: TokenKind) {
    assert_eq!(kind_of(language, line, wanted), Some(kind), "{line}");
    let (tokens, _) = tokenize_line(language, line, CodeState::default());
    assert_eq!(text_of(&tokens), line);
}

const RUST_LINE: &str = "fn main() { let x = 42; // hi";
const TOML_LINE: &str = "key = \"value\" # c";
const JSON_LINE: &str = "{\"a\": 1, \"b\": true}";
const PY_LINE: &str = "def f(): return \"x\" # c";
const SH_LINE: &str = "if true; then echo $HOME; fi # c";
const JS_LINE: &str = "const x: number = 1; // c";

#[test]
fn b49_code_tokenizer_colours_known_languages() {
    assert_kind(CodeLanguage::Rust, RUST_LINE, "fn", TokenKind::Keyword);
    assert_kind(CodeLanguage::Rust, RUST_LINE, "main", TokenKind::Function);
    assert_kind(CodeLanguage::Rust, RUST_LINE, "42", TokenKind::Number);
    assert_kind(CodeLanguage::Rust, RUST_LINE, "// hi", TokenKind::Comment);
    assert_kind(
        CodeLanguage::Toml,
        TOML_LINE,
        "\"value\"",
        TokenKind::String,
    );
    assert_kind(CodeLanguage::Toml, TOML_LINE, "# c", TokenKind::Comment);
    assert_kind(CodeLanguage::Json, JSON_LINE, "true", TokenKind::Constant);
    assert_kind(CodeLanguage::Json, JSON_LINE, "1", TokenKind::Number);
    assert_kind(CodeLanguage::Python, PY_LINE, "def", TokenKind::Keyword);
    assert_kind(CodeLanguage::Python, PY_LINE, "f", TokenKind::Function);
    assert_kind(CodeLanguage::Shell, SH_LINE, "if", TokenKind::Keyword);
    assert_kind(CodeLanguage::Shell, SH_LINE, "$HOME", TokenKind::Type);
    assert_kind(CodeLanguage::JavaScript, JS_LINE, "number", TokenKind::Type);
    assert_kind(
        CodeLanguage::JavaScript,
        JS_LINE,
        "// c",
        TokenKind::Comment,
    );
    assert_kind(
        CodeLanguage::Markdown,
        "# title `code`",
        "`code`",
        TokenKind::String,
    );
}

#[test]
fn b49_code_tokenizer_unknown_language_is_plain() {
    assert_eq!(language_from_info("unknown"), CodeLanguage::Plain);
    assert_eq!(language_from_info("src/main.rs"), CodeLanguage::Plain);
    let line = "let x = \"a\" // 1";
    let (tokens, _) = tokenize_line(CodeLanguage::Plain, line, CodeState::default());
    assert!(tokens.iter().all(|token| token.kind == TokenKind::Plain));
    assert_eq!(text_of(&tokens), line);
}

#[test]
fn b49_code_tokenizer_keeps_comment_and_string_state() {
    let source = "/* outer /* inner */";
    let (first, state) = tokenize_line(CodeLanguage::Rust, source, CodeState::default());
    assert_eq!(
        first.last().map(|token| token.kind),
        Some(TokenKind::Comment)
    );
    let (second, _) = tokenize_line(CodeLanguage::Rust, "still comment */ code", state);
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
}

#[test]
fn b49_code_tokenizer_keeps_markdown_fence_state() {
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
fn b49_code_tokenizer_keeps_raw_and_shell_string_state() {
    assert_carried_string(
        CodeLanguage::Rust,
        "let raw = r#\"start",
        "end\"# let n = 1;",
        "1",
    );
    assert_carried_string(
        CodeLanguage::Rust,
        "let s = \"start",
        "end\"; let n = 2;",
        "2",
    );
    assert_carried_string(CodeLanguage::Shell, "echo \"start", "end\" # c", "# c");
    assert_carried_string(CodeLanguage::Shell, "echo 'start", "end' # c", "# c");
}

fn assert_carried_string(language: CodeLanguage, first_line: &str, second_line: &str, tail: &str) {
    let (first, state) = tokenize_line(language, first_line, CodeState::default());
    assert_eq!(text_of(&first), first_line);
    assert_ne!(state, CodeState::default());
    let (second, state) = tokenize_line(language, second_line, state);
    assert_eq!(
        second.first().map(|token| token.kind),
        Some(TokenKind::String)
    );
    assert!(second.iter().any(|token| token.text == tail));
    assert_eq!(state, CodeState::default());
}

#[test]
fn b49_code_tokenizer_never_fails_on_odd_input() {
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
    let languages = [
        CodeLanguage::Plain,
        CodeLanguage::Rust,
        CodeLanguage::Toml,
        CodeLanguage::Json,
        CodeLanguage::Python,
        CodeLanguage::Shell,
        CodeLanguage::JavaScript,
        CodeLanguage::Markdown,
    ];
    for language in languages {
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
}

#[test]
fn b49_code_tokenizer_never_fails_on_generated_input() {
    let alphabet = [
        'a', '1', ' ', '"', '\'', '`', '/', '*', '#', '\\', '%', 'é', '.',
    ];
    let mut seed = 7u64;
    for _ in 0..120 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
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
