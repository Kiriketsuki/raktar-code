use crate::message_text_links::{
    LinkClassification, LinkParseOptions, PathTarget, PlainTextPiece, classify_markdown_link,
    parse_inline_code_path, scan_plain_text, split_line_target, words_look_like_path,
};

fn unix_options() -> LinkParseOptions {
    LinkParseOptions {
        allow_windows_drives: false,
    }
}

fn windows_options() -> LinkParseOptions {
    LinkParseOptions {
        allow_windows_drives: true,
    }
}

fn expected_path(path: &str, line: Option<u32>, line_suffix: &str) -> PathTarget {
    PathTarget {
        path: path.to_owned(),
        line,
        line_suffix: line_suffix.to_owned(),
        hint: format!("{path}{line_suffix}"),
    }
}

#[test]
fn b50_a15_web_links_and_bare_urls() {
    let options = unix_options();
    assert_eq!(
        classify_markdown_link("https://example.com/path?a=1#top", options),
        LinkClassification::Web {
            url: "https://example.com/path?a=1#top".to_owned()
        }
    );
    assert_eq!(
        classify_markdown_link("  HTTP://EXAMPLE.COM/page  ", options),
        LinkClassification::Web {
            url: "HTTP://EXAMPLE.COM/page".to_owned()
        }
    );
    let scanned = scan_plain_text("Visit https://example.com.", options);
    assert_eq!(
        scanned,
        vec![
            PlainTextPiece::Text("Visit ".to_owned()),
            PlainTextPiece::WebLink("https://example.com".to_owned()),
            PlainTextPiece::Text(".".to_owned()),
        ]
    );
}

#[test]
fn b50_bare_url_punctuation_and_balanced_parens() {
    let options = unix_options();
    let wrapped = scan_plain_text("(See HTTP://example.com/a_(b)), ok!", options);
    assert_eq!(
        wrapped,
        vec![
            PlainTextPiece::Text("(See ".to_owned()),
            PlainTextPiece::WebLink("HTTP://example.com/a_(b)".to_owned()),
            PlainTextPiece::Text("), ok!".to_owned()),
        ]
    );
    let quoted = scan_plain_text("Read \"https://example.com/x?a=1\"; thanks?", options);
    assert_eq!(
        quoted,
        vec![
            PlainTextPiece::Text("Read \"".to_owned()),
            PlainTextPiece::WebLink("https://example.com/x?a=1".to_owned()),
            PlainTextPiece::Text("\"; thanks?".to_owned()),
        ]
    );
    let brackets = scan_plain_text("[https://example.com/y!]", options);
    assert_eq!(
        brackets,
        vec![
            PlainTextPiece::Text("[".to_owned()),
            PlainTextPiece::WebLink("https://example.com/y".to_owned()),
            PlainTextPiece::Text("!]".to_owned()),
        ]
    );
}

#[test]
fn b50_bare_url_unicode_and_adjacent_text() {
    let options = unix_options();
    let text = "café https://example.com/日本?q=1: and café 日本";
    assert_eq!(
        scan_plain_text(text, options),
        vec![
            PlainTextPiece::Text("café ".to_owned()),
            PlainTextPiece::WebLink("https://example.com/日本?q=1".to_owned()),
            PlainTextPiece::Text(": and café 日本".to_owned()),
        ]
    );
    let not_url = "wordhttps://example.com and http:// alone";
    assert_eq!(
        scan_plain_text(not_url, options),
        vec![PlainTextPiece::Text(not_url.to_owned())]
    );
}

#[test]
fn b52_a15_inert_and_unknown_schemes() {
    let options = unix_options();
    for address in [
        "mailto:user@example.com",
        "MAILTO:User@Example.com",
        "irc://irc.example.net/rust",
        "ircs://irc.example.net/rust",
        "xmpp:user@example.com",
        "#section",
        "/not-a-known-top",
        "example.com",
        "1.2.3",
        "$HOME/a.txt",
        "./",
        "../",
        "/",
    ] {
        assert_eq!(
            classify_markdown_link(address, options),
            LinkClassification::Inert {
                address: address.to_owned()
            },
            "expected inert for {address}"
        );
    }
    for unknown in [
        "javascript:alert(1)",
        "javascript:foo.rs:12",
        "JAVASCRIPT:void(0)",
        "data:text/html,hi",
        "ftp://files.example.com/a.txt",
        "ftp://files.example.com/a.rs:12",
        "vscode://file/tmp/a.rs",
        "tel:12345",
        "foo.rs:notanumber",
    ] {
        assert_eq!(
            classify_markdown_link(unknown, options),
            LinkClassification::PlainText,
            "expected plain text for {unknown}"
        );
    }
}

#[test]
fn b53_b54_b55_a16_inline_code_paths() {
    let options = unix_options();
    assert_eq!(
        parse_inline_code_path("src/main.rs:12", options),
        Some(expected_path("src/main.rs", Some(12), ":12"))
    );
    assert_eq!(
        parse_inline_code_path("./notes", options),
        Some(expected_path("./notes", None, ""))
    );
    assert_eq!(
        parse_inline_code_path("Makefile:3", options),
        Some(expected_path("Makefile", Some(3), ":3"))
    );
    assert_eq!(
        parse_inline_code_path("foo.rs:12", options),
        Some(expected_path("foo.rs", Some(12), ":12"))
    );
    assert_eq!(
        parse_inline_code_path("../dir/", options),
        Some(expected_path("../dir/", None, ""))
    );
    assert_eq!(
        parse_inline_code_path("~/notes", options),
        Some(expected_path("~/notes", None, ""))
    );
    assert_eq!(
        parse_inline_code_path("/tmp/notes", options),
        Some(expected_path("/tmp/notes", None, ""))
    );
    assert_eq!(
        parse_inline_code_path("/custom/dir/file.rs", options),
        Some(expected_path("/custom/dir/file.rs", None, ""))
    );
    assert_eq!(
        parse_inline_code_path("/custom/dir:12", options),
        Some(expected_path("/custom/dir", Some(12), ":12"))
    );
    assert_eq!(
        parse_inline_code_path("src/Makefile", options),
        Some(expected_path("src/Makefile", None, ""))
    );
    assert_eq!(
        parse_inline_code_path("./a=b&c.rs", options),
        Some(expected_path("./a=b&c.rs", None, ""))
    );
}

#[test]
fn b55_a16_inline_code_rejections() {
    let options = unix_options();
    for rejected in [
        "example.com:8080",
        "localhost:3000",
        "127.0.0.1:8080",
        "api.github.com/a.rs",
        "1.2.3",
        "v1.2.3",
        "foo/1.2.3",
        "$HOME/a.txt",
        "${HOME}/a.txt",
        "%USERPROFILE%\\a.txt",
        "a b/main.rs",
        "src/main.rs#section",
        "src/main.rs?x=1",
        "src/.../main.rs",
        "...",
        "/",
        "\\",
        ".",
        "./",
        ".\\",
        "..",
        "../",
        "..\\",
        "~",
        "~/",
        "~\\",
        "C:",
        "C:\\",
        "C:/",
        "src/dir/",
        "src\\dir\\",
        "src/a&b.rs",
        "src/a'b.rs",
        "src/a,b.rs",
        "src/a!b.rs",
        "src/a%b.rs",
        "src/a=b.rs",
        "Makefile",
        "main.rs",
        "src/notes",
        "/custom/notes",
        "https://example.com/a.rs",
        "file:///tmp/a.rs",
        "javascript:alert(1)",
        "tel:12345",
        "",
    ] {
        assert_eq!(
            parse_inline_code_path(rejected, options),
            None,
            "expected None for {rejected}"
        );
    }
}

#[test]
fn b53_b56_a16_markdown_file_uris() {
    let options = unix_options();
    assert_eq!(
        classify_markdown_link("file:///C:/work/main.rs:12", options),
        LinkClassification::Path(expected_path("C:/work/main.rs", Some(12), ":12"))
    );
    assert_eq!(
        classify_markdown_link("FILE://localhost/home/u/a.rs#L12", options),
        LinkClassification::Path(expected_path("/home/u/a.rs", Some(12), "#L12"))
    );
    assert_eq!(
        classify_markdown_link("file:///tmp/my%20file.rs:10", options),
        LinkClassification::Path(expected_path("/tmp/my file.rs", Some(10), ":10"))
    );
    assert_eq!(
        classify_markdown_link("file:/tmp/caf%C3%A9.md", options),
        LinkClassification::Path(expected_path("/tmp/café.md", None, ""))
    );
    assert_eq!(
        classify_markdown_link("file:", options),
        LinkClassification::Inert {
            address: "file:".to_owned()
        }
    );
}

#[test]
fn b56_a16_markdown_link_paths() {
    let options = unix_options();
    assert_eq!(
        classify_markdown_link("docs/guide.md", options),
        LinkClassification::Path(expected_path("docs/guide.md", None, ""))
    );
    assert_eq!(
        classify_markdown_link("guide.md", options),
        LinkClassification::Path(expected_path("guide.md", None, ""))
    );
    assert_eq!(
        classify_markdown_link("Makefile", options),
        LinkClassification::Path(expected_path("Makefile", None, ""))
    );
    assert_eq!(
        classify_markdown_link("Makefile:3", options),
        LinkClassification::Path(expected_path("Makefile", Some(3), ":3"))
    );
    assert_eq!(
        classify_markdown_link("my docs/my file.md#L4", options),
        LinkClassification::Path(expected_path("my docs/my file.md", Some(4), "#L4"))
    );
    assert_eq!(
        classify_markdown_link("docs/guide", options),
        LinkClassification::Path(expected_path("docs/guide", None, ""))
    );
    assert_eq!(
        classify_markdown_link("src/a?x=1", options),
        LinkClassification::Inert {
            address: "src/a?x=1".to_owned()
        }
    );
    assert_eq!(
        classify_markdown_link("src/.../a.rs", options),
        LinkClassification::Inert {
            address: "src/.../a.rs".to_owned()
        }
    );
    assert_eq!(
        classify_markdown_link("src/a#heading", options),
        LinkClassification::Inert {
            address: "src/a#heading".to_owned()
        }
    );
}

#[test]
fn b57_line_target_forms() {
    assert_eq!(split_line_target("a.rs:12"), ("a.rs", Some(12), ":12"));
    assert_eq!(split_line_target("a.rs:12:3"), ("a.rs", Some(12), ":12:3"));
    assert_eq!(
        split_line_target("a.rs:12-20"),
        ("a.rs", Some(12), ":12-20")
    );
    assert_eq!(
        split_line_target("a.rs:12:3-20:5"),
        ("a.rs", Some(12), ":12:3-20:5")
    );
    assert_eq!(split_line_target("a.rs#L12"), ("a.rs", Some(12), "#L12"));
    assert_eq!(
        split_line_target("a.rs#L12-L20"),
        ("a.rs", Some(12), "#L12-L20")
    );
    assert_eq!(
        split_line_target("a.rs#L12C5"),
        ("a.rs", Some(12), "#L12C5")
    );
    assert_eq!(
        split_line_target("a.rs#L12C5-L14C2"),
        ("a.rs", Some(12), "#L12C5-L14C2")
    );
    assert_eq!(
        split_line_target("a.rs#L12-L14C2"),
        ("a.rs", Some(12), "#L12-L14C2")
    );
    assert_eq!(
        split_line_target("a.rs#L12C5-L14"),
        ("a.rs", Some(12), "#L12C5-L14")
    );
}

#[test]
fn b57_line_target_rejections_and_windows_drives() {
    for raw in [
        "a.rs:0",
        "a.rs:0:5",
        "a.rs#L0",
        "a.rs:999999999999",
        "a.rs#L999999999999",
        "C:\\work\\a.rs",
        "C:/work/a.rs",
        "C:",
        "C:12",
        "#L12",
        "a.rs#section",
        "a.rs::12",
    ] {
        assert_eq!(
            split_line_target(raw),
            (raw, None, ""),
            "expected no line target for {raw}"
        );
    }
    assert_eq!(
        split_line_target("C:\\work\\a.rs#L12C5-L14C2"),
        ("C:\\work\\a.rs", Some(12), "#L12C5-L14C2")
    );
}

#[test]
fn b53_a16_plain_text_absolute_paths() {
    let options = unix_options();
    assert_eq!(
        scan_plain_text("Open /tmp/report.md.", options),
        vec![
            PlainTextPiece::Text("Open ".to_owned()),
            PlainTextPiece::Path(expected_path("/tmp/report.md", None, "")),
            PlainTextPiece::Text(".".to_owned()),
        ]
    );
    assert_eq!(
        scan_plain_text("See (/home/u/a.rs:12), café 日本.", options),
        vec![
            PlainTextPiece::Text("See (".to_owned()),
            PlainTextPiece::Path(expected_path("/home/u/a.rs", Some(12), ":12")),
            PlainTextPiece::Text("), café 日本.".to_owned()),
        ]
    );
    let skipped = "No /tmp/notes or /unknown/a.rs or src/main.rs or //tmp/a.rs";
    assert_eq!(
        scan_plain_text(skipped, options),
        vec![PlainTextPiece::Text(skipped.to_owned())]
    );
    assert_eq!(
        scan_plain_text("p=/tmp/café.rs; done", options),
        vec![
            PlainTextPiece::Text("p=".to_owned()),
            PlainTextPiece::Path(expected_path("/tmp/café.rs", None, "")),
            PlainTextPiece::Text("; done".to_owned()),
        ]
    );
}

#[test]
fn b54_windows_drive_option() {
    let unix = unix_options();
    let win = windows_options();
    let drive_path = "C:\\work\\main.rs:12";
    assert_eq!(parse_inline_code_path(drive_path, unix), None);
    assert_eq!(
        parse_inline_code_path(drive_path, win),
        Some(expected_path("C:\\work\\main.rs", Some(12), ":12"))
    );
    assert_eq!(parse_inline_code_path("C:\\", win), None);
    assert_eq!(
        classify_markdown_link("C:\\work\\main.rs", unix),
        LinkClassification::PlainText
    );
    assert_eq!(
        classify_markdown_link(drive_path, unix),
        LinkClassification::PlainText
    );
    assert_eq!(
        classify_markdown_link("C:\\work\\main.rs", win),
        LinkClassification::Path(expected_path("C:\\work\\main.rs", None, ""))
    );
    assert_eq!(
        classify_markdown_link("C:\\", win),
        LinkClassification::Inert {
            address: "C:\\".to_owned()
        }
    );
    let sentence = format!("See ({drive_path}), ok.");
    assert_eq!(
        scan_plain_text(&sentence, unix),
        vec![PlainTextPiece::Text(sentence.clone())]
    );
    assert_eq!(
        scan_plain_text(&sentence, win),
        vec![
            PlainTextPiece::Text("See (".to_owned()),
            PlainTextPiece::Path(expected_path("C:\\work\\main.rs", Some(12), ":12")),
            PlainTextPiece::Text("), ok.".to_owned()),
        ]
    );
}

#[test]
fn b58_words_look_like_path_checks() {
    let options = unix_options();
    for path_words in [
        "src/main.rs",
        "src/main.rs:12",
        "./notes",
        "Makefile:3",
        "Makefile",
        "/tmp/report.md",
        "guide.md",
    ] {
        assert!(
            words_look_like_path(path_words, options),
            "expected path words for {path_words}"
        );
    }
    for prose in [
        "the guide",
        "Read the guide",
        "click here",
        "docs",
        "open file",
        "yes/no",
        "https://example.com",
        "example.com:8080",
        "1.2.3",
        "$HOME/a.txt",
        "",
    ] {
        assert!(
            !words_look_like_path(prose, options),
            "expected prose words for {prose}"
        );
    }
}

#[test]
fn b50_b52_b55_f1_control_chars_and_obfuscated_schemes() {
    let options = unix_options();
    for blocked in [
        " JavaScript:alert(1)",
        "java\tscript:alert(1)",
        "java\nscript:alert(1)",
        "java script:alert(1)",
        "\u{0001}javascript:alert(1)",
        "\u{0001}data:text/html,hi",
        "da\tta:text/html,hi",
        "java\tscript:alert(1)//x",
        "vbscript:msgbox(1)",
        "https://example.com/a\tb",
        "https://example.com/a b",
        "https://example.com/a\"b",
        "\u{0001}https://example.com/ok",
    ] {
        assert_eq!(
            classify_markdown_link(blocked, options),
            LinkClassification::PlainText,
            "expected plain text for {blocked:?}"
        );
    }
    assert_eq!(
        parse_inline_code_path("java\u{0001}script:foo/bar.rs", options),
        None
    );
    assert_eq!(
        parse_inline_code_path("src/main\u{0001}.rs:12", options),
        None
    );
    assert_eq!(
        scan_plain_text("See https://example.com/ok\u{0001}tail", options),
        vec![
            PlainTextPiece::Text("See ".to_owned()),
            PlainTextPiece::WebLink("https://example.com/ok".to_owned()),
            PlainTextPiece::Text("\u{0001}tail".to_owned()),
        ]
    );
    assert_eq!(
        scan_plain_text("See https://example.com/a\"b", options),
        vec![
            PlainTextPiece::Text("See ".to_owned()),
            PlainTextPiece::WebLink("https://example.com/a".to_owned()),
            PlainTextPiece::Text("\"b".to_owned()),
        ]
    );
}

#[test]
fn b52_b54_f5_known_file_names_case_sensitive() {
    let options = unix_options();
    assert_eq!(
        classify_markdown_link("news:123", options),
        LinkClassification::PlainText
    );
    for rejected in ["todo:1", "version:2", "build:42", "news:123"] {
        assert_eq!(
            parse_inline_code_path(rejected, options),
            None,
            "expected None for {rejected}"
        );
    }
    let sentence = "Open /app/build now.";
    assert_eq!(
        scan_plain_text(sentence, options),
        vec![PlainTextPiece::Text(sentence.to_owned())]
    );
    assert_eq!(
        parse_inline_code_path("BUILD:42", options),
        Some(expected_path("BUILD", Some(42), ":42"))
    );
    assert_eq!(
        parse_inline_code_path("makefile:3", options),
        Some(expected_path("makefile", Some(3), ":3"))
    );
}

#[test]
fn b50_b51_b52_b55_r2_f1_r2_f3_invisible_format_and_unsafe_web_chars() {
    let options = unix_options();
    for blocked in [
        "\u{0000}javascript:alert(1)",
        "\u{007F}javascript:alert(1)",
        "\u{0085}javascript:alert(1)",
        "\u{200B}javascript:alert(1)",
        "\u{200B}data:text/html,hi",
        "\u{FEFF}javascript:alert(1)",
        "\u{FEFF}data:text/html,hi",
        "\u{202E}javascript:alert(1)",
        "\u{202E}data:text/html,hi",
        "\u{2066}javascript:alert(1)",
        "java\u{200B}script:alert(1)//x",
        "https://evil.com/\u{202E}moc.efas",
        "https://evil.com/\u{2066}safe",
        "JAVASCRIPT:",
        "JAVASCRIPT:alert(1)",
        "\u{0000}https://x",
        "https://example.com/a<b",
        "https://example.com/a>b",
        "https://example.com/a`b",
    ] {
        assert_eq!(
            classify_markdown_link(blocked, options),
            LinkClassification::PlainText,
            "expected plain text for {blocked:?}"
        );
    }
    for bad_code in [
        "java\u{200B}script:foo/bar.rs",
        "src/\u{FEFF}main.rs:12",
        "src/\u{202E}main.rs:12",
        "src/\u{2066}main.rs:12",
        "src/a<b.rs",
        "src/a>b.rs",
        "src/a`b.rs",
    ] {
        assert_eq!(
            parse_inline_code_path(bad_code, options),
            None,
            "expected None for {bad_code:?}"
        );
    }
    assert_eq!(
        scan_plain_text("See https://example.com/a<b", options),
        vec![
            PlainTextPiece::Text("See ".to_owned()),
            PlainTextPiece::WebLink("https://example.com/a".to_owned()),
            PlainTextPiece::Text("<b".to_owned()),
        ]
    );
    assert_eq!(
        scan_plain_text("See https://example.com/a>b", options),
        vec![
            PlainTextPiece::Text("See ".to_owned()),
            PlainTextPiece::WebLink("https://example.com/a".to_owned()),
            PlainTextPiece::Text(">b".to_owned()),
        ]
    );
    assert_eq!(
        scan_plain_text("See https://example.com/a`b", options),
        vec![
            PlainTextPiece::Text("See ".to_owned()),
            PlainTextPiece::WebLink("https://example.com/a".to_owned()),
            PlainTextPiece::Text("`b".to_owned()),
        ]
    );
    assert_eq!(
        scan_plain_text("See https://evil.com/ok\u{202E}moc.efas", options),
        vec![
            PlainTextPiece::Text("See ".to_owned()),
            PlainTextPiece::WebLink("https://evil.com/ok".to_owned()),
            PlainTextPiece::Text("\u{202E}moc.efas".to_owned()),
        ]
    );
}

#[test]
fn b56_b57_r2_f2_spaced_filenames_with_line_targets_stay_paths() {
    let options = unix_options();
    assert_eq!(
        classify_markdown_link("my guide.md:12", options),
        LinkClassification::Path(expected_path("my guide.md", Some(12), ":12"))
    );
    assert_eq!(
        classify_markdown_link("release notes.txt:5", options),
        LinkClassification::Path(expected_path("release notes.txt", Some(5), ":5"))
    );
    assert_eq!(
        classify_markdown_link("my report.md:12-20", options),
        LinkClassification::Path(expected_path("my report.md", Some(12), ":12-20"))
    );
    assert_eq!(
        classify_markdown_link("java script:12", options),
        LinkClassification::PlainText
    );
    assert_eq!(
        classify_markdown_link("java script:alert(1)", options),
        LinkClassification::PlainText
    );
}
