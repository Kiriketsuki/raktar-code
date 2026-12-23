mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use raktar_client::HttpClient;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const CONTENT_LIMIT_BYTES: usize = 1024 * 1024;

struct TempFolder {
    path: PathBuf,
}

impl TempFolder {
    fn new(label: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-client-file-{label}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp folder");
        Self { path }
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path.join(name);
        fs::write(&path, bytes).expect("write test file");
        path
    }
}

impl Drop for TempFolder {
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

fn folder_text(folder: &Path) -> String {
    folder.to_string_lossy().into_owned()
}

#[test]
fn a6_b25_client_reads_file_through_real_server() {
    let (_server, base, startup) = common::start_server("file-content-a6");
    let folder = TempFolder::new("a6");
    let _file = folder.write("note.md", b"hello file");
    let result = block_on(async {
        let client = HttpClient::new(&base).expect("http client");
        let session = client
            .start_session(&startup)
            .await
            .expect("session")
            .session_token;
        let folder = folder_text(&folder.path);
        client.read_file_content(&session, &folder, "note.md").await
    })
    .expect("read file content");
    assert_eq!(result.file_path, "note.md");
    assert_eq!(result.contents, "hello file");
    assert_eq!(result.size_in_bytes, 10);
    assert!(!result.is_truncated);
    assert_eq!(result.is_read_only, None);
}

#[test]
fn a4_b5_client_reads_large_reply_above_one_mebibyte() {
    let (_server, base, startup) = common::start_server("file-content-a4");
    let folder = TempFolder::new("a4");
    let bytes = vec![b'a'; CONTENT_LIMIT_BYTES + 10];
    let _file = folder.write("large.txt", &bytes);
    let result = block_on(async {
        let client = HttpClient::new(&base).expect("http client");
        let session = client
            .start_session(&startup)
            .await
            .expect("session")
            .session_token;
        let folder = folder_text(&folder.path);
        client
            .read_file_content(&session, &folder, "large.txt")
            .await
    })
    .expect("read large file content");
    assert_eq!(result.contents.len(), CONTENT_LIMIT_BYTES);
    assert_eq!(result.size_in_bytes, (CONTENT_LIMIT_BYTES + 10) as u64);
    assert!(result.is_truncated);
}
