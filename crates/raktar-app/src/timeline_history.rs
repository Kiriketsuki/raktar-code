//! Pure older history paging state and item merge helpers of spec 11 B30 to B35 and E12 to E14.

use std::collections::HashMap;

use raktar_client::{ClientError, ClientErrorKind};
use raktar_wire::ErrorTag;
use serde_json::Value;

use crate::timeline_history_texts::{HISTORY_INVALID_CURSOR_REASON, HISTORY_UNKNOWN_THREAD_REASON};

/// Distance from the top edge that starts automatic history loading, in logical pixels.
pub const HISTORY_AUTO_LOAD_BAND: f32 = crate::theme::TIMELINE_HISTORY_TOP_BAND;
/// Tolerance in logical pixels when settling the prepend anchor gap.
pub const ANCHOR_GAP_EPSILON: f32 = 0.5;
/// Hard pass cap so anchor gap settling never loops on clamped lists.
pub const ANCHOR_GAP_MAX_PASSES: u8 = 6;

const ITEM_ID_FIELD: &str = "item_id";
const ORDINAL_FIELD: &str = "ordinal";
const DETAILS_REASON_FIELD: &str = "reason";
const UNKNOWN_THREAD_REASON: &str = "unknown-thread";
const INVALID_CURSOR_REASON: &str = "invalid-cursor";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum HistoryPhase {
    #[default]
    Hidden,
    Ready {
        token: String,
    },
    Loading {
        request_id: u64,
        token: String,
    },
    Failed {
        token: String,
        reason: String,
    },
}

impl HistoryPhase {
    pub fn is_visible(&self) -> bool {
        !matches!(self, Self::Hidden)
    }

    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Loading { .. })
    }

    pub fn is_failed(&self) -> bool {
        matches!(self, Self::Failed { .. })
    }

    pub fn token(&self) -> Option<&str> {
        match self {
            Self::Hidden => None,
            Self::Ready { token } | Self::Loading { token, .. } | Self::Failed { token, .. } => {
                Some(token.as_str())
            }
        }
    }

    pub fn failure_reason(&self) -> Option<&str> {
        match self {
            Self::Failed { reason, .. } => Some(reason.as_str()),
            Self::Hidden | Self::Ready { .. } | Self::Loading { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryLoadRequest {
    pub request_id: u64,
    pub thread_id: String,
    pub token: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryPageOutcome {
    pub items: Vec<Value>,
    pub next_cursor: Option<String>,
    pub has_older_items: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HistoryFinishOutcome {
    Ignored,
    AppliedItems(Vec<Value>),
    AppliedNoRows,
    Failed,
}

pub trait HistoryLoadPort {
    fn start_history_load(&mut self, request: HistoryLoadRequest) -> Result<(), String>;
}

#[derive(Debug, Clone, Default)]
pub struct HistoryState {
    thread_id: Option<String>,
    snapshot_has_older: bool,
    snapshot_token: Option<String>,
    phase: HistoryPhase,
    next_request_id: u64,
}

impl HistoryState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn phase(&self) -> &HistoryPhase {
        &self.phase
    }

    /// Reset state for a newly opened thread while keeping request ids monotonic.
    pub fn open_thread(&mut self, thread_id: Option<String>) {
        self.thread_id = thread_id;
        self.snapshot_has_older = false;
        self.snapshot_token = None;
        self.phase = HistoryPhase::Hidden;
    }

    /// Sync with the snapshot boundary. Returns true when the caller must clear loaded older rows.
    pub fn sync_snapshot(
        &mut self,
        thread_id: &str,
        has_older_items: bool,
        older_page_token: Option<&str>,
    ) -> bool {
        let normalized = normalize_token(has_older_items, older_page_token);
        let same_boundary = self.thread_id.as_deref() == Some(thread_id)
            && self.snapshot_has_older == normalized.is_some()
            && self.snapshot_token == normalized;
        if same_boundary {
            return false;
        }
        self.thread_id = Some(thread_id.to_string());
        self.snapshot_has_older = normalized.is_some();
        self.snapshot_token = normalized.clone();
        self.phase = ready_or_hidden(normalized);
        true
    }

    /// Start a page load from the manual button or retry control. Spec 11 B31, B32, B35.
    pub fn request_manual(&mut self) -> Option<HistoryLoadRequest> {
        let token = match &self.phase {
            HistoryPhase::Ready { token } | HistoryPhase::Failed { token, .. } => token.clone(),
            HistoryPhase::Hidden | HistoryPhase::Loading { .. } => return None,
        };
        self.begin_loading(token)
    }

    /// Start a page load when scrolling near the top. Waits after a failure. Spec 11 B31, B35.
    pub fn request_near_top(&mut self, distance_from_top: f32) -> Option<HistoryLoadRequest> {
        if !distance_from_top.is_finite() || distance_from_top > HISTORY_AUTO_LOAD_BAND {
            return None;
        }
        let token = match &self.phase {
            HistoryPhase::Ready { token } => token.clone(),
            HistoryPhase::Hidden | HistoryPhase::Loading { .. } | HistoryPhase::Failed { .. } => {
                return None;
            }
        };
        self.begin_loading(token)
    }

    /// Apply a finished page reply if it still matches the active load. Spec 11 B33 to B35, E12 to E14.
    pub fn finish(
        &mut self,
        request_id: u64,
        thread_id: &str,
        request_token: &str,
        result: Result<HistoryPageOutcome, String>,
    ) -> HistoryFinishOutcome {
        let matches_active = self.thread_id.as_deref() == Some(thread_id)
            && matches!(
                &self.phase,
                HistoryPhase::Loading {
                    request_id: active_id,
                    token,
                } if *active_id == request_id && token == request_token
            );
        if !matches_active {
            return HistoryFinishOutcome::Ignored;
        }
        match result {
            Ok(page) => {
                let next_token = normalize_token(page.has_older_items, page.next_cursor.as_deref())
                    .filter(|next| !(page.items.is_empty() && next == request_token));
                self.phase = ready_or_hidden(next_token);
                if page.items.is_empty() {
                    HistoryFinishOutcome::AppliedNoRows
                } else {
                    HistoryFinishOutcome::AppliedItems(page.items)
                }
            }
            Err(reason) => {
                self.phase = HistoryPhase::Failed {
                    token: request_token.to_string(),
                    reason,
                };
                HistoryFinishOutcome::Failed
            }
        }
    }

    fn begin_loading(&mut self, token: String) -> Option<HistoryLoadRequest> {
        let thread_id = self.thread_id.clone()?;
        self.next_request_id = self.next_request_id.wrapping_add(1);
        let request_id = self.next_request_id;
        self.phase = HistoryPhase::Loading {
            request_id,
            token: token.clone(),
        };
        Some(HistoryLoadRequest {
            request_id,
            thread_id,
            token,
        })
    }
}

/// Merge a newly fetched page before existing older rows. Existing rows win on duplicate id.
pub fn merge_older_items(existing_older: &[Value], page_items: Vec<Value>) -> Vec<Value> {
    merge_items(page_items, existing_older)
}

/// Combine loaded older rows before current snapshot rows. Current rows win on duplicate id.
pub fn combine_timeline_items(older_items: &[Value], current_items: &[Value]) -> Vec<Value> {
    merge_items(older_items.iter().cloned(), current_items)
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnchorGapTarget {
    row_id: String,
    wanted_gap: f32,
    passes: u8,
    last_abs_error: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AnchorGapSample {
    AnchorGap(f32),
    PreviousHeight(f32),
    NeitherMeasured,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AnchorGapAction {
    ScrollBy(f32),
    ScrollToPreviousOffset(f32),
    Reanchor { back_by: f32 },
    WaitForParse,
    Clear,
}

impl AnchorGapTarget {
    pub fn new(row_id: String, wanted_gap: f32) -> Option<Self> {
        if !wanted_gap.is_finite() || wanted_gap <= ANCHOR_GAP_EPSILON {
            return None;
        }
        Some(Self {
            row_id,
            wanted_gap,
            passes: 0,
            last_abs_error: None,
        })
    }

    pub fn row_id(&self) -> &str {
        &self.row_id
    }

    pub fn wanted_gap(&self) -> f32 {
        self.wanted_gap
    }

    pub fn reset_progress(&mut self) {
        self.passes = 0;
        self.last_abs_error = None;
    }

    pub fn step(&mut self, sample: AnchorGapSample, pending_parse: bool) -> AnchorGapAction {
        match sample {
            AnchorGapSample::AnchorGap(actual_gap) => self.step_anchor(actual_gap, pending_parse),
            AnchorGapSample::PreviousHeight(prev_height) => self.step_previous(prev_height),
            AnchorGapSample::NeitherMeasured => self.step_reanchor(),
        }
    }

    fn step_anchor(&mut self, actual_gap: f32, pending_parse: bool) -> AnchorGapAction {
        if !actual_gap.is_finite() {
            return AnchorGapAction::Clear;
        }
        let error = actual_gap - self.wanted_gap;
        let abs_error = error.abs();
        if abs_error <= ANCHOR_GAP_EPSILON {
            self.last_abs_error = None;
            return if pending_parse {
                AnchorGapAction::WaitForParse
            } else {
                AnchorGapAction::Clear
            };
        }
        let clamped = self
            .last_abs_error
            .is_some_and(|prev| abs_error >= prev - ANCHOR_GAP_EPSILON);
        if clamped {
            return if pending_parse {
                AnchorGapAction::WaitForParse
            } else {
                AnchorGapAction::Clear
            };
        }
        if self.passes >= ANCHOR_GAP_MAX_PASSES {
            return AnchorGapAction::Clear;
        }
        self.passes = self.passes.saturating_add(1);
        self.last_abs_error = Some(abs_error);
        AnchorGapAction::ScrollBy(error)
    }

    fn step_previous(&mut self, prev_height: f32) -> AnchorGapAction {
        if !prev_height.is_finite() || self.passes >= ANCHOR_GAP_MAX_PASSES {
            return AnchorGapAction::Clear;
        }
        self.passes = self.passes.saturating_add(1);
        self.last_abs_error = None;
        AnchorGapAction::ScrollToPreviousOffset((prev_height - self.wanted_gap).max(0.0))
    }

    fn step_reanchor(&mut self) -> AnchorGapAction {
        if self.passes >= ANCHOR_GAP_MAX_PASSES {
            return AnchorGapAction::Clear;
        }
        self.passes = self.passes.saturating_add(1);
        self.last_abs_error = None;
        AnchorGapAction::Reanchor {
            back_by: self.wanted_gap,
        }
    }
}

/// Convert a client error into a short plain failure reason. Spec 11 E12.
pub fn history_failure_reason(error: &ClientError) -> String {
    match error.kind() {
        ClientErrorKind::Server(payload) => {
            let reason = payload
                .details
                .as_ref()
                .and_then(|details| details.get(DETAILS_REASON_FIELD))
                .and_then(Value::as_str);
            match (payload.tag, reason) {
                (ErrorTag::NotFound, Some(UNKNOWN_THREAD_REASON)) => {
                    HISTORY_UNKNOWN_THREAD_REASON.to_string()
                }
                (ErrorTag::InvalidRequest, Some(INVALID_CURSOR_REASON)) => {
                    HISTORY_INVALID_CURSOR_REASON.to_string()
                }
                _ if !payload.message.trim().is_empty() => payload.message.clone(),
                _ => payload.tag.as_str().to_string(),
            }
        }
        ClientErrorKind::Transport
        | ClientErrorKind::Protocol
        | ClientErrorKind::Input
        | ClientErrorKind::Runtime => {
            if error.message().trim().is_empty() {
                error.tag().to_string()
            } else {
                error.message().to_string()
            }
        }
    }
}

fn normalize_token(has_older_items: bool, token: Option<&str>) -> Option<String> {
    if !has_older_items {
        return None;
    }
    token.filter(|value| !value.is_empty()).map(str::to_string)
}

fn ready_or_hidden(token: Option<String>) -> HistoryPhase {
    match token {
        Some(token) => HistoryPhase::Ready { token },
        None => HistoryPhase::Hidden,
    }
}

fn merge_items(older: impl IntoIterator<Item = Value>, newer: &[Value]) -> Vec<Value> {
    let mut combined: Vec<Value> = older.into_iter().collect();
    combined.extend(newer.iter().cloned());
    let mut last_by_id: HashMap<String, usize> = HashMap::new();
    for (index, item) in combined.iter().enumerate() {
        if let Some(id) = item_id_of(item) {
            last_by_id.insert(id.to_string(), index);
        }
    }
    let mut merged: Vec<Value> = combined
        .into_iter()
        .enumerate()
        .filter(|(index, item)| match item_id_of(item) {
            Some(id) => last_by_id.get(id) == Some(index),
            None => true,
        })
        .map(|(_, item)| item)
        .collect();
    merged.sort_by_key(ordinal_sort_key);
    merged
}

fn item_id_of(item: &Value) -> Option<&str> {
    item.get(ITEM_ID_FIELD).and_then(Value::as_str)
}

fn ordinal_sort_key(item: &Value) -> (u8, u64) {
    match item.get(ORDINAL_FIELD).and_then(Value::as_u64) {
        Some(ordinal) => (0, ordinal),
        None => (1, 0),
    }
}
