//! Main window wiring for decline-before-send and the B28 typing hold of spec 12.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use gpui::{App, Context, Window};
use raktar_client::{ClientError, ClientErrorKind, ConnectionState, FailureReason};
use serde_json::Value;

use crate::app_lifecycle::write_thread_texts_now;
use crate::approval_card::{ApprovalAnswerError, LOCAL_SESSION_CAN_OPERATE};
use crate::approval_decline::{
    DeclineAction, DeclineEvent, DeclineMachine, DeclineNotice, DeclineOutcome, DeclineStartInput,
};
use crate::approval_decline_texts;
use crate::approval_hold::ApprovalHold;
use crate::client_ids::{new_command_id, random_id_source};
use crate::composer_texts;
use crate::local_state::ThreadTextKey;
use crate::main_window::MainWindow;
use crate::notices::{Notice, NoticeKind};
use crate::route_view::ThreadData;

const PENDING_REQUESTS_FIELD: &str = "pending_requests";
const REQUEST_ID_FIELD: &str = "request_id";

pub(crate) struct ApprovalDeclineHost {
    machines: BTreeMap<ThreadTextKey, DeclineMachine>,
    hold: ApprovalHold,
    hold_started: Instant,
    hold_timer_gen: u64,
}

impl ApprovalDeclineHost {
    pub(crate) fn new(cx: &Context<MainWindow>) -> Self {
        Self {
            machines: BTreeMap::new(),
            hold: ApprovalHold::new(),
            hold_started: cx.background_executor().now(),
            hold_timer_gen: 0,
        }
    }
}

impl MainWindow {
    pub(crate) fn is_thread_declining(&self, key: &ThreadTextKey) -> bool {
        self.composer
            .approval_decline
            .machines
            .get(key)
            .is_some_and(DeclineMachine::is_active)
    }

    pub(crate) fn is_thread_waiting_mode(&self, key: &ThreadTextKey) -> bool {
        self.composer
            .approval_decline
            .machines
            .get(key)
            .is_some_and(DeclineMachine::is_waiting_mode)
    }

    pub(crate) fn composer_approval_note(&self, cx: &App) -> Option<String> {
        let count = self
            .timeline
            .read_with(cx, |timeline, _| timeline.visible_live_approval_count());
        approval_decline_texts::composer_approval_note(count).map(str::to_string)
    }

    pub(crate) fn composer_has_active_focus(&self, window: &Window, cx: &App) -> bool {
        window.is_window_active()
            && self
                .composer_focus_handle(cx)
                .is_some_and(|handle| handle.is_focused(window))
    }

    pub(crate) fn sync_composer_focus_for_approvals(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let focused = self.composer_has_active_focus(window, cx);
        let now = self.approval_hold_now(cx);
        let changed = self
            .composer
            .approval_decline
            .hold
            .on_composer_focus_changed(focused, now);
        if changed {
            self.sync_held_approvals_to_timeline(cx);
            cx.notify();
        }
        self.schedule_approval_hold_timer(cx);
    }

    pub(crate) fn refresh_approval_hold_for_typing(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_composer_focus_for_approvals(window, cx);
        let now = self.approval_hold_now(cx);
        self.composer.approval_decline.hold.on_text_changed(now);
        self.schedule_approval_hold_timer(cx);
    }

    pub(crate) fn on_thread_text_changed_for_approvals(
        &mut self,
        key: &ThreadTextKey,
        raw_text: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_approval_hold_for_typing(window, cx);
        self.dispatch_decline_event(
            key,
            DeclineEvent::TextChanged {
                key: key.clone(),
                raw_text: raw_text.to_string(),
            },
            cx,
        );
    }

    pub(crate) fn on_other_approval_answer_started(
        &mut self,
        thread_id: &str,
        request_id: &str,
        cx: &mut Context<Self>,
    ) {
        let keys = self.decline_keys_for_thread(thread_id);
        for key in keys {
            self.dispatch_decline_event(
                &key,
                DeclineEvent::OtherAnswerStarted {
                    key: key.clone(),
                    request_id: request_id.to_string(),
                },
                cx,
            );
        }
    }

    pub(crate) fn on_run_stopped_for_approvals(&mut self, thread_id: &str, cx: &mut Context<Self>) {
        self.cancel_mode_send_for_stop(thread_id);
        let keys = self.decline_keys_for_thread(thread_id);
        for key in keys {
            self.dispatch_decline_event(&key, DeclineEvent::RunStopped { key: key.clone() }, cx);
        }
        self.sync_chooser_popup(cx);
    }

    pub(crate) fn on_active_thread_changed_for_approvals(
        &mut self,
        active_thread_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.composer.approval_decline.hold.on_thread_opened();
        self.composer.approval_decline.hold_timer_gen = self
            .composer
            .approval_decline
            .hold_timer_gen
            .wrapping_add(1);
        self.sync_held_approvals_to_timeline(cx);
        let keys: Vec<ThreadTextKey> = self
            .composer
            .approval_decline
            .machines
            .keys()
            .cloned()
            .collect();
        for key in keys {
            self.dispatch_decline_event(
                &key,
                DeclineEvent::ActiveThreadChanged {
                    active_thread_id: active_thread_id.clone(),
                },
                cx,
            );
        }
    }

    pub(crate) fn prepare_approval_hold_for_thread_data(
        &mut self,
        data: Option<&ThreadData>,
        cx: &mut Context<Self>,
    ) {
        let Some(data) = data else {
            return;
        };
        if self.current_thread_id().as_deref() != Some(data.thread_id.as_str()) {
            return;
        }
        let Some(content) = data.content() else {
            return;
        };
        let ids = projection_pending_ids(Some(content));
        let now = self.approval_hold_now(cx);
        self.composer
            .approval_decline
            .hold
            .observe_pending(&ids, now);
        self.sync_held_approvals_to_timeline(cx);
        self.schedule_approval_hold_timer(cx);
    }

    pub(crate) fn notify_decline_pending_updated(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.current_thread_key() else {
            return;
        };
        let Some(data) = self.view.thread() else {
            return;
        };
        if data.thread_id != key.thread_id {
            return;
        }
        let Some(content) = data.content() else {
            return;
        };
        let pending_ids: BTreeSet<String> =
            projection_pending_ids(Some(content)).into_iter().collect();
        self.dispatch_decline_event(
            &key,
            DeclineEvent::PendingUpdated {
                key: key.clone(),
                pending_ids,
            },
            cx,
        );
    }

    pub(crate) fn on_connection_changed_for_approvals(&mut self, cx: &mut Context<Self>) {
        let ready = self.state.connection.state == ConnectionState::Connected;
        let keys: Vec<ThreadTextKey> = self
            .composer
            .approval_decline
            .machines
            .keys()
            .cloned()
            .collect();
        for key in keys {
            self.dispatch_decline_event(&key, DeclineEvent::ConnectionChanged { ready }, cx);
        }
    }

    pub(crate) fn clear_approval_decline_for_environment(
        &mut self,
        environment_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.composer
            .approval_decline
            .machines
            .retain(|key, _| key.environment_id != environment_id);
        if crate::composer_model::thread_belongs_to_environment(
            self.current_thread_key().as_ref(),
            environment_id,
        ) {
            self.composer.approval_decline.hold.on_thread_opened();
            self.composer.approval_decline.hold_timer_gen = self
                .composer
                .approval_decline
                .hold_timer_gen
                .wrapping_add(1);
            self.sync_held_approvals_to_timeline(cx);
        }
        self.sync_chooser_popup(cx);
    }

    pub(crate) fn tick_approval_hold(&mut self, cx: &mut Context<Self>) {
        let now = self.approval_hold_now(cx);
        if self.composer.approval_decline.hold.on_tick(now) {
            self.sync_held_approvals_to_timeline(cx);
            cx.notify();
        }
    }

    pub(crate) fn on_decline_second_send(
        &mut self,
        key: &ThreadTextKey,
        has_text: bool,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_decline_event(key, DeclineEvent::SecondSend { has_text }, cx);
    }

    pub(crate) fn begin_thread_decline_send(
        &mut self,
        key: &ThreadTextKey,
        raw_text: &str,
        needs_mode_command: bool,
        cx: &mut Context<Self>,
    ) {
        // Capture visible requests BEFORE ending the B28 hold so hidden cards are never declined.
        let held = self.composer.approval_decline.hold.held_ids().clone();
        let pending_requests = self
            .timeline
            .read_with(cx, |timeline, _| timeline.approval_send_snapshot(&held));
        let input = DeclineStartInput {
            key: key.clone(),
            active_thread_id: self.current_thread_id(),
            raw_text: raw_text.to_string(),
            pending_requests,
            connection_ready: self.state.connection.state == ConnectionState::Connected,
            has_state_operate: LOCAL_SESSION_CAN_OPERATE,
            needs_mode_command,
        };
        self.dispatch_decline_event(key, DeclineEvent::Start(input), cx);
    }

    pub(crate) fn on_mode_command_succeeded_for_send(
        &mut self,
        thread_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.waiting_mode_key(thread_id) else {
            return;
        };
        let current_pending: Option<BTreeSet<String>> = self
            .view
            .thread()
            .filter(|thread| thread.thread_id == thread_id)
            .and_then(|thread| thread.content())
            .map(|content| projection_pending_ids(Some(content)).into_iter().collect());
        let other_running = self
            .timeline
            .read_with(cx, |timeline, _| timeline.running_approval_ids(thread_id));
        let connection_ready = self.state.connection.state == ConnectionState::Connected;
        let mode_change_pending = self.thread_has_pending_mode_change(thread_id);
        self.dispatch_decline_event(
            &key,
            DeclineEvent::ModeSucceeded {
                key: key.clone(),
                current_pending,
                other_running,
                connection_ready,
                mode_change_pending,
            },
            cx,
        );
    }

    pub(crate) fn on_mode_command_aborted_for_send(
        &mut self,
        thread_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.waiting_mode_key(thread_id) else {
            return;
        };
        self.dispatch_decline_event(&key, DeclineEvent::ModeAborted { key: key.clone() }, cx);
    }

    pub(crate) fn on_decline_answer_finished(
        &mut self,
        command_id: &str,
        outcome: DeclineOutcome,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.decline_key_for_command(command_id) else {
            return;
        };
        let other_running = self.timeline.read_with(cx, |timeline, _| {
            timeline.running_approval_ids(&key.thread_id)
        });
        let connection_ready = self.state.connection.state == ConnectionState::Connected;
        let mode_change_pending = self.thread_has_pending_mode_change(&key.thread_id);
        self.dispatch_decline_event(
            &key,
            DeclineEvent::AnswerFinished {
                command_id: command_id.to_string(),
                outcome,
                other_running,
                connection_ready,
                mode_change_pending,
            },
            cx,
        );
    }

    fn decline_keys_for_thread(&self, thread_id: &str) -> Vec<ThreadTextKey> {
        self.composer
            .approval_decline
            .machines
            .keys()
            .filter(|key| key.thread_id == thread_id)
            .cloned()
            .collect()
    }

    fn waiting_mode_key(&self, thread_id: &str) -> Option<ThreadTextKey> {
        self.composer
            .approval_decline
            .machines
            .iter()
            .find(|(key, machine)| key.thread_id == thread_id && machine.is_waiting_mode())
            .map(|(key, _)| key.clone())
    }

    fn decline_key_for_command(&self, command_id: &str) -> Option<ThreadTextKey> {
        self.composer
            .approval_decline
            .machines
            .iter()
            .find(|(_, machine)| machine.has_command(command_id))
            .map(|(key, _)| key.clone())
    }

    fn dispatch_decline_event(
        &mut self,
        key: &ThreadTextKey,
        event: DeclineEvent,
        cx: &mut Context<Self>,
    ) {
        let was_active = self.is_thread_declining(key);
        let mut make_id =
            || new_command_id(random_id_source).map_err(|error| error.message().to_string());
        let actions = self
            .composer
            .approval_decline
            .machines
            .entry(key.clone())
            .or_default()
            .on_event(event, &mut make_id);
        self.prune_decline_machines();
        for action in actions {
            self.apply_decline_action(action, cx);
        }
        let is_active = self.is_thread_declining(key);
        if was_active != is_active {
            self.sync_chooser_popup(cx);
            self.sync_queue_tail_only(cx);
            cx.notify();
        }
    }

    fn apply_decline_action(&mut self, action: DeclineAction, cx: &mut Context<Self>) {
        match action {
            DeclineAction::EndHold { thread_id } => self.end_hold_for_send(&thread_id, cx),
            DeclineAction::FlushDraft { .. } => write_thread_texts_now(cx),
            DeclineAction::SendDecline {
                command_id,
                thread_id,
                request_id,
            } => self.start_decline_command(command_id, thread_id, request_id, cx),
            DeclineAction::SendMessage { key, text } => {
                if self.thread_has_pending_mode_change(&key.thread_id) {
                    self.push_decline_notice(DeclineNotice::ModeChanged, cx);
                    return;
                }
                self.start_thread_send(&key, &text, cx);
            }
            DeclineAction::PushNotice(notice) => self.push_decline_notice(notice, cx),
        }
    }

    fn end_hold_for_send(&mut self, thread_id: &str, cx: &mut Context<Self>) {
        if self.current_thread_id().as_deref() != Some(thread_id) {
            return;
        }
        if self.composer.approval_decline.hold.on_send_started() {
            self.composer.approval_decline.hold_timer_gen = self
                .composer
                .approval_decline
                .hold_timer_gen
                .wrapping_add(1);
            self.sync_held_approvals_to_timeline(cx);
            cx.notify();
        }
    }

    fn start_decline_command(
        &mut self,
        command_id: String,
        thread_id: String,
        request_id: String,
        cx: &mut Context<Self>,
    ) {
        let started = self.timeline.update(cx, |timeline, cx| {
            timeline.start_decline_answer(command_id.clone(), &thread_id, &request_id, cx)
        });
        if let Err(reason) = started {
            self.on_decline_answer_finished(&command_id, DeclineOutcome::Refused { reason }, cx);
        }
        cx.notify();
    }

    fn push_decline_notice(&mut self, notice: DeclineNotice, cx: &mut Context<Self>) {
        match notice {
            DeclineNotice::SecondSendWhileDeclining => self.push_pending_send_notice(cx),
            other => self.push_notice(decline_error_notice(other), cx),
        }
    }

    fn prune_decline_machines(&mut self) {
        self.composer
            .approval_decline
            .machines
            .retain(|_, machine| machine.is_active());
    }

    fn approval_hold_now(&self, cx: &App) -> Duration {
        cx.background_executor()
            .now()
            .saturating_duration_since(self.composer.approval_decline.hold_started)
    }

    fn sync_held_approvals_to_timeline(&self, cx: &mut Context<Self>) {
        let held = self.composer.approval_decline.hold.held_ids().clone();
        self.timeline
            .update(cx, |timeline, cx| timeline.set_held_approvals(held, cx));
    }

    fn schedule_approval_hold_timer(&mut self, cx: &mut Context<Self>) {
        let Some(deadline) = self.composer.approval_decline.hold.next_deadline() else {
            return;
        };
        let now = self.approval_hold_now(cx);
        let wait = deadline.saturating_sub(now);
        self.composer.approval_decline.hold_timer_gen = self
            .composer
            .approval_decline
            .hold_timer_gen
            .wrapping_add(1);
        let generation = self.composer.approval_decline.hold_timer_gen;
        cx.spawn(async move |this, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let updated = this.update(cx, |view, cx| {
                view.on_approval_hold_timer_fired(generation, cx);
            });
            if updated.is_err() {
                // The main window closed before the hold timer fired.
            }
        })
        .detach();
    }

    fn on_approval_hold_timer_fired(&mut self, generation: u64, cx: &mut Context<Self>) {
        if self.composer.approval_decline.hold_timer_gen != generation {
            return;
        }
        self.tick_approval_hold(cx);
        if self
            .composer
            .approval_decline
            .hold
            .next_deadline()
            .is_some()
        {
            self.schedule_approval_hold_timer(cx);
        }
    }
}

pub(crate) fn decline_outcome_from_client_error(error: &ClientError) -> DeclineOutcome {
    if error.reason() == Some(FailureReason::TimeLimit) {
        return DeclineOutcome::TimeLimit;
    }
    if matches!(error.kind(), ClientErrorKind::Transport) {
        return DeclineOutcome::ConnectionLost {
            reason: error.message().to_string(),
        };
    }
    decline_outcome_from_answer_error(crate::approval_card::answer_failure(error))
}

pub(crate) fn decline_outcome_from_answer_error(error: ApprovalAnswerError) -> DeclineOutcome {
    match error {
        ApprovalAnswerError::UnknownRequest => DeclineOutcome::UnknownRequest,
        ApprovalAnswerError::RequestEnded => DeclineOutcome::RequestEnded,
        ApprovalAnswerError::RequestUnavailable => DeclineOutcome::RequestUnavailable,
        ApprovalAnswerError::Message(reason) => DeclineOutcome::Refused { reason },
    }
}

pub(crate) fn decline_error_notice(notice: DeclineNotice) -> Notice {
    let reason = decline_notice_reason(&notice).map(str::to_string);
    let text = decline_notice_text(notice);
    let mut item = Notice::timed(
        approval_decline_texts::DECLINE_STOPPED_NOTICE_ID,
        NoticeKind::Error,
        text,
    );
    if let Some(reason) = reason {
        item = item.with_reason(reason);
    }
    item
}

fn decline_notice_reason(notice: &DeclineNotice) -> Option<&str> {
    match notice {
        DeclineNotice::AnswerFailed { reason } | DeclineNotice::ConnectionLost { reason } => {
            Some(reason.as_str())
        }
        _ => None,
    }
}

fn decline_notice_text(notice: DeclineNotice) -> String {
    match notice {
        DeclineNotice::AnswerFailed { reason } => {
            approval_decline_texts::decline_failed_notice(&reason)
        }
        DeclineNotice::RequestEnded => {
            approval_decline_texts::DECLINE_REQUEST_ENDED_TEXT.to_string()
        }
        DeclineNotice::RunStopped => approval_decline_texts::DECLINE_RUN_STOPPED_TEXT.to_string(),
        DeclineNotice::ModeChanged => approval_decline_texts::DECLINE_MODE_CHANGED_TEXT.to_string(),
        DeclineNotice::RequestUnavailable => {
            approval_decline_texts::DECLINE_UNAVAILABLE_TEXT.to_string()
        }
        DeclineNotice::UnknownRequest => {
            approval_decline_texts::DECLINE_UNKNOWN_REQUEST_TEXT.to_string()
        }
        DeclineNotice::TimeLimit => approval_decline_texts::DECLINE_TIME_LIMIT_TEXT.to_string(),
        DeclineNotice::ConnectionLost { reason } => {
            approval_decline_texts::decline_connection_lost_notice(&reason)
        }
        DeclineNotice::OtherAnswerInFlight => {
            approval_decline_texts::DECLINE_OTHER_ANSWER_TEXT.to_string()
        }
        DeclineNotice::NewRequestArrived => {
            approval_decline_texts::DECLINE_NEW_REQUEST_TEXT.to_string()
        }
        DeclineNotice::TextChanged => approval_decline_texts::DECLINE_TEXT_CHANGED_TEXT.to_string(),
        DeclineNotice::SecondSendWhileDeclining => {
            composer_texts::SEND_PENDING_NOTICE_TEXT.to_string()
        }
    }
}

fn projection_pending_ids(projection: Option<&Value>) -> Vec<String> {
    let Some(pending) = projection
        .and_then(|value| value.get(PENDING_REQUESTS_FIELD))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    pending
        .iter()
        .filter_map(|value| {
            value
                .get(REQUEST_ID_FIELD)
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect()
}

#[cfg(test)]
#[path = "approval_decline_host_tests.rs"]
mod tests;
