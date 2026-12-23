mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use raktar_client::{FileChangeKind, HttpClient};

const PATCH_LIMIT_BYTES: usize = 1024 * 1024;
const LARGE_LINE_COUNT: usize = 150_000;

struct TempRepo {
    path: PathBuf,
}

impl TempRepo {
    fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("raktar-client-diff-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create repo folder");
        let repo = Self { path };
        repo.git(&["init", "-q"]);
        repo.git(&["config", "user.email", "test@example.com"]);
        repo.git(&["config", "user.name", "Test"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(&self.path)
            .args(args)
            .output()
            .expect("run git");
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn write_text(&self, name: &str, text: &str) {
        fs::write(self.path.join(name), text).expect("write repo file");
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }

    fn folder_text(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
        .block_on(future)
}

#[test]
fn a4_b10_b11_b12_b16_client_reads_diff_through_real_server() {
    let repo = TempRepo::new("a4");
    repo.write_text("note.txt", "one\n");
    repo.commit("initial");
    repo.write_text("note.txt", "two\n");
    let folder = repo.folder_text();
    let (_server, base, startup) = common::start_server_in("file-diff-a4", Some(repo.path()));
    let result = block_on(async {
        let client = HttpClient::new(&base).expect("http client");
        let session = client
            .start_session(&startup)
            .await
            .expect("session")
            .session_token;
        client
            .read_file_diff(&session, &folder, "note.txt", None, false)
            .await
    })
    .expect("read diff");
    let change = result.file_change.expect("file change");
    assert_eq!(change.path, "note.txt");
    assert_eq!(change.previous_path, None);
    assert_eq!(change.change_kind, FileChangeKind::Changed);
    assert_eq!((change.added_lines, change.removed_lines), (1, 1));
    assert!(result.patch.contains("--- a/note.txt"));
    assert!(result.patch.contains("+++ b/note.txt"));
    assert!(!result.is_truncated);
}

#[test]
fn a6_b15_client_sends_ignore_white_space_field() {
    let repo = TempRepo::new("a6");
    repo.write_text("space.txt", "alpha beta\n");
    repo.commit("initial");
    repo.write_text("space.txt", "alpha  beta\n");
    let folder = repo.folder_text();
    let (_server, base, startup) = common::start_server_in("file-diff-a6", Some(repo.path()));
    let (ignored, shown) = block_on(async {
        let client = HttpClient::new(&base).expect("http client");
        let session = client
            .start_session(&startup)
            .await
            .expect("session")
            .session_token;
        let ignored = client
            .read_file_diff(&session, &folder, "space.txt", None, true)
            .await
            .expect("ignored diff");
        let shown = client
            .read_file_diff(&session, &folder, "space.txt", None, false)
            .await
            .expect("shown diff");
        (ignored, shown)
    });
    assert!(ignored.file_change.is_none());
    assert!(ignored.patch.is_empty());
    assert!(!ignored.is_truncated);
    let change = shown.file_change.expect("file change");
    assert_eq!(change.change_kind, FileChangeKind::Changed);
    assert!(shown.patch.contains("+alpha  beta"));
}

#[test]
fn e5_b23_client_reads_large_diff_reply_above_one_mebibyte() {
    let repo = TempRepo::new("e5");
    repo.write_text("big.txt", "");
    repo.commit("initial");
    let mut large = String::new();
    for index in 0..LARGE_LINE_COUNT {
        large.push_str("line ");
        large.push_str(&index.to_string());
        large.push('\n');
    }
    repo.write_text("big.txt", &large);
    let folder = repo.folder_text();
    let (_server, base, startup) = common::start_server_in("file-diff-e5", Some(repo.path()));
    let result = block_on(async {
        let client = HttpClient::new(&base).expect("http client");
        let session = client
            .start_session(&startup)
            .await
            .expect("session")
            .session_token;
        client
            .read_file_diff(&session, &folder, "big.txt", None, false)
            .await
    })
    .expect("read large diff");
    assert!(result.is_truncated);
    assert_eq!(result.patch.len(), PATCH_LIMIT_BYTES);
    let change = result.file_change.expect("file change");
    assert_eq!(
        change.added_lines,
        u64::try_from(LARGE_LINE_COUNT).expect("count")
    );
}
