use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use raktar_store::{CommitRequest, CommitResult};

use crate::store_task::StoreTaskError;

/// Counts store work for tests behind the test-support feature.
#[derive(Clone, Default)]
pub(crate) struct StoreTaskCounters {
    thread_rows_read: Arc<AtomicUsize>,
    thread_rows_queries: Arc<AtomicUsize>,
    snapshot_activity_rows_read: Arc<AtomicUsize>,
    row_snapshot_reads: Arc<AtomicUsize>,
    point_rows_read: Arc<AtomicUsize>,
    commit_writes: Arc<AtomicUsize>,
    commit_bytes: Arc<AtomicUsize>,
}

impl StoreTaskCounters {
    pub(crate) fn thread_row_read_count(&self) -> usize {
        self.thread_rows_read.load(Ordering::Relaxed)
    }

    pub(crate) fn thread_rows_query_count(&self) -> usize {
        self.thread_rows_queries.load(Ordering::Relaxed)
    }

    pub(crate) fn snapshot_activity_row_read_count(&self) -> usize {
        self.snapshot_activity_rows_read.load(Ordering::Relaxed)
    }

    pub(crate) fn point_row_read_count(&self) -> usize {
        self.point_rows_read.load(Ordering::Relaxed)
    }

    pub(crate) fn row_snapshot_read_count(&self) -> usize {
        self.row_snapshot_reads.load(Ordering::Relaxed)
    }

    pub(crate) fn reset_thread_row_read_count(&self) {
        self.thread_rows_read.store(0, Ordering::Relaxed);
        self.thread_rows_queries.store(0, Ordering::Relaxed);
        self.snapshot_activity_rows_read.store(0, Ordering::Relaxed);
        self.row_snapshot_reads.store(0, Ordering::Relaxed);
        self.point_rows_read.store(0, Ordering::Relaxed);
    }

    pub(crate) fn record_thread_rows(&self, rows: usize) {
        self.thread_rows_read.fetch_add(rows, Ordering::Relaxed);
        self.thread_rows_queries.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn record_snapshot_activity_rows(&self, rows: usize) {
        self.snapshot_activity_rows_read
            .fetch_add(rows, Ordering::Relaxed);
    }

    pub(crate) fn record_point_row_read(&self) {
        self.point_rows_read.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn record_row_snapshot_read(&self) {
        self.row_snapshot_reads.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn commit_write_count(&self) -> usize {
        self.commit_writes.load(Ordering::Relaxed)
    }

    pub(crate) fn commit_write_bytes(&self) -> usize {
        self.commit_bytes.load(Ordering::Relaxed)
    }

    pub(crate) fn reset_commit_write_stats(&self) {
        self.commit_writes.store(0, Ordering::Relaxed);
        self.commit_bytes.store(0, Ordering::Relaxed);
    }

    pub(crate) fn record_commit_write(
        &self,
        result: &Result<CommitResult, StoreTaskError>,
        bytes: usize,
    ) {
        if result.as_ref().is_ok_and(|result| !result.repeat) {
            self.commit_writes.fetch_add(1, Ordering::Relaxed);
            self.commit_bytes.fetch_add(bytes, Ordering::Relaxed);
        }
    }
}

pub(crate) fn commit_write_bytes(request: &CommitRequest) -> usize {
    let mut bytes = request.reply_text.as_deref().map_or(0, str::len);
    for event in &request.events {
        bytes = bytes.saturating_add(event.payload.len());
    }
    for change in &request.read_model_changes {
        if let raktar_store::ReadModelChange::Put { record_text, .. } = change {
            bytes = bytes.saturating_add(record_text.len());
        }
    }
    bytes
}

impl crate::store_task::StoreHandle {
    pub fn row_snapshot_read_count(&self) -> usize {
        self.counters.row_snapshot_read_count()
    }
}
