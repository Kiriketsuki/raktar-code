//! Approval hold filtering and decline-before-send helpers on TimelineModel.

use std::collections::BTreeSet;

use raktar_client::ApprovalDecision;

use crate::approval_card::{ApprovalAnswerPort, PendingApprovalRequest};
use crate::approval_decline::PendingRequestSnapshot;
use crate::timeline_model::TimelineModel;
use crate::timeline_rows::TimelineRow;

const PENDING_REQUESTS_FIELD: &str = "pending_requests";
const REQUEST_ID_FIELD: &str = "request_id";
const ANSWER_STATE_FIELD: &str = "answer_state";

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

    pub fn visible_live_approval_count(&self) -> usize {
        self.rows
            .iter()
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
        for row in &self.rows {
            let TimelineRow::Approval(approval) = row else {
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
