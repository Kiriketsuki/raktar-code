//! Pure decline-before-send state machine of spec 12 B24 to B28, B33, B36 and E12.

use std::collections::{BTreeSet, VecDeque};
use std::fmt;

use crate::approval_texts::{APPROVAL_CONNECTION_NOT_READY_REASON, APPROVAL_MISSING_RIGHT_REASON};
use crate::local_state::{ThreadTextKey, debug_text_len};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingRequestSnapshot {
    pub request_id: String,
    pub live: bool,
    pub visible: bool,
    pub other_answer_in_flight: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct DeclineStartInput {
    pub key: ThreadTextKey,
    pub active_thread_id: Option<String>,
    pub raw_text: String,
    pub pending_requests: Vec<PendingRequestSnapshot>,
    pub connection_ready: bool,
    pub has_state_operate: bool,
    pub needs_mode_command: bool,
}

impl fmt::Debug for DeclineStartInput {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeclineStartInput")
            .field("key", &self.key)
            .field("active_thread_id", &self.active_thread_id)
            .field("raw_text_len", &debug_text_len(&self.raw_text))
            .field("pending_requests", &self.pending_requests)
            .field("connection_ready", &self.connection_ready)
            .field("has_state_operate", &self.has_state_operate)
            .field("needs_mode_command", &self.needs_mode_command)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeclineOutcome {
    Accepted,
    Refused { reason: String },
    RequestEnded,
    RequestUnavailable,
    UnknownRequest,
    TimeLimit,
    ConnectionLost { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeclineNotice {
    AnswerFailed { reason: String },
    RequestEnded,
    RunStopped,
    ModeChanged,
    RequestUnavailable,
    UnknownRequest,
    TimeLimit,
    ConnectionLost { reason: String },
    OtherAnswerInFlight,
    NewRequestArrived,
    TextChanged,
    SecondSendWhileDeclining,
}

#[derive(Clone, PartialEq, Eq)]
pub enum DeclineAction {
    EndHold {
        thread_id: String,
    },
    FlushDraft {
        key: ThreadTextKey,
    },
    SendDecline {
        command_id: String,
        thread_id: String,
        request_id: String,
    },
    SendMessage {
        key: ThreadTextKey,
        text: String,
    },
    PushNotice(DeclineNotice),
}

impl fmt::Debug for DeclineAction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EndHold { thread_id } => formatter
                .debug_struct("EndHold")
                .field("thread_id", thread_id)
                .finish(),
            Self::FlushDraft { key } => formatter
                .debug_struct("FlushDraft")
                .field("key", key)
                .finish(),
            Self::SendDecline {
                command_id,
                thread_id,
                request_id,
            } => formatter
                .debug_struct("SendDecline")
                .field("command_id", command_id)
                .field("thread_id", thread_id)
                .field("request_id", request_id)
                .finish(),
            Self::SendMessage { key, text } => formatter
                .debug_struct("SendMessage")
                .field("key", key)
                .field("text_len", &debug_text_len(text))
                .finish(),
            Self::PushNotice(notice) => formatter.debug_tuple("PushNotice").field(notice).finish(),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum DeclineEvent {
    Start(DeclineStartInput),
    ModeSucceeded {
        key: ThreadTextKey,
        current_pending: BTreeSet<String>,
        other_running: BTreeSet<String>,
        connection_ready: bool,
        mode_change_pending: bool,
    },
    ModeAborted {
        key: ThreadTextKey,
    },
    AnswerFinished {
        command_id: String,
        outcome: DeclineOutcome,
        other_running: BTreeSet<String>,
        connection_ready: bool,
        mode_change_pending: bool,
    },
    PendingUpdated {
        key: ThreadTextKey,
        pending_ids: BTreeSet<String>,
        run_ended: bool,
    },
    RunStopped {
        key: ThreadTextKey,
    },
    TextChanged {
        key: ThreadTextKey,
        raw_text: String,
    },
    ActiveThreadChanged {
        active_thread_id: Option<String>,
    },
    ConnectionChanged {
        ready: bool,
    },
    OtherAnswerStarted {
        key: ThreadTextKey,
        request_id: String,
    },
    SecondSend {
        has_text: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InFlightDecline {
    command_id: String,
    request_id: String,
}

#[derive(Clone, PartialEq, Eq)]
struct DeclineRun {
    key: ThreadTextKey,
    raw_text: String,
    remaining: VecDeque<String>,
    known_pending: BTreeSet<String>,
    has_state_operate: bool,
    stop_reason: Option<DeclineNotice>,
}

#[derive(Clone, PartialEq, Eq, Default)]
enum DeclineState {
    #[default]
    Idle,
    WaitingMode(DeclineRun),
    Declining {
        run: DeclineRun,
        in_flight: InFlightDecline,
    },
}

struct AdvanceContext<'a> {
    other_running: &'a BTreeSet<String>,
    connection_ready: bool,
    mode_change_pending: bool,
}

#[derive(Default)]
pub struct DeclineMachine {
    state: DeclineState,
}

impl DeclineMachine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_active(&self) -> bool {
        !matches!(self.state, DeclineState::Idle)
    }

    pub fn is_waiting_mode(&self) -> bool {
        matches!(self.state, DeclineState::WaitingMode(_))
    }

    pub fn has_command(&self, command_id: &str) -> bool {
        matches!(
            &self.state,
            DeclineState::Declining { in_flight, .. } if in_flight.command_id == command_id
        )
    }

    pub fn on_event(
        &mut self,
        event: DeclineEvent,
        make_command_id: &mut impl FnMut() -> Result<String, String>,
    ) -> Vec<DeclineAction> {
        match event {
            DeclineEvent::Start(input) => self.on_start(input, make_command_id),
            DeclineEvent::ModeSucceeded {
                key,
                current_pending,
                other_running,
                connection_ready,
                mode_change_pending,
            } => {
                let ctx = AdvanceContext {
                    other_running: &other_running,
                    connection_ready,
                    mode_change_pending,
                };
                self.on_mode_succeeded(&key, &current_pending, ctx, make_command_id)
            }
            DeclineEvent::ModeAborted { key } => self.on_mode_aborted(&key),
            DeclineEvent::AnswerFinished {
                command_id,
                outcome,
                other_running,
                connection_ready,
                mode_change_pending,
            } => {
                let ctx = AdvanceContext {
                    other_running: &other_running,
                    connection_ready,
                    mode_change_pending,
                };
                self.on_answer_finished(&command_id, outcome, ctx, make_command_id)
            }
            other => self.on_status_event(other),
        }
    }

    fn on_status_event(&mut self, event: DeclineEvent) -> Vec<DeclineAction> {
        match event {
            DeclineEvent::PendingUpdated {
                key,
                pending_ids,
                run_ended,
            } => self.on_pending_updated(&key, &pending_ids, run_ended),
            DeclineEvent::RunStopped { key } => self.on_run_stopped(&key),
            DeclineEvent::TextChanged { key, raw_text } => {
                self.on_text_changed(&key, &raw_text);
                Vec::new()
            }
            DeclineEvent::ActiveThreadChanged { active_thread_id } => {
                self.on_active_thread_changed(active_thread_id.as_deref())
            }
            DeclineEvent::ConnectionChanged { ready } => self.on_connection_changed(ready),
            DeclineEvent::OtherAnswerStarted { key, request_id } => {
                self.on_other_answer_started(&key, &request_id);
                Vec::new()
            }
            DeclineEvent::SecondSend { has_text } => self.on_second_send(has_text),
            DeclineEvent::Start(_)
            | DeclineEvent::ModeSucceeded { .. }
            | DeclineEvent::ModeAborted { .. }
            | DeclineEvent::AnswerFinished { .. } => Vec::new(),
        }
    }

    fn on_start(
        &mut self,
        input: DeclineStartInput,
        make_command_id: &mut impl FnMut() -> Result<String, String>,
    ) -> Vec<DeclineAction> {
        if self.is_active() {
            return Vec::new();
        }
        if !input.needs_mode_command
            && input.active_thread_id.as_deref() != Some(input.key.thread_id.as_str())
        {
            return vec![DeclineAction::SendMessage {
                key: input.key,
                text: input.raw_text,
            }];
        }
        let end_hold = DeclineAction::EndHold {
            thread_id: input.key.thread_id.clone(),
        };
        let targets: Vec<&PendingRequestSnapshot> = input
            .pending_requests
            .iter()
            .filter(|request| request.visible && request.live)
            .collect();
        if !targets.is_empty()
            && let Some(notice) = start_blocker(&input, &targets)
        {
            return vec![end_hold, DeclineAction::PushNotice(notice)];
        }
        let run = build_run(&input, &targets);
        if input.needs_mode_command {
            let flush = DeclineAction::FlushDraft { key: input.key };
            self.state = DeclineState::WaitingMode(run);
            return vec![end_hold, flush];
        }
        self.start_without_mode(run, input.connection_ready, make_command_id)
    }

    fn start_without_mode(
        &mut self,
        run: DeclineRun,
        connection_ready: bool,
        make_command_id: &mut impl FnMut() -> Result<String, String>,
    ) -> Vec<DeclineAction> {
        let end_hold = DeclineAction::EndHold {
            thread_id: run.key.thread_id.clone(),
        };
        if run.remaining.is_empty() {
            return vec![
                end_hold,
                DeclineAction::SendMessage {
                    key: run.key,
                    text: run.raw_text,
                },
            ];
        }
        let mut actions = vec![
            end_hold,
            DeclineAction::FlushDraft {
                key: run.key.clone(),
            },
        ];
        let empty = BTreeSet::new();
        let ctx = AdvanceContext {
            other_running: &empty,
            connection_ready,
            mode_change_pending: false,
        };
        actions.extend(self.advance_run(run, ctx, make_command_id));
        actions
    }

    fn on_mode_succeeded(
        &mut self,
        key: &ThreadTextKey,
        current_pending: &BTreeSet<String>,
        ctx: AdvanceContext<'_>,
        make_command_id: &mut impl FnMut() -> Result<String, String>,
    ) -> Vec<DeclineAction> {
        let matches = matches!(&self.state, DeclineState::WaitingMode(run) if &run.key == key);
        if !matches {
            return Vec::new();
        }
        let DeclineState::WaitingMode(mut run) = std::mem::take(&mut self.state) else {
            return Vec::new();
        };
        if current_pending
            .iter()
            .any(|id| !run.known_pending.contains(id))
        {
            set_stop_reason(&mut run, DeclineNotice::NewRequestArrived);
        }
        if let Some(notice) = run.stop_reason {
            return vec![DeclineAction::PushNotice(notice)];
        }
        run.remaining.retain(|id| current_pending.contains(id));
        if !run.remaining.is_empty() && !run.has_state_operate {
            return vec![DeclineAction::PushNotice(DeclineNotice::AnswerFailed {
                reason: APPROVAL_MISSING_RIGHT_REASON.to_string(),
            })];
        }
        self.advance_run(run, ctx, make_command_id)
    }

    fn on_mode_aborted(&mut self, key: &ThreadTextKey) -> Vec<DeclineAction> {
        if matches!(&self.state, DeclineState::WaitingMode(run) if &run.key == key) {
            self.state = DeclineState::Idle;
        }
        Vec::new()
    }

    fn on_answer_finished(
        &mut self,
        command_id: &str,
        outcome: DeclineOutcome,
        ctx: AdvanceContext<'_>,
        make_command_id: &mut impl FnMut() -> Result<String, String>,
    ) -> Vec<DeclineAction> {
        if !self.has_command(command_id) {
            return Vec::new();
        }
        let DeclineState::Declining { run, .. } = std::mem::take(&mut self.state) else {
            return Vec::new();
        };
        if let Some(notice) = outcome_failure_notice(outcome) {
            return vec![DeclineAction::PushNotice(run.stop_reason.unwrap_or(notice))];
        }
        self.advance_run(run, ctx, make_command_id)
    }

    fn advance_run(
        &mut self,
        mut run: DeclineRun,
        ctx: AdvanceContext<'_>,
        make_command_id: &mut impl FnMut() -> Result<String, String>,
    ) -> Vec<DeclineAction> {
        if let Some(notice) = run.stop_reason {
            return vec![DeclineAction::PushNotice(notice)];
        }
        if has_running_target(&run.remaining, ctx.other_running) {
            return notice_action(DeclineNotice::OtherAnswerInFlight);
        }
        let Some(request_id) = run.remaining.pop_front() else {
            return finish_or_block_mode(run, ctx.mode_change_pending);
        };
        if !ctx.connection_ready {
            return notice_action(DeclineNotice::ConnectionLost {
                reason: String::new(),
            });
        }
        let command_id = match make_command_id() {
            Ok(id) => id,
            Err(reason) => return notice_action(DeclineNotice::AnswerFailed { reason }),
        };
        let thread_id = run.key.thread_id.clone();
        self.state = DeclineState::Declining {
            run,
            in_flight: InFlightDecline {
                command_id: command_id.clone(),
                request_id: request_id.clone(),
            },
        };
        vec![DeclineAction::SendDecline {
            command_id,
            thread_id,
            request_id,
        }]
    }

    fn on_pending_updated(
        &mut self,
        key: &ThreadTextKey,
        pending_ids: &BTreeSet<String>,
        run_ended: bool,
    ) -> Vec<DeclineAction> {
        let new_request = self.active_run_mut(key).is_some_and(|run| {
            if pending_ids.iter().any(|id| !run.known_pending.contains(id)) {
                set_stop_reason(run, DeclineNotice::NewRequestArrived);
                true
            } else {
                false
            }
        });
        if new_request || !run_ended {
            return Vec::new();
        }
        let should_end = matches!(
            &self.state,
            DeclineState::Declining { run, in_flight }
                if &run.key == key && !pending_ids.contains(&in_flight.request_id)
        );
        if !should_end {
            return Vec::new();
        }
        let DeclineState::Declining { run, .. } = std::mem::take(&mut self.state) else {
            return Vec::new();
        };
        vec![DeclineAction::PushNotice(
            run.stop_reason.unwrap_or(DeclineNotice::RequestEnded),
        )]
    }

    fn on_run_stopped(&mut self, key: &ThreadTextKey) -> Vec<DeclineAction> {
        let matches = match &self.state {
            DeclineState::WaitingMode(run) | DeclineState::Declining { run, .. } => &run.key == key,
            DeclineState::Idle => false,
        };
        if !matches {
            return Vec::new();
        }
        let notice = match std::mem::take(&mut self.state) {
            DeclineState::WaitingMode(run) | DeclineState::Declining { run, .. } => {
                run.stop_reason.unwrap_or(DeclineNotice::RunStopped)
            }
            DeclineState::Idle => return Vec::new(),
        };
        vec![DeclineAction::PushNotice(notice)]
    }

    fn on_text_changed(&mut self, key: &ThreadTextKey, raw_text: &str) {
        let Some(run) = self.active_run_mut(key) else {
            return;
        };
        if raw_text != run.raw_text {
            set_stop_reason(run, DeclineNotice::TextChanged);
        }
    }

    fn on_other_answer_started(&mut self, key: &ThreadTextKey, request_id: &str) {
        let Some(run) = self.active_run_mut(key) else {
            return;
        };
        if run.remaining.iter().any(|id| id == request_id) {
            set_stop_reason(run, DeclineNotice::OtherAnswerInFlight);
        }
    }

    fn on_active_thread_changed(&mut self, active_thread_id: Option<&str>) -> Vec<DeclineAction> {
        let left = match &self.state {
            DeclineState::Idle => false,
            DeclineState::WaitingMode(run) | DeclineState::Declining { run, .. } => {
                active_thread_id != Some(run.key.thread_id.as_str())
            }
        };
        if left {
            self.state = DeclineState::Idle;
        }
        Vec::new()
    }

    fn on_connection_changed(&mut self, ready: bool) -> Vec<DeclineAction> {
        if ready || !self.is_active() {
            return Vec::new();
        }
        match std::mem::take(&mut self.state) {
            DeclineState::Idle | DeclineState::WaitingMode(_) => Vec::new(),
            DeclineState::Declining { run, .. } => vec![DeclineAction::PushNotice(
                run.stop_reason.unwrap_or(DeclineNotice::ConnectionLost {
                    reason: String::new(),
                }),
            )],
        }
    }

    fn on_second_send(&self, has_text: bool) -> Vec<DeclineAction> {
        if self.is_active() && has_text {
            vec![DeclineAction::PushNotice(
                DeclineNotice::SecondSendWhileDeclining,
            )]
        } else {
            Vec::new()
        }
    }

    fn active_run_mut(&mut self, key: &ThreadTextKey) -> Option<&mut DeclineRun> {
        match &mut self.state {
            DeclineState::WaitingMode(run) | DeclineState::Declining { run, .. }
                if &run.key == key =>
            {
                Some(run)
            }
            _ => None,
        }
    }
}

fn build_run(input: &DeclineStartInput, targets: &[&PendingRequestSnapshot]) -> DeclineRun {
    let known_pending = input
        .pending_requests
        .iter()
        .map(|request| request.request_id.clone())
        .collect();
    let remaining = targets
        .iter()
        .map(|request| request.request_id.clone())
        .collect();
    DeclineRun {
        key: input.key.clone(),
        raw_text: input.raw_text.clone(),
        remaining,
        known_pending,
        has_state_operate: input.has_state_operate,
        stop_reason: None,
    }
}

fn start_blocker(
    input: &DeclineStartInput,
    targets: &[&PendingRequestSnapshot],
) -> Option<DeclineNotice> {
    if targets.iter().any(|request| request.other_answer_in_flight) {
        return Some(DeclineNotice::OtherAnswerInFlight);
    }
    if !input.has_state_operate {
        return Some(DeclineNotice::AnswerFailed {
            reason: APPROVAL_MISSING_RIGHT_REASON.to_string(),
        });
    }
    if !input.connection_ready {
        return Some(DeclineNotice::ConnectionLost {
            reason: APPROVAL_CONNECTION_NOT_READY_REASON.to_string(),
        });
    }
    None
}

fn outcome_failure_notice(outcome: DeclineOutcome) -> Option<DeclineNotice> {
    match outcome {
        DeclineOutcome::Accepted => None,
        DeclineOutcome::Refused { reason } => Some(DeclineNotice::AnswerFailed { reason }),
        DeclineOutcome::RequestEnded => Some(DeclineNotice::RequestEnded),
        DeclineOutcome::RequestUnavailable => Some(DeclineNotice::RequestUnavailable),
        DeclineOutcome::UnknownRequest => Some(DeclineNotice::UnknownRequest),
        DeclineOutcome::TimeLimit => Some(DeclineNotice::TimeLimit),
        DeclineOutcome::ConnectionLost { reason } => Some(DeclineNotice::ConnectionLost { reason }),
    }
}

fn has_running_target(remaining: &VecDeque<String>, other_running: &BTreeSet<String>) -> bool {
    remaining.iter().any(|id| other_running.contains(id))
}

fn set_stop_reason(run: &mut DeclineRun, notice: DeclineNotice) {
    if run.stop_reason.is_none() {
        run.stop_reason = Some(notice);
    }
}

fn notice_action(notice: DeclineNotice) -> Vec<DeclineAction> {
    vec![DeclineAction::PushNotice(notice)]
}

fn finish_or_block_mode(run: DeclineRun, mode_change_pending: bool) -> Vec<DeclineAction> {
    if mode_change_pending {
        return notice_action(DeclineNotice::ModeChanged);
    }
    vec![DeclineAction::SendMessage {
        key: run.key,
        text: run.raw_text,
    }]
}

#[cfg(test)]
#[path = "approval_decline_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "approval_decline_mode_tests.rs"]
mod mode_tests;
