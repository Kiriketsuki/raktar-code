use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use raktar_host::{
    FileContentRequest, HostCall, HostConfig, HostErrorTag, HostHandle, HostReply, spawn_host,
};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const READ_WAIT: Duration = Duration::from_secs(2);

struct TempFolder {
    path: PathBuf,
}

impl TempFolder {
    fn new(label: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-host-file-{label}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp folder");
        Self { path }
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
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

async fn read_file(handle: &HostHandle, path: &Path, max_bytes: u64) -> HostReply {
    let request = FileContentRequest {
        path: path.to_string_lossy().into_owned(),
        max_bytes,
    };
    handle.call(HostCall::ReadFileContent(request)).await
}

fn content_of(reply: HostReply) -> (u64, Vec<u8>) {
    match reply {
        HostReply::FileContent { content } => (content.size_in_bytes, content.bytes),
        other => panic!("expected file content, got {other:?}"),
    }
}

fn error_tag(reply: HostReply) -> HostErrorTag {
    match reply {
        HostReply::Error { error } => error.tag(),
        other => panic!("expected host error, got {other:?}"),
    }
}

#[tokio::test]
async fn b28_b29_file_content_returns_prefix_size_and_empty_bytes() {
    let folder = TempFolder::new("prefix");
    let small = folder.file("small.txt", b"hello");
    let large = folder.file("large.txt", b"0123456789");
    let empty = folder.file("empty.txt", b"");
    let host = spawn_host(HostConfig::default());
    let reply = read_file(&host.handle, &small, 100).await;
    assert_eq!(content_of(reply), (5, b"hello".to_vec()));
    let reply = read_file(&host.handle, &large, 4).await;
    assert_eq!(content_of(reply), (10, b"0123".to_vec()));
    let reply = read_file(&host.handle, &empty, 100).await;
    assert_eq!(content_of(reply), (0, Vec::new()));
}

#[tokio::test]
async fn e1_e2_file_content_rejects_missing_and_folder_paths() {
    let folder = TempFolder::new("kinds");
    let missing = folder.path.join("missing.txt");
    let host = spawn_host(HostConfig::default());
    let reply = read_file(&host.handle, &missing, 100).await;
    assert_eq!(error_tag(reply), HostErrorTag::FileReadFailed);
    let reply = read_file(&host.handle, &folder.path, 100).await;
    assert_eq!(error_tag(reply), HostErrorTag::NotAFile);
}

#[cfg(unix)]
#[tokio::test]
async fn e2_file_content_named_pipe_does_not_block() {
    let folder = TempFolder::new("pipe");
    let pipe = folder.path.join("named-pipe");
    let status = std::process::Command::new("mkfifo").arg(&pipe).status();
    let Ok(status) = status else {
        return;
    };
    if !status.success() {
        return;
    }
    let host = spawn_host(HostConfig::default());
    let call = read_file(&host.handle, &pipe, 100);
    let reply = tokio::time::timeout(READ_WAIT, call)
        .await
        .expect("named pipe must not block");
    assert_eq!(error_tag(reply), HostErrorTag::NotAFile);
}

#[cfg(windows)]
#[tokio::test]
async fn e2_file_content_named_pipe_path_does_not_block() {
    let host = spawn_host(HostConfig::default());
    let call = read_file(&host.handle, Path::new(r"\\.\pipe\raktar-file-test"), 100);
    let reply = tokio::time::timeout(READ_WAIT, call)
        .await
        .expect("named pipe must not block");
    assert_eq!(error_tag(reply), HostErrorTag::NotAFile);
}
