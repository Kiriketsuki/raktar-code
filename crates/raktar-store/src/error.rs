use std::fmt;

use rusqlite::{Error as SqliteError, ErrorCode};

/// Stable category of a store failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    Busy,
    ReadOnly,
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
