use std::fs;
use std::io::{self, Read};
use std::path::Path;

use tokio::sync::oneshot;

use crate::error::{HostError, HostErrorTag};
use crate::messages::{FileContent, FileContentRequest, FileIdentity, HostReply};
use crate::task::send_reply;

#[cfg(all(unix, any(target_os = "linux", target_os = "android")))]
const O_NONBLOCK: i32 = 0o4000;
#[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
const O_NONBLOCK: i32 = 0x0004;
#[cfg(all(unix, any(target_os = "linux", target_os = "android")))]
const O_NOFOLLOW: i32 = 0o400000;
#[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
const O_NOFOLLOW: i32 = 0x0100;
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

pub(crate) fn handle_read_file_content(
    request: FileContentRequest,
    reply: oneshot::Sender<HostReply>,
) {
    tokio::spawn(async move {
        let response = match tokio::task::spawn_blocking(move || read_file_content(&request)).await
        {
            Ok(Ok(content)) => HostReply::FileContent { content },
            Ok(Err(error)) => HostReply::Error { error },
            Err(_) => HostReply::error(HostErrorTag::HostUnavailable),
        };
        send_reply(reply, response);
    });
}

fn read_file_content(request: &FileContentRequest) -> Result<FileContent, HostError> {
    let path = Path::new(&request.path);
    if is_named_pipe_path(&request.path) {
        return Err(HostError::new(HostErrorTag::NotAFile));
    }
    let before = fs::metadata(path).map_err(map_read_error)?;
    if !before.is_file() {
        return Err(HostError::new(HostErrorTag::NotAFile));
    }
    let file = open_file(path).map_err(map_read_error)?;
    let after = file.metadata().map_err(map_read_error)?;
    if !after.is_file() {
        return Err(HostError::new(HostErrorTag::NotAFile));
    }
    let size_in_bytes = after.len();
    let identity = identity_from_file(&file, &after)?;
    let mut bytes = Vec::new();
    let mut reader = file.take(request.max_bytes);
    reader.read_to_end(&mut bytes).map_err(map_read_error)?;
    Ok(FileContent {
        size_in_bytes,
        identity,
        bytes,
    })
}

pub fn file_identity(path: &Path) -> Result<FileIdentity, HostError> {
    #[cfg(unix)]
    {
        let metadata = fs::metadata(path).map_err(map_read_error)?;
        Ok(identity_from_metadata(&metadata))
    }
    #[cfg(windows)]
    {
        let file = open_file(path).map_err(map_read_error)?;
        let metadata = file.metadata().map_err(map_read_error)?;
        if !metadata.is_file() {
            return Err(HostError::new(HostErrorTag::NotAFile));
        }
        identity_from_file(&file, &metadata)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Err(HostError::new(HostErrorTag::FileReadFailed))
    }
}

#[cfg(unix)]
fn identity_from_metadata(metadata: &fs::Metadata) -> FileIdentity {
    use std::os::unix::fs::MetadataExt;
    FileIdentity {
        device: metadata.dev(),
        inode: metadata.ino(),
    }
}

#[cfg(unix)]
fn identity_from_file(
    _file: &fs::File,
    metadata: &fs::Metadata,
) -> Result<FileIdentity, HostError> {
    Ok(identity_from_metadata(metadata))
}

#[cfg(windows)]
fn identity_from_file(
    file: &fs::File,
    _metadata: &fs::Metadata,
) -> Result<FileIdentity, HostError> {
    let information = winapi_util::file::information(file).map_err(map_read_error)?;
    Ok(FileIdentity {
        device: information.volume_serial_number(),
        inode: information.file_index(),
    })
}

fn open_file(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // A named pipe must not block an open before its kind can be checked.
        // A link at the last part must not be followed after the path check.
        options.custom_flags(O_NONBLOCK | O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // The server already resolved links, so open that exact path only.
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options.open(path)
}

#[cfg(windows)]
fn is_named_pipe_path(text: &str) -> bool {
    let lower = text.replace('/', "\\").to_ascii_lowercase();
    lower.starts_with(r"\\.\pipe\") || lower.starts_with(r"\\?\pipe\")
}

#[cfg(not(windows))]
fn is_named_pipe_path(_text: &str) -> bool {
    false
}

fn map_read_error(_error: io::Error) -> HostError {
    HostError::new(HostErrorTag::FileReadFailed)
}
