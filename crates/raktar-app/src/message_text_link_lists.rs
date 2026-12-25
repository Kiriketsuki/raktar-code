//! Named word lists for path reference and host name recognition (spec 11 B53 to B56).

#[rustfmt::skip]
pub const KNOWN_TOP_FOLDERS: &[&str] = &[
    "tmp", "home", "Users", "usr", "var", "etc", "opt", "srv", "root", "mnt", "media", "Volumes",
    "Applications", "Library", "System", "private", "bin", "sbin", "lib", "lib64", "dev", "proc",
    "sys", "run", "boot", "workspaces", "workspace", "work", "app", "apps", "data", "code", "repos",
    "repo", "projects", "project", "src", "docs", "tests", "crates", "packages", "config",
];

#[rustfmt::skip]
pub const KNOWN_FILE_NAMES: &[&str] = &[
    "Makefile", "GNUmakefile", "Dockerfile", "Containerfile", "Justfile", "Rakefile", "Gemfile",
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
