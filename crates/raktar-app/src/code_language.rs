//! Language tables and keywords for code blocks, previews and diffs.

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

pub(crate) const NESTED: u8 = 1;
pub(crate) const TRIPLE: u8 = 2;
pub(crate) const CARRY: u8 = 4;
pub(crate) const RAW: u8 = 8;
pub(crate) const CHAR_LITERAL: u8 = 16;
pub(crate) const DOLLAR: u8 = 32;
pub(crate) const BOUNDARY: u8 = 64;
pub(crate) const CAPS: u8 = 128;

pub(crate) struct LanguageSpec {
    pub(crate) keywords: &'static [&'static str],
    pub(crate) constants: &'static [&'static str],
    pub(crate) types: &'static [&'static str],
    pub(crate) line_comment: &'static str,
    pub(crate) block_comment: Option<(&'static str, &'static str)>,
    pub(crate) quote_chars: &'static [char],
    pub(crate) flags: u8,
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

impl CodeLanguage {
    pub(crate) fn spec(self) -> &'static LanguageSpec {
        match self {
            Self::Plain | Self::Markdown => &PLAIN_SPEC,
            Self::Rust => &RUST_SPEC,
            Self::Toml => &TOML_SPEC,
            Self::Json => &JSON_SPEC,
            Self::Python => &PYTHON_SPEC,
            Self::Shell => &SHELL_SPEC,
            Self::JavaScript => &JAVASCRIPT_SPEC,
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
