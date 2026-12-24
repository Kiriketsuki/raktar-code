use std::fs;
use std::io::{self, Read};
use std::path::Path;

use tokio::sync::oneshot;

use crate::error::{HostError, HostErrorTag};
#[cfg(windows)]
use crate::file_open_rule::{FILE_ATTRIBUTE_REPARSE_POINT, ReparseOpen, choose_reparse_open};
use crate::messages::{FileContent, FileContentRequest, FileIdentity, HostReply};
use crate::task::send_reply;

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
        file_id: metadata.ino(),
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
    windows_identity(file).map_err(map_read_error)
}

fn open_file(path: &Path) -> io::Result<fs::File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = fs::OpenOptions::new();
        options.read(true);
        // A named pipe must not block an open before its kind can be checked.
        // A link at the last part must not be followed after the path check.
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
        options.open(path)
    }
    #[cfg(windows)]
    {
        open_windows_file(path)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let mut options = fs::OpenOptions::new();
        options.read(true);
        options.open(path)
    }
}

#[cfg(windows)]
fn open_windows_file(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::MetadataExt;

    let first = open_without_following_reparse(path)?;
    let metadata = first.metadata()?;
    // std asks for FileAttributeTagInfo on a handle of a reparse point.
    // FileType::is_symlink() is true only for a name surrogate tag:
    // a symbolic link or a junction. A cloud file has no such tag.
    let is_reparse_point = metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0;
    let is_name_surrogate = metadata.file_type().is_symlink();
    match choose_reparse_open(is_reparse_point, is_name_surrogate) {
        ReparseOpen::Refuse => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "reparse point refused",
        )),
        ReparseOpen::ReadFirst => Ok(first),
        ReparseOpen::OpenAgain => reopen_and_compare(path, &first),
    }
}

#[cfg(windows)]
fn open_without_following_reparse(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    // The server already resolved links, so open that exact path only.
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(windows)]
fn reopen_and_compare(path: &Path, first: &fs::File) -> io::Result<fs::File> {
    let first_identity = windows_identity(first)?;
    let second = fs::OpenOptions::new().read(true).open(path)?;
    let second_identity = windows_identity(&second)?;
    if first_identity != second_identity {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "file identity changed",
        ));
    }
    Ok(second)
}

#[cfg(windows)]
fn windows_identity(file: &fs::File) -> io::Result<FileIdentity> {
    let information = winapi_util::file::information(file)?;
    Ok(FileIdentity {
        device: information.volume_serial_number(),
        file_id: information.file_index(),
    })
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
