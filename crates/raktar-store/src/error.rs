use std::fmt;

use rusqlite::{Error as SqliteError, ErrorCode};

/// Stable category of a store failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    Busy,
    ReadOnly,
    DiskFull,
    Io,
    Conflict,
    IncompatibleSchema,
    CorruptRow,
}
impl ErrorKind {
    /// Stable lower case name used in logs and error replies.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Busy => "busy",
            Self::ReadOnly => "read-only",
            Self::DiskFull => "disk-full",
            Self::Io => "io",
            Self::Conflict => "conflict",
            Self::IncompatibleSchema => "incompatible-schema",
            Self::CorruptRow => "corrupt-row",
        }
    }
}
pub(crate) fn corrupt(message: &'static str) -> StoreError {
    StoreError::new(ErrorKind::CorruptRow, message)
}
/// Error value returned by every fallible store operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    kind: ErrorKind,
    message: String,
}
impl StoreError {
    /// Build an error value with a stable kind and safe text.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
    pub(crate) fn from_rusqlite(error: SqliteError) -> Self {
        let kind = match &error {
            SqliteError::SqliteFailure(sqlite_error, _) => match sqlite_error.code {
                ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked => ErrorKind::Busy,
                ErrorCode::ReadOnly => ErrorKind::ReadOnly,
                ErrorCode::DiskFull => ErrorKind::DiskFull,
                ErrorCode::SystemIoFailure => ErrorKind::Io,
                ErrorCode::ConstraintViolation => ErrorKind::Conflict,
                ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase => ErrorKind::CorruptRow,
                _ => ErrorKind::Io,
            },
            SqliteError::InvalidColumnType(..)
            | SqliteError::FromSqlConversionFailure(..)
            | SqliteError::IntegralValueOutOfRange(..)
            | SqliteError::Utf8Error(..)
            | SqliteError::QueryReturnedNoRows
            | SqliteError::QueryReturnedMoreThanOneRow => ErrorKind::CorruptRow,
            _ => ErrorKind::Io,
        };
        let message = match kind {
            ErrorKind::Busy => "database is busy",
            ErrorKind::ReadOnly => "database is read-only",
            ErrorKind::DiskFull => "database disk is full",
            ErrorKind::Conflict => "database constraint conflict",
            ErrorKind::IncompatibleSchema => "database schema is not compatible",
            ErrorKind::CorruptRow => "stored row is corrupt",
            ErrorKind::Io => "database i/o error",
        };
        Self::new(kind, message)
    }
    /// Stable category of this failure.
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }
    /// Short detail without payload text or secrets.
    pub fn message(&self) -> &str {
        &self.message
    }
}
impl fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.kind.as_str(), self.message)
    }
}
impl std::error::Error for StoreError {}

#[cfg(test)]
mod tests {
    use rusqlite::{Error as SqliteError, ffi};

    use super::{ErrorKind, StoreError};

    const PERSON_TEXT: &str = "private-person-note-603";
    const SECRET_TEXT: &str = "secret-token-value-603";

    fn raw_detail() -> String {
        format!("sqlite failed for {PERSON_TEXT} with {SECRET_TEXT}")
    }

    fn sqlite_failure(code: i32) -> SqliteError {
        SqliteError::SqliteFailure(ffi::Error::new(code), Some(raw_detail()))
    }

    fn assert_safe_text(error: &StoreError) {
        let rendered = error.to_string();
        assert!(!error.message().contains(PERSON_TEXT));
        assert!(!error.message().contains(SECRET_TEXT));
        assert!(!rendered.contains(PERSON_TEXT));
        assert!(!rendered.contains(SECRET_TEXT));
    }

    #[test]
    fn e7_from_rusqlite_maps_full_disk_and_io_causes_without_raw_detail() {
        let full_disk = StoreError::from_rusqlite(sqlite_failure(ffi::SQLITE_FULL));
        assert_eq!(full_disk.kind(), ErrorKind::DiskFull);
        assert_eq!(full_disk.kind().as_str(), "disk-full");
        assert_eq!(full_disk.message(), "database disk is full");
        assert_eq!(full_disk.to_string(), "disk-full: database disk is full");
        assert_safe_text(&full_disk);

        for code in [ffi::SQLITE_IOERR, ffi::SQLITE_IOERR_WRITE] {
            let io_error = StoreError::from_rusqlite(sqlite_failure(code));
            assert_eq!(io_error.kind(), ErrorKind::Io);
            assert_eq!(io_error.kind().as_str(), "io");
            assert_eq!(io_error.message(), "database i/o error");
            assert_eq!(io_error.to_string(), "io: database i/o error");
            assert_safe_text(&io_error);
        }
    }
}
