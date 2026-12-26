use std::path::Path;

use super::super::file_paths::{HostPathForm, classify_path};
#[cfg(windows)]
use super::super::file_paths::{classify_resolved_path, host_path_is_within, relative_parts};
#[cfg(not(windows))]
use super::super::file_paths::{
    path_is_same, path_is_strictly_within, path_is_within, relative_path_from_root,
};
#[cfg(windows)]
use super::rules::expand_home_marker;
use super::rules::{
    FileReadReason, RelativeResolution, classify_relative_resolution, plan_request_paths,
};

#[cfg(not(windows))]
const UNIX_PR_TABLE_REQUEST_CASES: [(&str, &str); 28] = [
    ("/tmp/project", "//tmp/project/control.txt"),
    ("/", "//server/share/a.md"),
    ("/", "//tmp/project/control.txt"),
    ("/tmp/project", "///tmp/project/control.txt"),
    ("/", r"/\server/share/a.md"),
    ("/tmp/project", r"\\tmp\project\control.txt"),
    (r"\/..", "//tmp/project/control.txt"),
    (r"\\server\share/..", "//tmp/project/control.txt"),
    (r"/\/..", r"/\/../tmp/project/control.txt"),
    ("//", "//tmp/project/control.txt"),
    ("//..", "//tmp/project/control.txt"),
    ("//server", "//server/share/a.md"),
    ("///tmp/project", "//tmp/project/control.txt"),
    ("///tmp/project", "///tmp/project/control.txt"),
    ("//tmp/project", "///tmp/project/control.txt"),
    ("//server/share/project", "///server/share/project/a.md"),
    ("//../tmp/project", "//tmp/project/control.txt"),
    ("//../tmp/project", "//../tmp/project/control.txt"),
    ("//./tmp/project", "//tmp/project/control.txt"),
    ("//./tmp/project", "//./tmp/project/control.txt"),
    ("//tmp/project", "//./tmp/project/control.txt"),
    ("//tmp/project", "//../tmp/project/control.txt"),
    ("//?/tmp/project", "//?/tmp/project/control.txt"),
    (
        "//other/share/../../tmp/project",
        "//tmp/project/control.txt",
    ),
    (
        "//server/share/project",
        "//other/share/../../server/share/project/a.md",
    ),
    (
        "//server/share/project",
        "//server/share/project/../../share/project/a.md",
    ),
    (
        "//server/share/project",
        "//server/share/project/../../project/a.md",
    ),
    ("//server/share/..", "//server/share/a.md"),
];

#[cfg(not(windows))]
const UNIX_PR_TABLE_LINK_CASES: [(&str, &str); 4] = [
    ("/tmp/project", "//./tmp/project/a.md"),
    ("/tmp/project", "//tmp//project/a.md"),
    ("/", "//server"),
    ("/", "//?/UNC/server/share/a.md"),
];

#[cfg(windows)]
const WINDOWS_PR_TABLE_REQUEST_CASES: [(&str, &str); 16] = [
    (r"\\", "///Windows/win.ini"),
    ("//", "///Windows/win.ini"),
    (r"\\..", r"\\\Windows\win.ini"),
    (r"\\server", r"\\server\share\a.md"),
    (r"\\server\share\project", r"\other\secret.txt"),
    (r"\\server\share\project", "/other/secret.txt"),
    (r"\\server\share\project", r"\project\..\other\secret.txt"),
    (
        r"\\server\share\project",
        r"\\server\share\project\..\other\a.md",
    ),
    (
        r"\\?\UNC\server\share\project",
        r"\\?\UNC\server\share\project\..\other\secret.txt",
    ),
    (
        r"\\?\UNC\server\share\project",
        r"\project\..\other\secret.txt",
    ),
    (
        r"\\server\share\project",
        r"\\server\share\project\Z:secret.txt",
    ),
    (
        r"\\server\share\project",
        r"\\server\share\project\C:secret.txt",
    ),
    (
        r"\\server\share\project",
        r"\\server\share\project\C:\Windows\win.ini",
    ),
    (r"\\server\share\C:\project", r"\other\secret.txt"),
    (r"D:\work\project", r"sub\Z:secret.txt"),
    (r"D:\work\project", r"sub\C:secret.txt"),
];

#[cfg(windows)]
const WINDOWS_NT_PREFIX_CASES: [(&str, &str); 12] = [
    (r"\proj", r"\??\UNC\server\share\secret.txt"),
    ("proj", r"\??\UNC\server\share\secret.txt"),
    (".", r"\??\UNC\server\share\secret.txt"),
    (r"C:\proj", r"\??\UNC\server\share\secret.txt"),
    (r"\proj", "/??/UNC/server/share/secret.txt"),
    ("proj", "/??/UNC/server/share/secret.txt"),
    (".", "/??/UNC/server/share/secret.txt"),
    (r"C:\proj", "/??/UNC/server/share/secret.txt"),
    (r"\proj", r"\??\C:\proj\a.txt"),
    ("proj", r"\??\C:\proj\a.txt"),
    (".", r"\??\C:\proj\a.txt"),
    (r"C:\proj", r"\??\C:\proj\a.txt"),
];

#[cfg(windows)]
const WINDOWS_PR_TABLE_VERBATIM_LINK_CASES: [(&str, &str); 5] = [
    (
        r"\\?\UNC\server\share\project",
        r"\\?\UNC\server\share\outside\..\project\a.md",
    ),
    (
        r"\\?\C:\work\project",
        r"\\?\C:\work\project\..\outside\a.md",
    ),
    (r"\\?\C:", r"\\?\C:\other\a.md"),
    (r"\\?\C:\work\project", r"\\?\C:"),
    (r"\\?\C:\work\project", "//?/C:/work/project/a.md"),
];

// Area 16, A20, A21, A25, B58, B60, E7 (row 16-A20-03).
#[cfg(not(windows))]
#[test]
fn area_16_b58_b60_e7_16_a20_03_unix_invalid_double_slash_never_matches_local() {
    let invalid_paths = [
        "//./tmp/project/a.md",
        "//tmp//project/a.md",
        "//server",
        "//?/UNC/server/share/a.md",
        "//./tmp/project",
        "//tmp//project",
    ];
    let bases = [
        Path::new("/tmp/project"),
        Path::new("/"),
        Path::new("//tmp/project"),
    ];
    for text in invalid_paths {
        assert_eq!(classify_path(text), HostPathForm::Invalid, "{text}");
        let path = Path::new(text);
        assert!(!path_is_same(path, path), "{text}");
        for base in bases {
            assert!(!path_is_within(path, base), "{text} in {base:?}");
            assert!(!path_is_strictly_within(path, base), "{text} in {base:?}");
            assert!(!path_is_same(path, base), "{text} == {base:?}");
            assert_eq!(relative_path_from_root(base, path), None, "{text}");
        }
    }
    for (folder, resolved) in UNIX_PR_TABLE_LINK_CASES {
        assert_eq!(
            classify_relative_resolution(Path::new(resolved), Path::new(folder)),
            RelativeResolution::OutsideNetwork,
            "{resolved} vs {folder}"
        );
    }
}

// Area 16, A20, B58, B59, B60, E6, E7 (row 16-A20-03).
#[cfg(windows)]
#[test]
fn area_16_b58_b59_b60_e6_16_a20_03_windows_verbatim_unc_requests_are_invalid() {
    for text in [
        r"\\?\UNC\server\share\project",
        r"\\?\UNC\server\share\project\..\other\secret.txt",
        r"\\?\C:\work\project",
        r"\\.\pipe\a",
        r"\\.\share\a",
        r"\\..\share\a",
        r"\\server\..\a",
        r"\\server\share\project\..\..\other\a.md",
    ] {
        assert_eq!(classify_path(text), HostPathForm::Invalid, "{text}");
    }
    let failure = plan_request_paths(
        r"\\server\share\project",
        r"\\?\UNC\server\share\project\a.md",
        None,
    )
    .expect_err("verbatim UNC file path must fail");
    assert_eq!(failure.reason, FileReadReason::PathOutsideFolder);
    assert_eq!(
        classify_relative_resolution(
            Path::new(r"\\?\UNC\server\share\project\..\other\a.md"),
            Path::new(r"\\?\UNC\server\share\project"),
        ),
        RelativeResolution::OutsideNetwork
    );
}

// Area 16, A20, B58, B59, B63, E6, E7 (row 16-A20-03).
#[cfg(not(windows))]
#[test]
fn area_16_b58_b59_e6_16_a20_03_classifier_covers_all_unix_pr_table_cases() {
    for (folder, file) in UNIX_PR_TABLE_REQUEST_CASES {
        let folder_form = classify_path(folder);
        let file_form = classify_path(file);
        assert!(
            matches!(folder_form, HostPathForm::Invalid)
                || matches!(file_form, HostPathForm::Invalid)
                || !matches!(folder_form, HostPathForm::Network { .. })
                || !matches!(file_form, HostPathForm::Network { .. }),
            "unexpected form pair for ({folder}, {file}): {folder_form:?} vs {file_form:?}"
        );
        let failure = plan_request_paths(folder, file, None)
            .expect_err("every unix PR table request case must fail");
        assert_eq!(failure.reason, FileReadReason::PathOutsideFolder);
    }
    let home_failure = plan_request_paths(
        "/tmp/project",
        "~/control.txt",
        Some(Path::new("//tmp/project")),
    )
    .expect_err("network home marker against local folder must fail");
    assert_eq!(home_failure.reason, FileReadReason::PathOutsideFolder);
    let sibling_failure = plan_request_paths(
        "//server/share/project",
        "//server/share/project/../other/a.md",
        None,
    )
    .expect_err("network sibling escape must fail");
    assert_eq!(sibling_failure.reason, FileReadReason::PathOutsideFolder);
    for (folder, resolved) in UNIX_PR_TABLE_LINK_CASES {
        assert_eq!(classify_path(resolved), HostPathForm::Invalid);
        assert_eq!(
            classify_relative_resolution(Path::new(resolved), Path::new(folder)),
            RelativeResolution::OutsideNetwork
        );
    }
}

// Area 16, A20, B58, B59, B63, E6 (row 16-A20-03).
#[cfg(windows)]
#[test]
fn area_16_b58_b59_b63_e6_16_a20_03_classifier_covers_all_windows_pr_table_cases() {
    for (folder, file) in WINDOWS_PR_TABLE_REQUEST_CASES {
        let folder_form = classify_path(folder);
        let file_form = classify_path(file);
        assert!(
            !host_path_is_within(&file_form, &folder_form),
            "PR table case must not match folder: ({folder}, {file})"
        );
        let failure = plan_request_paths(folder, file, None)
            .expect_err("every windows PR table request case must fail");
        assert_eq!(failure.reason, FileReadReason::PathOutsideFolder);
    }
    let verbatim_file = plan_request_paths(
        r"\\server\share\project",
        r"\\?\UNC\server\share\project\a.md",
        None,
    )
    .expect_err("verbatim UNC file must fail");
    assert_eq!(verbatim_file.reason, FileReadReason::PathOutsideFolder);
    for (folder, resolved) in WINDOWS_PR_TABLE_VERBATIM_LINK_CASES {
        assert_eq!(
            classify_relative_resolution(Path::new(resolved), Path::new(folder)),
            RelativeResolution::OutsideNetwork,
            "{resolved} vs {folder}"
        );
    }
}

// Area 16, A20, B26, B59, E6 (row 16-A20-03).
#[cfg(windows)]
#[test]
fn area_16_b26_b59_e6_16_a20_03_windows_drive_prefix_segments_are_invalid() {
    for text in [
        r"\\server\share\project\Z:secret.txt",
        r"\\server\share\project\C:secret.txt",
        r"\\server\share\project\C:\Windows\win.ini",
        r"\\server\share\C:\project",
        r"sub\Z:secret.txt",
        r"sub\C:secret.txt",
        r"Z:secret.txt",
    ] {
        assert_eq!(classify_path(text), HostPathForm::Invalid, "{text}");
    }
    assert!(relative_parts(Path::new(r"sub\Z:secret.txt")).is_none());
    let home_failure = expand_home_marker("~/Z:secret.txt", Some(Path::new(r"C:\home\person")))
        .expect_err("drive-prefixed home segment must fail");
    assert_eq!(home_failure.reason, FileReadReason::PathOutsideFolder);
}

// Area 16, A20, A21, A25, B60, E7 (row 16-A20-03).
#[cfg(windows)]
#[test]
fn area_16_b60_e7_16_a20_03_windows_non_canonical_verbatim_resolved_paths_fail() {
    for (folder, resolved) in WINDOWS_PR_TABLE_VERBATIM_LINK_CASES {
        assert_eq!(
            classify_relative_resolution(Path::new(resolved), Path::new(folder)),
            RelativeResolution::OutsideNetwork,
            "{resolved} vs {folder}"
        );
    }
    let extra_invalid = [
        (
            r"\\?\C:\work\project",
            r"\\?\GLOBALROOT\Device\HarddiskVolume1\work\project\a.md",
        ),
        (r"\\?\C:\work\project", r"\\.\C:\work\project\a.md"),
        (
            r"\\?\C:\work\project",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\work\project\a.md",
        ),
        (r"\\?\UNC\server\share\project", r"\\?\UNC\server"),
    ];
    for (folder, resolved) in extra_invalid {
        assert_eq!(
            classify_resolved_path(Path::new(resolved)),
            HostPathForm::Invalid,
            "{resolved}"
        );
        assert_eq!(
            classify_relative_resolution(Path::new(resolved), Path::new(folder)),
            RelativeResolution::OutsideNetwork,
            "{resolved} vs {folder}"
        );
    }
    assert_eq!(
        classify_relative_resolution(
            Path::new(r"\\?\C:\work\project\a.md"),
            Path::new(r"\\?\C:\work\project"),
        ),
        RelativeResolution::Inside
    );
    assert_eq!(
        classify_relative_resolution(
            Path::new(r"\\?\UNC\server\share\project\a.md"),
            Path::new(r"\\?\UNC\server\share\project"),
        ),
        RelativeResolution::Inside
    );
}

// Area 16, A20, B58, B59, E6 (row 16-A20-03).
#[cfg(windows)]
#[test]
fn area_16_b58_b59_e6_16_a20_03_windows_nt_prefix_and_relative_folders_refused() {
    for (folder, file) in WINDOWS_NT_PREFIX_CASES {
        assert_eq!(classify_path(file), HostPathForm::Invalid, "{file}");
        let failure = plan_request_paths(folder, file, None)
            .expect_err("NT prefix or non-absolute folder must fail");
        assert_eq!(failure.reason, FileReadReason::PathOutsideFolder);
        assert_eq!(failure.resolved_path, None);
    }
}

// Area 16, A20, B59, E6 (row 16-A20-03).
#[test]
fn area_16_b59_e6_16_a20_03_non_absolute_folder_is_refused() {
    for folder in [r"\proj", "proj", "."] {
        let failure = plan_request_paths(folder, "control.txt", None)
            .expect_err("non-absolute folder must fail");
        assert_eq!(failure.reason, FileReadReason::PathOutsideFolder);
        assert_eq!(failure.resolved_path, None);
    }
}
