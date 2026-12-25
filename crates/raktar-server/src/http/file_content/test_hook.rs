//! Test-only file content IO hook for spec 16 route checks.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use raktar_host::{FileContent, FileContentRequest, FileIdentity, HostErrorTag, file_identity};

use super::FILE_READ_TIME_LIMIT;
use crate::workspace_folders::{PathResolveError, resolve_path_links};

/// Future returned by a test file reader backend.
pub type ReadFileFuture = Pin<Box<dyn Future<Output = Result<FileContent, HostErrorTag>> + Send>>;

/// Test-only IO backend for the file content route.
pub trait FileContentBackend: Send + Sync {
    fn resolve_links(&self, path: &Path) -> Result<PathBuf, PathResolveError> {
        resolve_path_links(path)
    }

    fn read_file(&self, request: FileContentRequest) -> Option<ReadFileFuture> {
        let _ = request;
        None
    }

    fn file_identity(&self, path: &Path) -> Result<FileIdentity, HostErrorTag> {
        file_identity(path).map_err(|error| error.tag())
    }
}

/// Counts of file system calls made by the file content route.
#[derive(Clone, Default)]
pub struct FileContentCounters {
    resolve_calls: Arc<AtomicUsize>,
    read_calls: Arc<AtomicUsize>,
    identity_calls: Arc<AtomicUsize>,
}

impl FileContentCounters {
    pub fn resolve_calls(&self) -> usize {
        self.resolve_calls.load(Ordering::SeqCst)
    }

    pub fn read_calls(&self) -> usize {
        self.read_calls.load(Ordering::SeqCst)
    }

    pub fn identity_calls(&self) -> usize {
        self.identity_calls.load(Ordering::SeqCst)
    }

    pub fn total_calls(&self) -> usize {
        self.resolve_calls()
            .saturating_add(self.read_calls())
            .saturating_add(self.identity_calls())
    }

    pub fn reset(&self) {
        self.resolve_calls.store(0, Ordering::SeqCst);
        self.read_calls.store(0, Ordering::SeqCst);
        self.identity_calls.store(0, Ordering::SeqCst);
    }

    pub(super) fn record_resolve(&self) {
        self.resolve_calls.fetch_add(1, Ordering::SeqCst);
    }

    pub(super) fn record_read(&self) {
        self.read_calls.fetch_add(1, Ordering::SeqCst);
    }

    pub(super) fn record_identity(&self) {
        self.identity_calls.fetch_add(1, Ordering::SeqCst);
    }
}

/// Test-only hook controlling file content route IO and timeout.
#[derive(Clone, Default)]
pub struct FileContentHook {
    counters: FileContentCounters,
    time_limit: Option<Duration>,
    backend: Option<Arc<dyn FileContentBackend>>,
}

impl FileContentHook {
    pub fn counting() -> Self {
        Self::default()
    }

    pub fn with_time_limit(mut self, time_limit: Duration) -> Self {
        self.time_limit = Some(time_limit);
        self
    }

    pub fn with_backend(mut self, backend: Arc<dyn FileContentBackend>) -> Self {
        self.backend = Some(backend);
        self
    }

    pub fn counters(&self) -> FileContentCounters {
        self.counters.clone()
    }

    pub(super) fn time_limit(&self) -> Duration {
        self.time_limit.unwrap_or(FILE_READ_TIME_LIMIT)
    }

    pub(super) fn resolve_links(&self, path: &Path) -> Result<PathBuf, PathResolveError> {
        self.counters.record_resolve();
        match &self.backend {
            Some(backend) => backend.resolve_links(path),
            None => resolve_path_links(path),
        }
    }

    pub(super) fn read_file(&self, request: FileContentRequest) -> Option<ReadFileFuture> {
        self.counters.record_read();
        self.backend
            .as_ref()
            .and_then(|backend| backend.read_file(request))
    }

    pub(super) fn file_identity(&self, path: &Path) -> Result<FileIdentity, HostErrorTag> {
        self.counters.record_identity();
        match &self.backend {
            Some(backend) => backend.file_identity(path),
            None => file_identity(path).map_err(|error| error.tag()),
        }
    }
}
