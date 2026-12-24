//! Pure stop state machine of spec 13 B19 to B27 and B46, spec 10 B26 and B27.

use std::collections::BTreeMap;
use std::time::Duration;

use jiff::Timestamp;
use raktar_client::{
    ClientError, ConnectionState, EmergencyStopOutcome, EmergencyStopReply, FailureReason,
    StopThreadReply,
};
use serde_json::Value;

use crate::notices::NoticeKind;
use crate::stop_texts;
use crate::thread_status::ThreadStatus;

pub const STOP_TIMEOUT: Duration = Duration::from_secs(10);
const SUPERSEDED_REASON: &str = "superseded";
const RUNS_FIELD: &str = "runs";
const RUN_ID_FIELD: &str = "run_id";
const STOP_REQUESTED_AT_FIELD: &str = "stop_requested_at";
const ON_HOLD_FIELD: &str = "on_hold";
const MILLIS_PER_SECOND: u128 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopClock {
    pub mono: Duration,
    pub wall: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresentedRun {
    pub run_id: String,
    pub status: Option<ThreadStatus>,
    pub stop_requested_at: Option<Timestamp>,
    pub on_hold: bool,
}

impl PresentedRun {
    /// Build the run view from the fields of one run record.
    pub fn from_raw(
        run_id: impl Into<String>,
        status: &str,
        stop_requested_at: Option<&str>,
        on_hold: bool,
    ) -> Self {
        Self {
            run_id: run_id.into(),
            status: ThreadStatus::from_run_status(status),
            stop_requested_at: stop_requested_at.and_then(|text| text.parse().ok()),
            on_hold,
        }
    }

    /// A held queued run does not count, as spec 13 B19 and 10 B26 say.
    pub fn is_active(&self) -> bool {
        self.status.is_some_and(ThreadStatus::is_active)
            && !(self.on_hold && self.status == Some(ThreadStatus::Queued))
    }
}

/// Join the server chosen presented run with its run record in the thread data.
pub fn presented_run_from_projection(
    run_id: &str,
    status: &str,
    projection: Option<&Value>,
) -> PresentedRun {
    let run = projection
        .and_then(|value| value.get(RUNS_FIELD))
        .and_then(Value::as_array)
        .and_then(|runs| {
            runs.iter()
                .find(|run| text_field(run, RUN_ID_FIELD) == Some(run_id))
        });
    let stop_requested_at = run
        .and_then(|run| run.get(STOP_REQUESTED_AT_FIELD))
        .and_then(Value::as_str);
    let on_hold = run
        .and_then(|run| run.get(ON_HOLD_FIELD))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    PresentedRun::from_raw(run_id, status, stop_requested_at, on_hold)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReplyOutcome {
    Accepted,
    Refused { reason: String },
    LostWithConnection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmergencyStopFailure {
    pub superseded: bool,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmergencyReplyOutcome {
    Reply(Result<EmergencyStopOutcome, EmergencyStopFailure>),
    LostWithConnection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopInput {
    Tick,
    Press {
        thread_id: String,
        run_id: String,
        command_id: String,
    },
    StopReply {
        command_id: String,
        outcome: StopReplyOutcome,
    },
    EmergencyPress {
        thread_id: String,
        run_id: String,
        command_id: String,
    },
    EmergencyReply {
        thread_id: String,
        run_id: String,
        command_id: String,
        outcome: EmergencyReplyOutcome,
    },
    RunChanged {
        thread_id: String,
        run: Option<PresentedRun>,
    },
    Connection {
        state: ConnectionState,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopEvent {
    pub at: StopClock,
    pub input: StopInput,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopNotice {
    pub id: &'static str,
    pub kind: NoticeKind,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopOutput {
    SendStop {
        thread_id: String,
        command_id: String,
    },
    SendEmergencyStop {
        thread_id: String,
        run_id: String,
        command_id: String,
    },
    Notice(StopNotice),
    AnnounceUnanswered {
        thread_id: String,
        run_id: String,
        text: &'static str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopLinePhase {
    Pending,
    Unanswered,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopLine {
    pub thread_id: String,
    pub run_id: String,
    pub phase: StopLinePhase,
    pub seconds: u64,
    pub text: String,
    pub accessible_label: &'static str,
    pub emergency_busy: bool,
    pub emergency_enabled: bool,
    pub emergency_disabled_reason: Option<&'static str>,
}

impl StopLine {
    pub const fn is_unanswered(&self) -> bool {
        matches!(self.phase, StopLinePhase::Unanswered)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComposerButton {
    Send,
    Stop {
        run_id: String,
        enabled: bool,
        disabled_reason: Option<String>,
        pending: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TimerBasis {
    Press {
        pressed_at: Duration,
    },
    Requested {
        stop_requested_at: Timestamp,
        first_seen: Duration,
        base_elapsed: Duration,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum EmergencyState {
    Idle,
    Busy { command_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RefusedStop {
    run_id: String,
    stop_requested_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ThreadStop {
    run_id: String,
    basis: TimerBasis,
    stop_reply_command: Option<String>,
    expects_own_echo: bool,
    seen_stop_requested_at: Option<Timestamp>,
    emergency: EmergencyState,
    unanswered_announced: bool,
}

impl ThreadStop {
    fn press(run_id: String, now: StopClock, command_id: String, seen: Option<Timestamp>) -> Self {
        Self {
            run_id,
            basis: TimerBasis::Press {
                pressed_at: now.mono,
            },
            stop_reply_command: Some(command_id),
            expects_own_echo: true,
            seen_stop_requested_at: seen,
            emergency: EmergencyState::Idle,
            unanswered_announced: false,
        }
    }

    fn requested(run_id: String, now: StopClock, stop_requested_at: Timestamp) -> Self {
        let base_elapsed = wall_elapsed(now.wall, stop_requested_at);
        Self {
            run_id,
            basis: TimerBasis::Requested {
                stop_requested_at,
                first_seen: now.mono,
                base_elapsed,
            },
            stop_reply_command: None,
            expects_own_echo: false,
            seen_stop_requested_at: Some(stop_requested_at),
            emergency: EmergencyState::Idle,
            unanswered_announced: false,
        }
    }

    fn elapsed(&self, now: StopClock) -> Duration {
        match self.basis {
            TimerBasis::Press { pressed_at } => now.mono.saturating_sub(pressed_at),
            TimerBasis::Requested {
                first_seen,
                base_elapsed,
                ..
            } => base_elapsed.saturating_add(now.mono.saturating_sub(first_seen)),
        }
    }

    fn is_unanswered(&self, now: StopClock) -> bool {
        match self.basis {
            TimerBasis::Press { .. } => self.elapsed(now) >= STOP_TIMEOUT,
            TimerBasis::Requested { first_seen, .. } => {
                self.elapsed(now) >= STOP_TIMEOUT
                    && now.mono.saturating_sub(first_seen) >= STOP_TIMEOUT
            }
        }
    }

    fn is_busy(&self) -> bool {
        matches!(self.emergency, EmergencyState::Busy { .. })
    }

    fn take_announcement(&mut self, now: StopClock) -> bool {
        if self.unanswered_announced || !self.is_unanswered(now) {
            return false;
        }
        self.unanswered_announced = true;
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopModel {
    connection: ConnectionState,
    now: StopClock,
    runs: BTreeMap<String, PresentedRun>,
    sessions: BTreeMap<String, ThreadStop>,
    refused_stops: BTreeMap<String, RefusedStop>,
}

impl Default for StopModel {
    fn default() -> Self {
        Self::new()
    }
}

impl StopModel {
    pub fn new() -> Self {
        Self {
            connection: ConnectionState::Connecting,
            now: StopClock {
                mono: Duration::ZERO,
                wall: Timestamp::UNIX_EPOCH,
            },
            runs: BTreeMap::new(),
            sessions: BTreeMap::new(),
            refused_stops: BTreeMap::new(),
        }
    }

    pub fn session_threads(&self) -> Vec<&str> {
        self.sessions.keys().map(String::as_str).collect()
    }

    pub fn connection(&self) -> ConnectionState {
        self.connection
    }

    pub fn has_stoppable_work(&self, thread_id: &str) -> bool {
        self.runs
            .get(thread_id)
            .is_some_and(PresentedRun::is_active)
    }

    pub fn presented_run_id(&self, thread_id: &str) -> Option<&str> {
        self.runs
            .get(thread_id)
            .filter(|run| run.is_active())
            .map(|run| run.run_id.as_str())
    }

    /// Time to the next one second tick of a shown stop line. None without a line.
    pub fn next_tick_in(&self, thread_id: &str) -> Option<Duration> {
        let session = self.sessions.get(thread_id)?;
        let run = self.runs.get(thread_id)?;
        if run.run_id != session.run_id || !run.is_active() {
            return None;
        }
        let millis = session.elapsed(self.now).as_millis();
        let remainder = millis % MILLIS_PER_SECOND;
        let wait = if remainder == 0 {
            MILLIS_PER_SECOND
        } else {
            MILLIS_PER_SECOND - remainder
        };
        Some(Duration::from_millis(u64::try_from(wait).unwrap_or(1_000)))
    }

    /// One step of the state machine. It returns the next value and the effects to run.
    pub fn step(mut self, event: StopEvent) -> (Self, Vec<StopOutput>) {
        self.now = event.at;
        let mut outputs = Vec::new();
        match event.input {
            StopInput::Tick => {}
            StopInput::Press {
                thread_id,
                run_id,
                command_id,
            } => self.press(event.at, thread_id, run_id, command_id, &mut outputs),
            StopInput::StopReply {
                command_id,
                outcome,
            } => self.stop_reply(&command_id, outcome, &mut outputs),
            StopInput::EmergencyPress {
                thread_id,
                run_id,
                command_id,
            } => self.emergency_press(thread_id, run_id, command_id, &mut outputs),
            StopInput::EmergencyReply {
                thread_id,
                run_id,
                command_id,
                outcome,
            } => self.emergency_reply(&thread_id, &run_id, &command_id, outcome, &mut outputs),
            StopInput::RunChanged { thread_id, run } => {
                self.run_changed(thread_id, run, event.at);
            }
            StopInput::Connection { state } => self.connection_changed(state),
        }
        self.announce_unanswered(&mut outputs);
        (self, outputs)
    }

    pub fn line(&self, thread_id: &str) -> Option<StopLine> {
        let session = self.sessions.get(thread_id)?;
        let run = self.runs.get(thread_id)?;
        if run.run_id != session.run_id || !run.is_active() {
            return None;
        }
        let elapsed = session.elapsed(self.now);
        let unanswered = session.is_unanswered(self.now);
        let phase = if unanswered {
            StopLinePhase::Unanswered
        } else {
            StopLinePhase::Pending
        };
        let seconds = elapsed.as_secs();
        let (text, accessible_label) = match phase {
            StopLinePhase::Pending => (
                stop_texts::stop_line_pending_text(seconds),
                stop_texts::STOP_LINE_PENDING_ARIA,
            ),
            StopLinePhase::Unanswered => (
                stop_texts::stop_line_unanswered_text(seconds),
                stop_texts::STOP_LINE_UNANSWERED_ARIA,
            ),
        };
        let busy = session.is_busy();
        let connected = self.connection == ConnectionState::Connected;
        let enabled = unanswered && !busy && connected;
        let disabled_reason = if unanswered && !busy && !connected {
            Some(stop_texts::STOP_DISABLED_CONNECTION)
        } else {
            None
        };
        Some(StopLine {
            thread_id: thread_id.to_string(),
            run_id: session.run_id.clone(),
            phase,
            seconds,
            text,
            accessible_label,
            emergency_busy: busy,
            emergency_enabled: enabled,
            emergency_disabled_reason: disabled_reason,
        })
    }

    pub fn composer_button(&self, thread_id: &str, has_nonblank_text: bool) -> ComposerButton {
        if has_nonblank_text {
            return ComposerButton::Send;
        }
        let Some(run) = self.runs.get(thread_id) else {
            return ComposerButton::Send;
        };
        if !run.is_active() {
            return ComposerButton::Send;
        }
        let session = self
            .sessions
            .get(thread_id)
            .filter(|session| session.run_id == run.run_id);
        let pending = session.is_some_and(|session| !session.is_unanswered(self.now));
        if self.connection != ConnectionState::Connected {
            return ComposerButton::Stop {
                run_id: run.run_id.clone(),
                enabled: false,
                disabled_reason: Some(stop_texts::STOP_DISABLED_CONNECTION.to_string()),
                pending,
            };
        }
        if pending {
            return ComposerButton::Stop {
                run_id: run.run_id.clone(),
                enabled: false,
                disabled_reason: Some(stop_texts::STOP_DISABLED_PENDING.to_string()),
                pending,
            };
        }
        ComposerButton::Stop {
            run_id: run.run_id.clone(),
            enabled: true,
            disabled_reason: None,
            pending: false,
        }
    }

    fn press(
        &mut self,
        now: StopClock,
        thread_id: String,
        run_id: String,
        command_id: String,
        outputs: &mut Vec<StopOutput>,
    ) {
        if self.connection != ConnectionState::Connected {
            return;
        }
        let Some(run) = self.runs.get(&thread_id) else {
            return;
        };
        if run.run_id != run_id || !run.is_active() {
            return;
        }
        let seen = run.stop_requested_at;
        let active_session = self
            .sessions
            .get(&thread_id)
            .filter(|session| session.run_id == run_id);
        if active_session.is_some_and(|session| !session.is_unanswered(now)) {
            return;
        }
        let session = ThreadStop::press(run_id, now, command_id.clone(), seen);
        self.refused_stops.remove(&thread_id);
        self.sessions.insert(thread_id.clone(), session);
        outputs.push(StopOutput::SendStop {
            thread_id,
            command_id,
        });
    }

    fn stop_reply(
        &mut self,
        command_id: &str,
        outcome: StopReplyOutcome,
        outputs: &mut Vec<StopOutput>,
    ) {
        let Some(thread_id) = self.sessions.iter().find_map(|(id, session)| {
            (session.stop_reply_command.as_deref() == Some(command_id)).then(|| id.clone())
        }) else {
            return;
        };
        if let Some(session) = self.sessions.get_mut(&thread_id) {
            session.stop_reply_command = None;
        }
        if let StopReplyOutcome::Refused { reason } = outcome {
            let run_id = self
                .sessions
                .get(&thread_id)
                .map(|session| session.run_id.clone())
                .unwrap_or_default();
            let stop_requested_at = self
                .runs
                .get(&thread_id)
                .and_then(|run| run.stop_requested_at)
                .or_else(|| {
                    self.sessions
                        .get(&thread_id)
                        .and_then(|session| session.seen_stop_requested_at)
                });
            self.refused_stops.insert(
                thread_id.clone(),
                RefusedStop {
                    run_id,
                    stop_requested_at,
                },
            );
            self.sessions.remove(&thread_id);
            outputs.push(StopOutput::Notice(StopNotice {
                id: stop_texts::STOP_FAILED_NOTICE_ID,
                kind: NoticeKind::Error,
                text: stop_texts::stop_failed_notice_text(&reason),
            }));
        }
    }

    fn emergency_press(
        &mut self,
        thread_id: String,
        run_id: String,
        command_id: String,
        outputs: &mut Vec<StopOutput>,
    ) {
        if self.connection != ConnectionState::Connected {
            return;
        }
        let Some(session) = self.sessions.get(&thread_id) else {
            return;
        };
        if session.run_id != run_id || session.is_busy() || !session.is_unanswered(self.now) {
            return;
        }
        let Some(session) = self.sessions.get_mut(&thread_id) else {
            return;
        };
        session.emergency = EmergencyState::Busy {
            command_id: command_id.clone(),
        };
        outputs.push(StopOutput::SendEmergencyStop {
            thread_id,
            run_id,
            command_id,
        });
    }

    fn emergency_reply(
        &mut self,
        thread_id: &str,
        run_id: &str,
        command_id: &str,
        outcome: EmergencyReplyOutcome,
        outputs: &mut Vec<StopOutput>,
    ) {
        let Some(session) = self.sessions.get_mut(thread_id) else {
            return;
        };
        if session.run_id != run_id {
            return;
        }
        let busy = matches!(
            &session.emergency,
            EmergencyState::Busy { command_id: busy_id } if busy_id == command_id
        );
        if !busy {
            return;
        }
        session.emergency = EmergencyState::Idle;
        if let EmergencyReplyOutcome::Reply(result) = outcome {
            outputs.push(StopOutput::Notice(emergency_notice(result)));
        }
    }

    fn run_changed(&mut self, thread_id: String, run: Option<PresentedRun>, now: StopClock) {
        let Some(run) = run else {
            self.runs.remove(&thread_id);
            self.sessions.remove(&thread_id);
            self.refused_stops.remove(&thread_id);
            return;
        };
        let active = run.is_active();
        let run_id = run.run_id.clone();
        let stop_requested_at = run.stop_requested_at;
        self.runs.insert(thread_id.clone(), run);
        if !active {
            self.sessions.remove(&thread_id);
            self.refused_stops.remove(&thread_id);
            return;
        }
        let same_run = self
            .sessions
            .get(&thread_id)
            .is_some_and(|session| session.run_id == run_id);
        if !same_run {
            self.sessions.remove(&thread_id);
            if let Some(stop_at) = stop_requested_at {
                let refused = self.refused_stops.get(&thread_id).is_some_and(|refused| {
                    refused.run_id == run_id && refused.stop_requested_at == Some(stop_at)
                });
                if !refused {
                    self.refused_stops.remove(&thread_id);
                    self.sessions
                        .insert(thread_id, ThreadStop::requested(run_id, now, stop_at));
                }
            }
            return;
        }
        let Some(stop_at) = stop_requested_at else {
            return;
        };
        let Some(session) = self.sessions.get(&thread_id) else {
            return;
        };
        if session.seen_stop_requested_at == Some(stop_at) {
            return;
        }
        if session.expects_own_echo && matches!(session.basis, TimerBasis::Press { .. }) {
            if let Some(session) = self.sessions.get_mut(&thread_id) {
                session.seen_stop_requested_at = Some(stop_at);
                session.expects_own_echo = false;
            }
            return;
        }
        self.sessions
            .insert(thread_id, ThreadStop::requested(run_id, now, stop_at));
    }

    fn connection_changed(&mut self, state: ConnectionState) {
        self.connection = state;
        if state == ConnectionState::Connected {
            return;
        }
        for session in self.sessions.values_mut() {
            session.stop_reply_command = None;
            if session.is_busy() {
                session.emergency = EmergencyState::Idle;
            }
        }
    }

    fn announce_unanswered(&mut self, outputs: &mut Vec<StopOutput>) {
        let now = self.now;
        let mut announcements = Vec::new();
        for (thread_id, session) in &mut self.sessions {
            if session.take_announcement(now) {
                announcements.push(StopOutput::AnnounceUnanswered {
                    thread_id: thread_id.clone(),
                    run_id: session.run_id.clone(),
                    text: stop_texts::STOP_LINE_UNANSWERED_ARIA,
                });
            }
        }
        outputs.extend(announcements);
    }
}

fn emergency_notice(result: Result<EmergencyStopOutcome, EmergencyStopFailure>) -> StopNotice {
    match result {
        Ok(outcome) => StopNotice {
            id: stop_texts::EMERGENCY_OUTCOME_NOTICE_ID,
            kind: if outcome == EmergencyStopOutcome::Releasing {
                NoticeKind::Warning
            } else {
                NoticeKind::Info
            },
            text: stop_texts::emergency_outcome_text(outcome).to_string(),
        },
        Err(failure) if failure.superseded => StopNotice {
            id: stop_texts::EMERGENCY_FAILED_NOTICE_ID,
            kind: NoticeKind::Error,
            text: stop_texts::EMERGENCY_SUPERSEDED_TEXT.to_string(),
        },
        Err(failure) => StopNotice {
            id: stop_texts::EMERGENCY_FAILED_NOTICE_ID,
            kind: NoticeKind::Error,
            text: stop_texts::emergency_failed_notice_text(&failure.reason),
        },
    }
}

fn wall_elapsed(now: Timestamp, stop_requested_at: Timestamp) -> Duration {
    let millis = now
        .as_millisecond()
        .saturating_sub(stop_requested_at.as_millisecond())
        .max(0);
    Duration::from_millis(u64::try_from(millis).unwrap_or(0))
}

fn is_lost_connection(error: &ClientError, connected: bool) -> bool {
    if !connected {
        return true;
    }
    matches!(
        error.reason(),
        Some(
            FailureReason::NetworkFailure
                | FailureReason::TimeLimit
                | FailureReason::ConnectionBreak
                | FailureReason::NoAnswer
        )
    )
}

fn text_field<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value.get(field).and_then(Value::as_str)
}

/// Map the Stop thread reply of the client to the state machine outcome.
pub fn stop_reply_outcome(
    result: Result<StopThreadReply, ClientError>,
    connected: bool,
) -> StopReplyOutcome {
    match result {
        Ok(_) => StopReplyOutcome::Accepted,
        Err(error) if is_lost_connection(&error, connected) => StopReplyOutcome::LostWithConnection,
        Err(error) => StopReplyOutcome::Refused {
            reason: error.message().to_string(),
        },
    }
}

/// Map the Emergency stop reply of the client to the state machine outcome.
pub fn emergency_reply_outcome(
    result: Result<EmergencyStopReply, ClientError>,
    connected: bool,
) -> EmergencyReplyOutcome {
    match result {
        Ok(reply) => EmergencyReplyOutcome::Reply(Ok(reply.outcome)),
        Err(error) if is_lost_connection(&error, connected) => {
            EmergencyReplyOutcome::LostWithConnection
        }
        Err(error) => {
            let superseded = error
                .refusal()
                .and_then(|refusal| refusal.reason)
                .is_some_and(|reason| reason.as_str() == SUPERSEDED_REASON);
            EmergencyReplyOutcome::Reply(Err(EmergencyStopFailure {
                superseded,
                reason: error.message().to_string(),
            }))
        }
    }
}

#[cfg(test)]
#[path = "stop_model_tests.rs"]
mod tests;
