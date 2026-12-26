use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use raktar_host::FileIdentity;

use super::super::file_paths::path_is_within;
#[cfg(not(windows))]
use super::super::file_paths::{normalize_lexical, path_is_same};
use super::rules::{
    FileReadReason, MAX_FILE_PATH_CHARS, PostOpenComparison, RelativeResolution, SessionKind,
    check_folder, classify_relative_resolution, compare_post_open, decode_text,
    display_resolved_path, expand_home_marker, file_path_within_limit, is_home_marker,
    is_protected_server_file, is_request_network_path, is_resolved_network_path,
    plan_request_paths, strip_windows_verbatim_prefix,
};
use crate::workspace_folders::AllowedWorkspaceFolders;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempFolder {
    path: PathBuf,
}

impl TempFolder {
    fn new(label: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-server-unit-{label}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp folder");
        Self { path }
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn a5_e1_default_file_read_time_limit_is_ten_seconds() {
    assert_eq!(
        super::FILE_READ_TIME_LIMIT,
        std::time::Duration::from_secs(10)
    );
}

#[test]
fn b58_b60_b62_network_path_classes() {
    for text in [
        r"\\server\share\a.md",
        "//server/share/a.md",
        r"\\?\C:\a.md",
        r"\\.\pipe\a",
    ] {
        assert!(is_request_network_path(text), "{text}");
    }
    assert!(!is_request_network_path(r"C:\a.md"));
    assert!(!is_request_network_path("/home/a.md"));
    assert!(!is_resolved_network_path(r"\\?\C:\a.md"));
    assert!(is_resolved_network_path(r"\\?\UNC\server\share\a.md"));
    assert!(is_resolved_network_path(r"\\server\share\a.md"));
    assert!(is_resolved_network_path("//server/share/a.md"));
    assert!(!is_resolved_network_path("/home/a.md"));
    assert!(!is_resolved_network_path(r"C:\a.md"));
}

#[test]
fn b60_windows_verbatim_prefix_handling() {
    let verbatim = r"\\?\C:\a.md";
    assert_eq!(strip_windows_verbatim_prefix(verbatim), r"C:\a.md");
    let unc = r"\\?\UNC\server\share\a.md";
    assert_eq!(strip_windows_verbatim_prefix(unc), r"\\server\share\a.md");
    let lower_unc = r"\\?\unc\server\share\a.md";
    assert_eq!(
        strip_windows_verbatim_prefix(lower_unc),
        r"\\server\share\a.md"
    );
    assert_eq!(strip_windows_verbatim_prefix(r"C:\a.md"), r"C:\a.md");
    assert_eq!(display_resolved_path(Path::new(verbatim)), r"C:\a.md");
}

#[test]
fn b59_e6_network_path_outside_folder_is_refused() {
    #[cfg(windows)]
    let folder = r"C:\work\project";
    #[cfg(not(windows))]
    let folder = "/work/project";
    for file in [r"\\server\share\a.md", "//server/share/a.md"] {
        let failure = plan_request_paths(folder, file, None).expect_err("network path outside");
        assert_eq!(failure.reason, FileReadReason::PathOutsideFolder);
    }
}

// Area 16, A20, B58, B59, E6 (row 16-A20-03).
#[test]
fn area_16_b58_b59_e6_16_a20_03_network_path_against_local_folder_is_refused() {
    let cases = [
        ("/tmp/project", "//tmp/project/control.txt"),
        ("/", "//server/share/a.md"),
        ("/", "//tmp/project/control.txt"),
        ("/tmp/project", "///tmp/project/control.txt"),
        ("/", r"/\server/share/a.md"),
        ("/tmp/project", r"\\tmp\project\control.txt"),
    ];
    for (folder, file) in cases {
        let failure = plan_request_paths(folder, file, None)
            .expect_err("network path against local folder must fail");
        assert_eq!(failure.reason, FileReadReason::PathOutsideFolder);
        assert_eq!(failure.resolved_path, None);
    }
    let home = Path::new("//tmp/project");
    let home_failure = plan_request_paths("/tmp/project", "~/control.txt", Some(home))
        .expect_err("network home marker against local folder must fail");
    assert_eq!(home_failure.reason, FileReadReason::PathOutsideFolder);
    assert_eq!(home_failure.resolved_path, None);
    #[cfg(windows)]
    let local_folder = r"C:\tmp\project";
    #[cfg(not(windows))]
    let local_folder = "/tmp/project";
    let control =
        plan_request_paths(local_folder, "control.txt", None).expect("local relative path");
    assert!(control.is_relative);
    assert_eq!(control.reply_path, "control.txt");
    assert!(!path_is_within(Path::new("/tmp/project"), Path::new("")));
}

// Area 16, A20, B58, B59, E6 (row 16-A20-03).
#[cfg(not(windows))]
#[test]
fn area_16_b58_b59_e6_16_a20_03_unix_degenerated_network_folders_are_refused() {
    let cases = [
        (r"\/..", "//tmp/project/control.txt"),
        (r"\\server\share/..", "//tmp/project/control.txt"),
        (r"\\server\share/..", "//server/share/a.md"),
        (r"/\/..", r"/\/../tmp/project/control.txt"),
        ("//", "//tmp/project/control.txt"),
        ("//..", "//tmp/project/control.txt"),
        ("//server", "//server/share/a.md"),
    ];
    for (folder, file) in cases {
        let failure = plan_request_paths(folder, file, None)
            .expect_err("degenerated unix network folder must fail");
        assert_eq!(failure.reason, FileReadReason::PathOutsideFolder);
        assert_eq!(failure.resolved_path, None);
    }
    assert!(!path_is_within(
        Path::new("//tmp/project/control.txt"),
        &normalize_lexical(Path::new(r"\/.."))
    ));
}

// Area 16, A20, B58, B59, E6 (row 16-A20-03).
#[cfg(not(windows))]
#[test]
fn area_16_b58_b59_e6_16_a20_03_unix_double_slash_lexical_rules() {
    assert_eq!(
        normalize_lexical(Path::new("//tmp/project/sub/../control.txt")),
        PathBuf::from("//tmp/project/control.txt")
    );
    assert_eq!(
        normalize_lexical(Path::new("//server/share/a.md")),
        PathBuf::from("//server/share/a.md")
    );
    assert_eq!(
        normalize_lexical(Path::new("///tmp/project")),
        PathBuf::from("/tmp/project")
    );
    assert!(path_is_same(
        Path::new("///tmp/project"),
        Path::new("/tmp/project")
    ));
    assert_eq!(normalize_lexical(Path::new("//..")), PathBuf::from("/"));
    assert_eq!(
        normalize_lexical(Path::new("//server/share/..")),
        PathBuf::from("//server/share")
    );
    assert_eq!(
        normalize_lexical(Path::new("//other/share/../../tmp/project")),
        PathBuf::from("//other/share/tmp/project")
    );
}

// Area 16, A20, B58, B59, E6 (row 16-A20-03).
#[cfg(not(windows))]
#[test]
fn area_16_b58_b59_e6_16_a20_03_unix_double_slash_containment_rules() {
    assert!(!path_is_within(
        Path::new("//tmp/project/control.txt"),
        Path::new("/tmp/project")
    ));
    assert!(!path_is_within(
        Path::new("//server/share/a.md"),
        Path::new("/")
    ));
    assert!(path_is_within(
        Path::new("//server/share/project/a.md"),
        Path::new("//server/share/project")
    ));
    assert_eq!(
        classify_relative_resolution(Path::new("//server/share/a.md"), Path::new("/")),
        RelativeResolution::OutsideNetwork
    );
    assert_eq!(
        classify_relative_resolution(
            Path::new("//tmp/project/control.txt"),
            Path::new("/tmp/project")
        ),
        RelativeResolution::OutsideNetwork
    );
}

// Area 16, A20, B58, B59, E6 (row 16-A20-03).
#[cfg(not(windows))]
#[test]
fn area_16_b58_b59_e6_16_a20_03_unix_triple_slash_and_prefix_escapes() {
    let cases = [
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
            "//server/share/project/../../project/a.md",
        ),
        (
            "//server/share/project",
            "//server/share/project/../../share/project/a.md",
        ),
        ("//server/share/..", "//server/share/a.md"),
    ];
    for (folder, file) in cases {
        let failure = plan_request_paths(folder, file, None)
            .expect_err("triple slash or broken unix network prefix must fail");
        assert_eq!(failure.reason, FileReadReason::PathOutsideFolder);
        assert_eq!(failure.resolved_path, None);
    }
    let relative = plan_request_paths("///tmp/project", "control.txt", None)
        .expect("relative read in triple-slash local folder");
    assert!(relative.is_relative);
    assert_eq!(relative.target, PathBuf::from("/tmp/project/control.txt"));
    assert_eq!(relative.reply_path, "control.txt");
}

// Area 16, A20, B58, B59, E6 (row 16-A20-03).
#[cfg(not(windows))]
#[test]
fn area_16_b58_b59_e6_16_a20_03_unix_network_folder_and_local_control() {
    let inside = plan_request_paths(
        "//server/share/project",
        "//server/share/project/sub/../a.md",
        None,
    )
    .expect("network path inside network folder");
    assert_eq!(inside.target, PathBuf::from("//server/share/project/a.md"));
    assert!(!inside.is_relative);
    let escape = plan_request_paths(
        "//server/share/project",
        "//server/share/project/../other/a.md",
        None,
    )
    .expect_err("network path leaving network folder");
    assert_eq!(escape.reason, FileReadReason::PathOutsideFolder);
    let local = plan_request_paths("/tmp/project", "/tmp/project/control.txt", None)
        .expect("local absolute path inside folder");
    assert_eq!(local.target, PathBuf::from("/tmp/project/control.txt"));
    assert!(!local.is_relative);
}

#[cfg(windows)]
#[test]
fn b59_b63_windows_network_inside_and_drive_form() {
    let inside = plan_request_paths(
        r"\\server\share\project",
        r"\\server\share\project\sub\..\a.md",
        None,
    )
    .expect("network path inside folder");
    assert_eq!(inside.target, PathBuf::from(r"\\server\share\project\a.md"));
    assert!(!inside.is_relative);
    let forward = plan_request_paths(
        r"\\server\share\project",
        "//server/share/project/notes/a.md",
        None,
    )
    .expect("forward slash network path inside folder");
    assert!(!forward.is_relative);
    let outside = plan_request_paths(
        r"\\server\share\project",
        r"\\server\share\project\..\other\a.md",
        None,
    )
    .expect_err("network path leaves folder");
    assert_eq!(outside.reason, FileReadReason::PathOutsideFolder);
    let case = plan_request_paths(
        r"\\Server\Share\Project",
        r"\\SERVER\SHARE\PROJECT\A.MD",
        None,
    );
    assert!(case.is_ok());
    assert_eq!(
        super::rules::windows_drive_form("/c/notes/a.md").as_deref(),
        Some(r"C:\notes\a.md")
    );
    assert_eq!(
        super::rules::windows_drive_form("/c").as_deref(),
        Some(r"C:\")
    );
    assert_eq!(super::rules::windows_drive_form("/work/a.md"), None);
}

// Area 16, A20, B58, B59, E6 (row 16-A20-03).
#[cfg(windows)]
#[test]
fn area_16_b58_b59_e6_16_a20_03_windows_degenerated_network_folders_are_refused() {
    let cases = [
        (r"\\", "///Windows/win.ini"),
        (r"\\", r"\\\Windows\win.ini"),
        ("//", "///Windows/win.ini"),
        (r"\\..", "///Windows/win.ini"),
        (r"\\server", r"\\server\share\a.md"),
    ];
    for (folder, file) in cases {
        let failure = plan_request_paths(folder, file, None)
            .expect_err("degenerated windows network folder must fail");
        assert_eq!(failure.reason, FileReadReason::PathOutsideFolder);
        assert_eq!(failure.resolved_path, None);
    }
    assert!(!path_is_within(
        Path::new(r"C:\Windows\win.ini"),
        Path::new("")
    ));
}

// Area 16, A20, B59, B63, E6 (row 16-A20-03).
#[cfg(windows)]
#[test]
fn area_16_b59_b63_e6_16_a20_03_windows_network_folder_rooted_paths() {
    let folder = r"\\server\share\project";
    for outside in [
        r"\other\secret.txt",
        "/other/secret.txt",
        r"\project\..\other\secret.txt",
    ] {
        let failure = plan_request_paths(folder, outside, None)
            .expect_err("rooted path outside network folder must fail");
        assert_eq!(failure.reason, FileReadReason::PathOutsideFolder);
        assert_eq!(failure.resolved_path, None);
    }
    let inside = plan_request_paths(folder, r"\project\a.md", None)
        .expect("rooted path inside network folder");
    assert_eq!(inside.target, PathBuf::from(r"\\server\share\project\a.md"));
    assert!(!inside.is_relative);
    let drive = plan_request_paths(folder, r"C:\other\a.md", None)
        .expect("local drive absolute path stays allowed");
    assert_eq!(drive.target, PathBuf::from(r"C:\other\a.md"));
    let slash_drive = plan_request_paths(folder, "/c/other/a.md", None)
        .expect("drive form absolute path stays allowed");
    assert_eq!(slash_drive.target, PathBuf::from(r"C:\other\a.md"));
    let local = plan_request_paths(r"C:\work\project", "control.txt", None)
        .expect("local relative path inside local folder");
    assert!(local.is_relative);
}

#[test]
fn b60_e7_relative_resolution_classes() {
    #[cfg(windows)]
    let (folder, inside, local, network) = (
        Path::new(r"\\?\C:\work\project"),
        Path::new(r"\\?\C:\work\project\a.md"),
        Path::new(r"\\?\C:\work\outside\a.md"),
        Path::new(r"\\?\UNC\server\share\a.md"),
    );
    #[cfg(not(windows))]
    let (folder, inside, local, network) = (
        Path::new("/work/project"),
        Path::new("/work/project/a.md"),
        Path::new("/work/outside/a.md"),
        Path::new("//server/share/a.md"),
    );
    assert_eq!(
        classify_relative_resolution(inside, folder),
        RelativeResolution::Inside
    );
    assert_eq!(
        classify_relative_resolution(local, folder),
        RelativeResolution::OutsideLocal
    );
    assert_eq!(
        classify_relative_resolution(network, folder),
        RelativeResolution::OutsideNetwork
    );
}

#[test]
fn b55_b56_r1_3_post_open_compare_requires_same_path_and_identity() {
    let first = Path::new("folder/a.txt");
    let second = Path::new("folder/b.txt");
    let one = FileIdentity {
        device: 1,
        file_id: 2,
    };
    let two = FileIdentity {
        device: 1,
        file_id: 3,
    };
    assert_eq!(
        compare_post_open(first, one, first, one),
        PostOpenComparison::Same
    );
    assert_eq!(
        compare_post_open(first, one, second, one),
        PostOpenComparison::Different
    );
    assert_eq!(
        compare_post_open(first, one, first, two),
        PostOpenComparison::Different
    );
    assert_eq!(
        compare_post_open(first, one, second, two),
        PostOpenComparison::Different
    );
    #[cfg(windows)]
    assert_eq!(
        compare_post_open(
            Path::new(r"C:\Work\A.TXT"),
            one,
            Path::new("c:/work/a.txt"),
            one
        ),
        PostOpenComparison::Same
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b55_b56_r1_3_post_open_refuses_swapped_link_to_protected_file() {
    let root = TempFolder::new("swap");
    let state_home = root.path.join("state-home");
    fs::create_dir_all(&state_home).expect("create state home");
    let protected = state_home.join("state.db");
    fs::write(&protected, "protected").expect("write protected file");
    let project = root.path.join("project");
    let data = project.join("data");
    fs::create_dir_all(&data).expect("create project data");
    let file = data.join("state.db");
    fs::write(&file, "normal").expect("write normal file");
    let folder = project.to_string_lossy().into_owned();
    let plan = plan_request_paths(&folder, "data/state.db", None).expect("plan");
    let first = super::resolve_paths(&plan, &state_home)
        .await
        .expect("resolve");
    assert!(!is_protected_server_file(
        &first.target,
        &plan.target,
        &first.state_home,
        &first.sensitive
    ));
    let identity = raktar_host::file_identity(&first.target).expect("identity");
    fs::remove_file(&file).expect("remove normal file");
    if !create_file_link(&protected, &file) {
        eprintln!("skipping swap link test");
        return;
    }
    let result = super::verify_post_open(&plan, &state_home, &first, identity).await;
    let failure = result.expect_err("swapped link must be refused");
    assert_eq!(failure.reason, FileReadReason::PathOutsideFolder);
    assert_eq!(failure.resolved_path, None);
}

#[test]
fn b27_home_marker_expansion_forms() {
    let home = Path::new("person-home");
    assert!(is_home_marker("~"));
    assert!(is_home_marker("~/notes/a.md"));
    assert!(is_home_marker("~\\notes\\a.md"));
    assert!(!is_home_marker("~user/notes/a.md"));
    assert_eq!(
        expand_home_marker("~", Some(home)).expect("home"),
        home.to_path_buf()
    );
    assert_eq!(
        expand_home_marker("~/notes/a.md", Some(home)).expect("home file"),
        home.join("notes").join("a.md")
    );
    assert_eq!(
        expand_home_marker("~\\notes\\a.md", Some(home)).expect("home backslash"),
        home.join("notes").join("a.md")
    );
    assert_eq!(
        expand_home_marker("~user/a", Some(home)).expect("user name literal"),
        PathBuf::from("~user/a")
    );
    let failure = expand_home_marker("~/a", None).expect_err("missing home");
    assert_eq!(failure.reason, FileReadReason::FileAccessFailed);
}

#[test]
fn e19_file_path_length_uses_utf16_units() {
    assert!(file_path_within_limit(&"a".repeat(MAX_FILE_PATH_CHARS)));
    assert!(!file_path_within_limit(
        &"a".repeat(MAX_FILE_PATH_CHARS + 1)
    ));
    let emoji_limit = "😀".repeat(MAX_FILE_PATH_CHARS / 2);
    assert!(file_path_within_limit(&emoji_limit));
    let over = format!("{emoji_limit}a");
    assert!(!file_path_within_limit(&over));
}

#[test]
fn b26_b27_relative_absolute_and_home_path_plans() {
    #[cfg(windows)]
    let folder = r"C:\work\project";
    #[cfg(not(windows))]
    let folder = "/work/project";
    let plan = plan_request_paths(folder, "./sub/../notes/a.md", None).expect("relative");
    assert!(plan.is_relative);
    assert_eq!(plan.reply_path, "notes/a.md");
    assert_eq!(
        plan.target,
        PathBuf::from(folder).join("notes").join("a.md")
    );
    let failure = plan_request_paths(folder, "../outside/a.md", None).expect_err("leaves folder");
    assert_eq!(failure.reason, FileReadReason::PathOutsideFolder);
    let dot = plan_request_paths(folder, ".", None).expect_err("names folder");
    assert_eq!(dot.reason, FileReadReason::PathOutsideFolder);
    let absolute = absolute_outside_path();
    let plan = plan_request_paths(folder, absolute, None).expect("absolute host path");
    assert!(!plan.is_relative);
    assert_eq!(plan.reply_path, absolute);
    assert_eq!(plan.target, PathBuf::from(absolute));
    assert_home_plan(folder);
}

#[test]
fn b28_b64_text_decode_cut_and_bom() {
    let cut = decode_text(&[b'a', 0xC3, 0xA9], 3, 2).expect("cut character");
    assert_eq!(cut.contents, "a");
    assert!(cut.is_truncated);
    let exact = decode_text("aé".as_bytes(), 3, 3).expect("complete character");
    assert_eq!(exact.contents, "aé");
    assert!(!exact.is_truncated);
    let empty = decode_text(&[], 0, 4).expect("empty file");
    assert_eq!(empty.contents, "");
    assert!(!empty.is_truncated);
    let bom = decode_text(&[0xEF, 0xBB, 0xBF, b'h', b'i'], 5, 10).expect("bom");
    assert_eq!(bom.contents, "hi");
}

#[test]
fn b64_text_decode_rejects_zero_and_invalid_utf8() {
    let zero = decode_text(&[b'a', 0, b'b'], 3, 10).expect_err("zero byte");
    assert_eq!(zero.reason, FileReadReason::UnreadableAsText);
    let bad = decode_text(&[0xFF], 1, 10).expect_err("invalid utf8");
    assert_eq!(bad.reason, FileReadReason::UnreadableAsText);
    let incomplete = decode_text(&[b'a', 0xC3], 2, 10).expect_err("incomplete char without cut");
    assert_eq!(incomplete.reason, FileReadReason::UnreadableAsText);
}

#[test]
fn b55_b56_b57_protected_server_file_checks() {
    #[cfg(windows)]
    let root = Path::new(r"C:\State Home");
    #[cfg(not(windows))]
    let root = Path::new("/state-home");
    let sensitive = root.join("sensitive-values");
    let check = |path: PathBuf| is_protected_server_file(&path, &path, root, &sensitive);
    for name in [
        "state.db",
        "state.db-wal",
        "state.db-shm",
        "state.db.bak",
        "state-home.lock",
        "sensitive-values/v-abc/v-def.value",
        "sensitive-values/.tmp-1",
    ] {
        assert!(check(root.join(name)), "{name}");
    }
    for name in [
        "settings.json",
        "environment-identity",
        "owner-runtime.json",
        "logs/server.jsonl",
        "sensitive-values-copy/file.txt",
    ] {
        assert!(!check(root.join(name)), "{name}");
    }
}

#[cfg(windows)]
#[test]
fn b56_protected_server_file_windows_case_and_verbatim() {
    let root = Path::new(r"C:\State Home");
    let sensitive = root.join("sensitive-values");
    let target = Path::new(r"c:\state home\STATE.DB");
    assert!(is_protected_server_file(target, target, root, &sensitive));
    let verbatim_root = Path::new(r"\\?\C:\State Home");
    let verbatim_sensitive = verbatim_root.join("sensitive-values");
    let verbatim_target = Path::new(r"\\?\C:\STATE HOME\state.db.bak");
    assert!(is_protected_server_file(
        verbatim_target,
        verbatim_target,
        verbatim_root,
        &verbatim_sensitive
    ));
}

#[cfg(target_os = "macos")]
#[test]
fn b55_b56_macos_dev_fd_entry_is_protected() {
    let root = Path::new("/var/state");
    let sensitive = root.join("sensitive-values");
    let target = Path::new("/dev/fd/0");
    assert!(is_protected_server_file(target, target, root, &sensitive));
}

#[test]
fn b51_local_session_folder_check_is_skipped() {
    let allowed = AllowedWorkspaceFolders::new(&[], &[]);
    let folder = Path::new("outside");
    assert!(check_folder(SessionKind::LocalDesktop, folder, Some(&allowed)).is_ok());
    assert!(check_folder(SessionKind::LocalDesktop, folder, None).is_ok());
}

fn absolute_outside_path() -> &'static str {
    #[cfg(windows)]
    {
        r"C:\elsewhere\a.md"
    }
    #[cfg(not(windows))]
    {
        "/elsewhere/a.md"
    }
}

fn assert_home_plan(folder: &str) {
    #[cfg(windows)]
    let home = Path::new(r"C:\Users\person");
    #[cfg(not(windows))]
    let home = Path::new("/home/person");
    let plan = plan_request_paths(folder, "~/notes/a.md", Some(home)).expect("home marker");
    assert!(!plan.is_relative);
    assert_eq!(plan.target, home.join("notes").join("a.md"));
    assert_eq!(plan.reply_path, "~/notes/a.md");
}

#[cfg(unix)]
fn create_file_link(target: &Path, link: &Path) -> bool {
    std::os::unix::fs::symlink(target, link).is_ok()
}

#[cfg(windows)]
fn create_file_link(target: &Path, link: &Path) -> bool {
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink"])
        .arg(link)
        .arg(target)
        .status();
    if matches!(status, Ok(value) if value.success()) {
        return true;
    }
    std::os::windows::fs::symlink_file(target, link).is_ok()
}

#[cfg(not(any(unix, windows)))]
fn create_file_link(_target: &Path, _link: &Path) -> bool {
    false
}
