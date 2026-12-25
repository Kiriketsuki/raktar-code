//! Approval hold filtering and decline-before-send helpers on TimelineModel.

use std::collections::BTreeSet;

use raktar_client::ApprovalDecision;
use serde_json::Value;

use crate::approval_card::{
    APPROVAL_ROW_STATUS_WAITING, ApprovalAnswerPort, PendingApprovalRequest,
};
use crate::approval_decline::PendingRequestSnapshot;
use crate::route_view::ItemOverrides;
use crate::timeline_model::TimelineModel;
use crate::timeline_rows::TimelineRow;

const PENDING_REQUESTS_FIELD: &str = "pending_requests";
const REQUEST_ID_FIELD: &str = "request_id";
const ANSWER_STATE_FIELD: &str = "answer_state";
const ITEM_ID_FIELD: &str = "item_id";
const TYPE_FIELD: &str = "type";
const STATUS_FIELD: &str = "status";
const BODY_FIELD: &str = "body";
const ITEM_TYPE_APPROVAL_REQUEST: &str = "approval_request";

impl TimelineModel {
    pub fn held_approvals(&self) -> &BTreeSet<String> {
        &self.held_approvals
    }

    pub fn set_held_approvals(&mut self, held: BTreeSet<String>) -> bool {
        if self.held_approvals == held {
            return false;
        }
        self.held_approvals = held;
        self.rebuild_rows_for_approval_hold();
        true
    }

    pub(crate) fn approval_card_indices(&self) -> &[usize] {
        &self.approval_card_indices
    }

    pub fn visible_live_approval_count(&self) -> usize {
        self.approval_card_indices
            .iter()
            .filter_map(|&index| self.rows.get(index))
            .filter(|row| match row {
                TimelineRow::Approval(approval) => {
                    approval.shows_card()
                        && !self.held_approvals.contains(&approval.request_id)
                        && approval
                            .pending
                            .as_ref()
                            .is_some_and(PendingApprovalRequest::is_live)
                        && !self.answers.answer_unavailable(&approval.request_id)
                }
                _ => false,
            })
            .count()
    }

    pub fn approval_send_snapshot(&self, held: &BTreeSet<String>) -> Vec<PendingRequestSnapshot> {
        let mut snapshots = Vec::new();
        let mut seen = BTreeSet::new();
        for &index in &self.approval_card_indices {
            let Some(TimelineRow::Approval(approval)) = self.rows.get(index) else {
                continue;
            };
            if !approval.shows_card() {
                continue;
            }
            let Some(record) = approval.pending.as_ref() else {
                continue;
            };
            let request_id = approval.request_id.clone();
            let live = record.is_live() && !self.answers.answer_unavailable(&request_id);
            let visible = !held.contains(&request_id);
            let other_answer_in_flight = self.answers.is_running(&request_id);
            seen.insert(request_id.clone());
            snapshots.push(PendingRequestSnapshot {
                request_id,
                live,
                visible,
                other_answer_in_flight,
            });
        }
        self.append_hidden_pending_snapshots(&seen, &mut snapshots);
        snapshots
    }

    pub fn running_approval_ids(&self, thread_id: &str) -> BTreeSet<String> {
        self.answers.running_request_ids(thread_id)
    }

    pub fn start_decline_answer(
        &mut self,
        command_id: String,
        thread_id: &str,
        request_id: &str,
        port: &mut (impl ApprovalAnswerPort + ?Sized),
    ) -> Result<(), String> {
        self.answers.start_external_answer(
            command_id,
            thread_id.to_string(),
            request_id.to_string(),
            ApprovalDecision::Decline,
            port,
        )
    }

    fn append_hidden_pending_snapshots(
        &self,
        seen: &BTreeSet<String>,
        snapshots: &mut Vec<PendingRequestSnapshot>,
    ) {
        let Some(content) = self.content.as_deref() else {
            return;
        };
        let Some(pending) = content
            .get(PENDING_REQUESTS_FIELD)
            .and_then(serde_json::Value::as_array)
        else {
            return;
        };
        for value in pending {
            let Some(request_id) = value
                .get(REQUEST_ID_FIELD)
                .and_then(serde_json::Value::as_str)
            else {
                continue;
            };
            if seen.contains(request_id) {
                continue;
            }
            let answer_state = value
                .get(ANSWER_STATE_FIELD)
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let live = answer_state == crate::approval_card::APPROVAL_ANSWER_LIVE
                && !self.answers.answer_unavailable(request_id);
            let other_answer_in_flight = self.answers.is_running(request_id);
            snapshots.push(PendingRequestSnapshot {
                request_id: request_id.to_string(),
                live,
                visible: false,
                other_answer_in_flight,
            });
        }
    }
}

pub(super) fn pending_request_ids(values: &[Value]) -> Vec<String> {
    values
        .iter()
        .filter_map(|value| {
            value
                .get(REQUEST_ID_FIELD)
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect()
}

pub(super) fn approval_row_for(
    rows: &[TimelineRow],
    request_id: &str,
) -> Option<crate::approval_card::ApprovalRow> {
    rows.iter().find_map(|row| match row {
        TimelineRow::Approval(approval)
            if approval.request_id == request_id && approval.shows_card() =>
        {
            Some(approval.clone())
        }
        _ => None,
    })
}

pub(super) fn filter_held_requests(
    pending_requests: &[Value],
    items: &[Value],
    held: &BTreeSet<String>,
    overrides: Option<&ItemOverrides>,
) -> (Vec<Value>, Vec<Value>) {
    let filtered_pending = pending_requests
        .iter()
        .filter(|value| {
            value
                .get(REQUEST_ID_FIELD)
                .and_then(Value::as_str)
                .is_none_or(|id| !held.contains(id))
        })
        .cloned()
        .collect();
    let filtered_items = items
        .iter()
        .filter(|item| !is_held_waiting_approval_item(item, held, overrides))
        .cloned()
        .collect();
    (filtered_pending, filtered_items)
}

fn is_held_waiting_approval_item(
    item: &Value,
    held: &BTreeSet<String>,
    overrides: Option<&ItemOverrides>,
) -> bool {
    let effective = item
        .get(ITEM_ID_FIELD)
        .and_then(Value::as_str)
        .and_then(|id| overrides.and_then(|map| map.get(id)))
        .unwrap_or(item);
    if effective.get(TYPE_FIELD).and_then(Value::as_str) != Some(ITEM_TYPE_APPROVAL_REQUEST)
        || effective.get(STATUS_FIELD).and_then(Value::as_str) != Some(APPROVAL_ROW_STATUS_WAITING)
    {
        return false;
    }
    effective
        .get(BODY_FIELD)
        .and_then(|body| body.get(REQUEST_ID_FIELD))
        .and_then(Value::as_str)
        .is_some_and(|id| held.contains(id))
}
