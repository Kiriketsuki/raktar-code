use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use raktar_host::{
    FileContent, FileContentRequest, HostCall, HostConfig, HostErrorTag, HostHandle, HostReply,
    file_identity, spawn_host,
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

fn content_of(reply: HostReply) -> FileContent {
    match reply {
        HostReply::FileContent { content } => content,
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
    let content = content_of(reply);
    assert_eq!(content.size_in_bytes, 5);
    assert_eq!(content.bytes, b"hello".to_vec());
    assert_eq!(
        content.identity,
        file_identity(&small).expect("small identity")
    );
    let reply = read_file(&host.handle, &large, 4).await;
    let content = content_of(reply);
    assert_eq!(content.size_in_bytes, 10);
    assert_eq!(content.bytes, b"0123".to_vec());
    assert_eq!(
        content.identity,
        file_identity(&large).expect("large identity")
    );
    let reply = read_file(&host.handle, &empty, 100).await;
    let content = content_of(reply);
    assert_eq!(content.size_in_bytes, 0);
    assert!(content.bytes.is_empty());
    assert_eq!(
        content.identity,
        file_identity(&empty).expect("empty identity")
    );
}

#[tokio::test]
async fn b55_b56_r1_3_file_content_identity_follows_the_opened_file() {
    let folder = TempFolder::new("identity");
    let first = folder.file("first.txt", b"first");
    let second = folder.file("second.txt", b"second");
    let host = spawn_host(HostConfig::default());
    let first_content = content_of(read_file(&host.handle, &first, 100).await);
    let second_content = content_of(read_file(&host.handle, &second, 100).await);
    assert_eq!(
        first_content.identity,
        file_identity(&first).expect("first identity")
    );
    assert_eq!(
        second_content.identity,
        file_identity(&second).expect("second identity")
    );
    assert_ne!(first_content.identity, second_content.identity);
}

#[cfg(unix)]
#[tokio::test]
async fn b55_b56_r1_3_unix_open_does_not_follow_last_link() {
    let folder = TempFolder::new("nofollow");
    let target = folder.file("target.txt", b"secret");
    let link = folder.path.join("link.txt");
    std::os::unix::fs::symlink(&target, &link).expect("create symlink");
    let host = spawn_host(HostConfig::default());
    let direct = content_of(read_file(&host.handle, &target, 100).await);
    assert_eq!(direct.bytes, b"secret".to_vec());
    let reply = read_file(&host.handle, &link, 100).await;
    assert_eq!(error_tag(reply), HostErrorTag::FileReadFailed);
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
