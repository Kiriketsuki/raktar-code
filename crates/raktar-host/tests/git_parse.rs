use raktar_host::{
    ChangedFile, FileChangeKind, MAX_CONCURRENT_GIT_READS, MAX_GIT_LIST_OUTPUT_BYTES,
    MAX_GIT_SHORT_OUTPUT_BYTES, MAX_PATCH_BYTES, MAX_UNTRACKED_FILE_BYTES, parse_numstat,
    parse_status_paths, patch_change_kind,
};

#[test]
fn b17_b23_git_read_bounds_match_spec_values() {
    assert_eq!(MAX_PATCH_BYTES, 1_048_576);
    assert_eq!(MAX_GIT_LIST_OUTPUT_BYTES, 16_777_216);
    assert_eq!(MAX_GIT_SHORT_OUTPUT_BYTES, 1_000_000);
    assert_eq!(MAX_UNTRACKED_FILE_BYTES, 268_435_456);
    assert_eq!(MAX_CONCURRENT_GIT_READS, 4);
}

#[test]
fn parse_status_paths_reads_status_and_skips_rename_source() {
    let output = "MM edit.txt\0?? new.txt\0RM moved.txt\0old.txt\0";
    let paths = parse_status_paths(output).expect("parse status");
    assert_eq!(paths.len(), 3);
    assert_eq!(paths[0].path, "edit.txt");
    assert!(!paths[0].is_untracked);
    assert_eq!(paths[1].path, "new.txt");
    assert!(paths[1].is_untracked);
    assert_eq!(paths[2].path, "moved.txt");
    assert!(!paths[2].is_untracked);
}

#[test]
fn parse_status_paths_handles_empty_and_malformed_input() {
    assert!(parse_status_paths("").expect("empty status").is_empty());
    assert!(parse_status_paths("M").is_err());
}

#[test]
fn parse_numstat_reads_counts_rename_and_binary() {
    let output = "3\t1\tedit.txt\0-\t-\tbin.dat\0";
    let files = parse_numstat(output).expect("parse numstat");
    assert_eq!(
        files,
        vec![
            ChangedFile {
                path: "edit.txt".to_string(),
                added_lines: 3,
                removed_lines: 1,
            },
            ChangedFile {
                path: "bin.dat".to_string(),
                added_lines: 0,
                removed_lines: 0,
            },
        ]
    );
    let renamed = parse_numstat("2\t1\t\0old.txt\0new.txt\0").expect("parse rename");
    assert_eq!(
        renamed,
        vec![ChangedFile {
            path: "new.txt".to_string(),
            added_lines: 2,
            removed_lines: 1,
        }]
    );
    let untracked = parse_numstat("2\t0\t\0/dev/null\0u.txt\0").expect("parse no-index");
    assert_eq!(untracked[0].path, "u.txt");
    assert_eq!(
        (untracked[0].added_lines, untracked[0].removed_lines),
        (2, 0)
    );
    assert!(parse_numstat("bad\tline\0").is_err());
}

#[test]
fn patch_change_kind_reads_diff_headers() {
    let added = "diff --git a/a.txt b/a.txt\nnew file mode 100644\n--- /dev/null\n+++ b/a.txt\n";
    assert_eq!(patch_change_kind(added), FileChangeKind::Added);
    let deleted =
        "diff --git a/a.txt b/a.txt\ndeleted file mode 100644\n--- a/a.txt\n+++ /dev/null\n";
    assert_eq!(patch_change_kind(deleted), FileChangeKind::Deleted);
    let renamed = "diff --git a/old.txt b/new.txt\nrename from old.txt\nrename to new.txt\n";
    assert_eq!(patch_change_kind(renamed), FileChangeKind::Renamed);
    let changed = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n";
    assert_eq!(patch_change_kind(changed), FileChangeKind::Changed);
}
