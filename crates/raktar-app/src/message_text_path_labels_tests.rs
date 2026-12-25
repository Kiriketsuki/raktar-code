use super::{PathLabelInput, compute_path_labels, normalized_path_segments, path_file_name};

fn path_ref(path: &str, line_suffix: &str) -> PathLabelInput {
    PathLabelInput {
        path: path.to_string(),
        line_suffix: line_suffix.to_string(),
        custom_words: None,
    }
}

fn custom_ref(path: &str, line_suffix: &str, words: &str) -> PathLabelInput {
    PathLabelInput {
        path: path.to_string(),
        line_suffix: line_suffix.to_string(),
        custom_words: Some(words.to_string()),
    }
}

#[test]
fn b58_a16_single_path_shows_file_name_and_line_suffix() {
    let inputs = [
        path_ref("src/main.rs", ":12"),
        path_ref("./notes", ""),
        path_ref("Makefile", ":3"),
        path_ref("/tmp/report.md", ""),
        path_ref("src/main.rs", "#L12-L20"),
    ];
    let labels = compute_path_labels(&inputs);
    assert_eq!(
        labels,
        vec![
            "main.rs:12",
            "notes",
            "Makefile:3",
            "report.md",
            "main.rs#L12-L20",
        ]
    );
}

#[test]
fn b58_a16_custom_words_are_kept_unchanged() {
    let inputs = [
        custom_ref("docs/guide.md", "", "Read the guide"),
        custom_ref("docs/other.md", ":4", "See section four"),
        custom_ref("docs/blank.md", "", ""),
    ];
    let labels = compute_path_labels(&inputs);
    assert_eq!(labels, vec!["Read the guide", "See section four", ""]);
}

#[test]
fn b58_a16_two_folders_same_file_name_show_folder_part() {
    let inputs = [path_ref("a/main.rs", ""), path_ref("b/main.rs", "")];
    let labels = compute_path_labels(&inputs);
    assert_eq!(labels, vec!["a/main.rs", "b/main.rs"]);
}

#[test]
fn b58_shortest_distinguishing_folder_suffix() {
    let deep = [
        path_ref("crates/app/src/lib.rs", ":5"),
        path_ref("crates/core/src/lib.rs", ":9"),
    ];
    assert_eq!(
        compute_path_labels(&deep),
        vec!["app/src/lib.rs:5", "core/src/lib.rs:9"]
    );

    let asymmetric = [
        path_ref("src/lib.rs", ""),
        path_ref("crates/app/src/lib.rs", ""),
    ];
    assert_eq!(
        compute_path_labels(&asymmetric),
        vec!["src/lib.rs", "app/src/lib.rs"]
    );

    let bare_and_nested = [path_ref("lib.rs", ""), path_ref("src/lib.rs", "")];
    assert_eq!(
        compute_path_labels(&bare_and_nested),
        vec!["lib.rs", "src/lib.rs"]
    );
}

#[test]
fn b58_three_files_same_name_disambiguate_pairwise() {
    let inputs = [
        path_ref("crates/a/src/lib.rs", ""),
        path_ref("crates/b/src/lib.rs", ""),
        path_ref("other/lib.rs", ""),
    ];
    assert_eq!(
        compute_path_labels(&inputs),
        vec!["a/src/lib.rs", "b/src/lib.rs", "other/lib.rs"]
    );

    let chain = [
        path_ref("lib.rs", ""),
        path_ref("src/lib.rs", ""),
        path_ref("app/src/lib.rs", ""),
    ];
    assert_eq!(
        compute_path_labels(&chain),
        vec!["lib.rs", "src/lib.rs", "app/src/lib.rs"]
    );
}

#[test]
fn b58_windows_paths_normalize_and_disambiguate_with_slashes() {
    let same_drive = [
        path_ref(r"C:\work\a\main.rs", ""),
        path_ref(r"C:\work\b\main.rs", ""),
    ];
    assert_eq!(
        compute_path_labels(&same_drive),
        vec!["a/main.rs", "b/main.rs"]
    );

    let different_drives = [path_ref(r"C:\a\main.rs", ""), path_ref(r"D:\a\main.rs", "")];
    assert_eq!(
        compute_path_labels(&different_drives),
        vec!["C:/a/main.rs", "D:/a/main.rs"]
    );
}

#[test]
fn b58_same_file_multiple_times_adds_no_folder_part() {
    let inputs = [
        path_ref("src/main.rs", ":12"),
        path_ref("src/main.rs", ":30"),
        path_ref("./src/main.rs", ""),
        path_ref(r"src\main.rs", ""),
        path_ref("src/main.rs/", ""),
    ];
    let labels = compute_path_labels(&inputs);
    assert_eq!(
        labels,
        vec!["main.rs:12", "main.rs:30", "main.rs", "main.rs", "main.rs"]
    );
}

#[test]
fn b58_home_marker_root_and_relative_paths_stay_distinct() {
    let home_and_root = [path_ref("~/a/main.rs", ""), path_ref("/a/main.rs", "")];
    assert_eq!(
        compute_path_labels(&home_and_root),
        vec!["~/a/main.rs", "/a/main.rs"]
    );

    let parent_and_child = [path_ref("../a/main.rs", ""), path_ref("a/main.rs", "")];
    assert_eq!(
        compute_path_labels(&parent_and_child),
        vec!["../a/main.rs", "a/main.rs"]
    );

    let root_and_relative = [path_ref("/a/main.rs", ""), path_ref("a/main.rs", "")];
    assert_eq!(
        compute_path_labels(&root_and_relative),
        vec!["/a/main.rs", "a/main.rs"]
    );
}

#[test]
fn b58_custom_words_still_disambiguate_other_reference() {
    let inputs = [
        custom_ref("docs/guide.md", "", "Read the guide"),
        path_ref("other/guide.md", ""),
    ];
    let labels = compute_path_labels(&inputs);
    assert_eq!(labels, vec!["Read the guide", "other/guide.md"]);
}

#[test]
fn b58_different_file_names_do_not_disambiguate() {
    let inputs = [path_ref("a/one.rs", ""), path_ref("b/two.rs", "")];
    let labels = compute_path_labels(&inputs);
    assert_eq!(labels, vec!["one.rs", "two.rs"]);
}

#[test]
fn b58_mixed_collision_groups_and_repeated_colliding_file() {
    let inputs = [
        path_ref("a/main.rs", ":1"),
        path_ref("a/main.rs", ":2"),
        path_ref("b/main.rs", ":3"),
        path_ref("c/other.rs", ""),
    ];
    let labels = compute_path_labels(&inputs);
    assert_eq!(
        labels,
        vec!["a/main.rs:1", "a/main.rs:2", "b/main.rs:3", "other.rs"]
    );
}

#[test]
fn b58_leading_slash_collision_with_distinct_parent_folders() {
    let both_rooted = [path_ref("/a/main.rs", ""), path_ref("/b/main.rs", "")];
    assert_eq!(
        compute_path_labels(&both_rooted),
        vec!["a/main.rs", "b/main.rs"]
    );

    let root_file_and_nested = [path_ref("/lib.rs", ""), path_ref("src/lib.rs", "")];
    assert_eq!(
        compute_path_labels(&root_file_and_nested),
        vec!["/lib.rs", "src/lib.rs"]
    );
}

#[test]
fn b58_same_root_file_with_leading_dot_slash_is_not_duplicated() {
    let inputs = [path_ref("/./a/main.rs", ""), path_ref("/a/main.rs", "")];
    let labels = compute_path_labels(&inputs);
    assert_eq!(labels, vec!["main.rs", "main.rs"]);
}

#[test]
fn b58_empty_and_degenerate_inputs_do_not_panic() {
    assert!(compute_path_labels(&[]).is_empty());

    assert_eq!(compute_path_labels(&[path_ref("", "")]), vec![""]);
    assert_eq!(compute_path_labels(&[path_ref("", ":1")]), vec![":1"]);
    assert_eq!(compute_path_labels(&[path_ref("/", "")]), vec![""]);
    assert_eq!(compute_path_labels(&[path_ref("///", "")]), vec![""]);
    assert_eq!(compute_path_labels(&[path_ref(r"\\", "")]), vec![""]);
    assert_eq!(compute_path_labels(&[path_ref(r"C:\", "")]), vec!["C:"]);
    assert_eq!(compute_path_labels(&[path_ref(".", "")]), vec!["."]);
    assert_eq!(compute_path_labels(&[path_ref("./", "")]), vec!["."]);

    let root_and_empty = [path_ref("", ""), path_ref("/", "")];
    assert_eq!(compute_path_labels(&root_and_empty), vec!["", "/"]);
}

#[test]
fn b58_path_file_name_handles_separators_and_edge_cases() {
    assert_eq!(path_file_name("src/main.rs"), "main.rs");
    assert_eq!(path_file_name(r"C:\work\a\lib.rs"), "lib.rs");
    assert_eq!(path_file_name("/tmp/report.md"), "report.md");
    assert_eq!(path_file_name("./notes"), "notes");
    assert_eq!(path_file_name("lib.rs"), "lib.rs");
    assert_eq!(path_file_name("src/dir/"), "dir");
    assert_eq!(path_file_name(r"src/dir\\"), "dir");
    assert_eq!(path_file_name(r"a/b\c/file.txt"), "file.txt");
    assert_eq!(path_file_name(""), "");
    assert_eq!(path_file_name("/"), "");
    assert_eq!(path_file_name(r"\\"), "");
    assert_eq!(path_file_name(r"///\/"), "");
}

#[test]
fn b58_normalized_path_segments_preserves_parent_drive_and_home() {
    let empty: Vec<String> = Vec::new();
    assert_eq!(normalized_path_segments(""), empty);
    assert_eq!(normalized_path_segments("/"), empty);
    assert_eq!(normalized_path_segments(r"\\"), empty);
    assert_eq!(normalized_path_segments("."), vec!["."]);
    assert_eq!(normalized_path_segments("./"), vec!["."]);
    assert_eq!(
        normalized_path_segments("././src/main.rs"),
        vec!["src", "main.rs"]
    );
    assert_eq!(
        normalized_path_segments(r".\src\main.rs/"),
        vec!["src", "main.rs"]
    );
    assert_eq!(
        normalized_path_segments("src//main.rs"),
        vec!["src", "main.rs"]
    );
    assert_eq!(
        normalized_path_segments("./../a/main.rs"),
        vec!["..", "a", "main.rs"]
    );
    assert_eq!(
        normalized_path_segments(r"C:\work\a\main.rs"),
        vec!["C:", "work", "a", "main.rs"]
    );
    assert_eq!(
        normalized_path_segments("~/a/main.rs"),
        vec!["~", "a", "main.rs"]
    );
    assert_eq!(normalized_path_segments("/a/main.rs"), vec!["a", "main.rs"]);
    assert_ne!(
        normalized_path_segments("~/a/main.rs"),
        normalized_path_segments("/a/main.rs")
    );
}
