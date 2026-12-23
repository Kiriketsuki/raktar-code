use std::fs;
use std::io::{self, Read};
use std::path::Path;

use tokio::sync::oneshot;

use crate::error::{HostError, HostErrorTag};
use crate::messages::{FileContent, FileContentRequest, HostReply};
use crate::task::send_reply;

#[cfg(all(unix, any(target_os = "linux", target_os = "android")))]
const O_NONBLOCK: i32 = 0o4000;
#[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
const O_NONBLOCK: i32 = 0x0004;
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
    let mut bytes = Vec::new();
    let mut reader = file.take(request.max_bytes);
    reader.read_to_end(&mut bytes).map_err(map_read_error)?;
    Ok(FileContent {
        size_in_bytes,
        bytes,
    })
}

fn open_file(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // A named pipe must not block an open before its kind can be checked.
        options.custom_flags(O_NONBLOCK);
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
