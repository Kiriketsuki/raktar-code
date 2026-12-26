//! Encapsulated thread projection content that counts reads of the runs slice.

use std::cell::Cell;
use std::sync::Arc;

use serde_json::Value;

pub(super) const RUNS_FIELD: &str = "runs";
const ITEMS_FIELD: &str = "items";
pub(super) const PENDING_REQUESTS_FIELD: &str = "pending_requests";

#[derive(Default)]
pub(super) struct ProjectionContent {
    raw: Option<Arc<Value>>,
    run_reads: Cell<usize>,
}

impl ProjectionContent {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn clear(&mut self) {
        self.raw = None;
    }

    pub(super) fn set(&mut self, value: Option<Arc<Value>>) {
        self.raw = value;
    }

    pub(super) fn is_loaded(&self) -> bool {
        self.raw.is_some()
    }

    pub(super) fn ptr_tag(&self) -> usize {
        self.raw
            .as_ref()
            .map(|content| Arc::as_ptr(content) as usize)
            .unwrap_or(0)
    }

    pub(super) fn ptr_eq_option(&self, other: Option<&Arc<Value>>) -> bool {
        match (&self.raw, other) {
            (Some(left), Some(right)) => Arc::ptr_eq(left, right),
            (None, None) => true,
            _ => false,
        }
    }

    pub(super) fn runs(&self) -> &[Value] {
        let runs = self
            .raw
            .as_deref()
            .map(|content| array_field(content, RUNS_FIELD))
            .unwrap_or(&[]);
        self.run_reads
            .set(self.run_reads.get().saturating_add(runs.len()));
        runs
    }

    pub(super) fn items(&self) -> &[Value] {
        self.raw
            .as_deref()
            .map(|content| array_field(content, ITEMS_FIELD))
            .unwrap_or(&[])
    }

    pub(super) fn pending_requests(&self) -> &[Value] {
        self.raw
            .as_deref()
            .map(|content| array_field(content, PENDING_REQUESTS_FIELD))
            .unwrap_or(&[])
    }

    pub(super) fn reset_run_reads(&self) {
        self.run_reads.set(0);
    }

    pub(super) fn run_reads(&self) -> usize {
        self.run_reads.get()
    }
}

pub(super) fn array_field<'a>(content: &'a Value, field: &str) -> &'a [Value] {
    content
        .get(field)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}
