//! Named word lists and lookup rules for path reference and host name recognition (spec 11 B53 to B56).

use icu_properties::props::{DefaultIgnorableCodePoint, GeneralCategory};
use icu_properties::{CodePointMapData, CodePointSetData};

pub const DISALLOWED_WEB_URL_CHARS: &[char] = &['"', '<', '>', '`'];

/// Returns true for control, replacement, Unicode Format, Default_Ignorable_Code_Point and unsafe link delimiter characters.
pub fn is_unsafe_link_char(ch: char) -> bool {
    if ch.is_control()
        || ch == char::REPLACEMENT_CHARACTER
        || DISALLOWED_WEB_URL_CHARS.contains(&ch)
    {
        return true;
    }
    let categories = CodePointMapData::<GeneralCategory>::new();
    let ignorable = CodePointSetData::new::<DefaultIgnorableCodePoint>();
    categories.get(ch) == GeneralCategory::Format || ignorable.contains(ch)
}

#[rustfmt::skip]
pub const KNOWN_TOP_FOLDERS: &[&str] = &[
    "tmp", "home", "Users", "usr", "var", "etc", "opt", "srv", "root", "mnt", "media", "Volumes",
    "Applications", "Library", "System", "private", "bin", "sbin", "lib", "lib64", "dev", "proc",
    "sys", "run", "boot", "workspaces", "workspace", "work", "app", "apps", "data", "code", "repos",
    "repo", "projects", "project", "src", "docs", "tests", "crates", "packages", "config",
];

#[rustfmt::skip]
pub const KNOWN_FILE_NAMES: &[&str] = &[
    "Makefile", "makefile", "GNUmakefile", "Dockerfile", "dockerfile", "Containerfile",
    "containerfile", "Justfile", "justfile", "Rakefile", "rakefile", "Gemfile", "gemfile",
    "Procfile", "Vagrantfile", "Brewfile", "Podfile", "Fastfile", "Jenkinsfile", "Tiltfile",
    "Earthfile", "Taskfile", "Caddyfile", "BUILD", "WORKSPACE", "MODULE", "LICENSE", "LICENCE",
    "COPYING", "NOTICE", "AUTHORS", "CONTRIBUTORS", "README", "CHANGELOG", "HISTORY", "NEWS",
    "TODO", "CODEOWNERS", "OWNERS", "MAINTAINERS", "SECURITY", "CONTRIBUTING", "VERSION",
    ".gitignore", ".gitattributes", ".gitmodules", ".editorconfig", ".env", ".dockerignore",
    ".npmignore", ".prettierrc", ".eslintrc", ".bashrc", ".zshrc", ".profile",
];

#[rustfmt::skip]
pub const KNOWN_FILE_ENDINGS: &[&str] = &[
    "rs", "toml", "c", "h", "cc", "cpp", "cxx", "hh", "hpp", "hxx", "m", "mm", "s", "asm", "zig",
    "nim", "go", "mod", "sum", "blood", "rattle", "rat", "bld", "js", "mjs", "cjs", "jsx", "ts",
    "mts", "cts", "tsx", "html", "htm", "css", "scss", "sass", "less", "vue", "svelte", "wasm",
    "wat", "py", "pyi", "pyw", "rb", "rake", "gemspec", "pl", "pm", "php", "lua", "sh", "bash",
    "zsh", "fish", "ps1", "psm1", "psd1", "bat", "cmd", "nu", "java", "kt", "kts", "scala",
    "groovy", "gradle", "cs", "fs", "fsx", "vb", "swift", "dart", "ex", "exs", "erl", "hrl", "hs",
    "lhs", "ml", "mli", "clj", "cljs", "edn", "el", "lisp", "r", "rmd", "jl", "sql", "prisma",
    "graphql", "gql", "proto", "thrift", "md", "mdx", "markdown", "rst", "adoc", "txt", "text",
    "log", "csv", "tsv", "json", "jsonc", "json5", "jsonl", "ndjson", "yaml", "yml", "xml", "svg",
    "ini", "cfg", "conf", "config", "env", "properties", "lock", "diff", "patch", "tex", "bib",
    "typ", "pdf", "rtf", "cmake", "mk", "make", "nix", "dhall", "hcl", "tf", "tfvars",
    "dockerfile", "containerfile", "service", "socket", "timer", "target", "desktop", "plist",
    "xcconfig", "xcodeproj", "sln", "csproj", "fsproj", "vcxproj", "bazel", "bzl", "star", "in",
    "ac", "am", "m4", "awk", "sed", "jq", "vim", "wgsl", "glsl", "hlsl", "vert", "frag", "comp",
    "png", "jpg", "jpeg", "gif", "webp", "ico", "bmp", "woff", "woff2", "ttf", "otf", "mp3", "mp4",
    "wav", "ogg", "webm", "zip", "tar", "gz", "bz2", "xz", "zst", "bin", "exe", "dll", "so",
    "dylib", "a", "o", "lib", "pem", "crt", "key", "pub", "snap", "ron", "kdl", "cue", "rego",
    "jsonnet", "libsonnet",
];

#[rustfmt::skip]
pub const KNOWN_HOST_TLDS: &[&str] = &[
    "com", "org", "net", "io", "dev", "app", "ai", "co", "edu", "gov", "mil", "int", "info",
    "biz", "me", "uk", "de", "fr", "jp", "cn", "au", "ca", "nl", "eu", "gg", "xyz", "cloud",
    "local", "localhost", "internal", "arpa",
];

pub(crate) fn is_known_top_folder(segment: &str) -> bool {
    contains_ci(KNOWN_TOP_FOLDERS, segment)
}

pub(crate) fn is_known_file_name(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    if KNOWN_FILE_NAMES.contains(&name) {
        return true;
    }
    let Some(dot_index) = name.rfind('.').filter(|&index| index > 0) else {
        return false;
    };
    let Some(ending) = name.get(dot_index + 1..).filter(|ext| !ext.is_empty()) else {
        return false;
    };
    contains_ci(KNOWN_FILE_ENDINGS, ending)
}

pub(crate) fn has_known_host_tld(host: &str) -> bool {
    if !host.contains('.') {
        return false;
    }
    let mut last_label = "";
    for label in host.split('.') {
        if !is_valid_host_label(label) {
            return false;
        }
        last_label = label;
    }
    contains_ci(KNOWN_HOST_TLDS, last_label)
}

fn is_valid_host_label(label: &str) -> bool {
    let bytes = label.as_bytes();
    bytes.first().is_some_and(|&byte| byte != b'-')
        && bytes.last().is_some_and(|&byte| byte != b'-')
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
}

fn contains_ci(list: &[&str], value: &str) -> bool {
    list.iter().any(|item| item.eq_ignore_ascii_case(value))
}
