//! Pure permission mode view, rows and the mode command before a thread send.
//! Spec 10 B12 to B15, B79, E14 and 04 B125.

use raktar_client::{PermissionMode, SetThreadPermissionModeInput};

use crate::chooser_texts;
use crate::local_state::Draft;

pub const MODE_ORDER: [PermissionMode; 4] = [
    PermissionMode::AskFirst,
    PermissionMode::AcceptEdits,
    PermissionMode::RoutineActions,
    PermissionMode::Unrestricted,
];
pub const DEFAULT_DRAFT_MODE: PermissionMode = PermissionMode::Unrestricted;
const MODE_ROW_ID_PREFIX: &str = "permission-mode-row-";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeRow {
    pub element_id: String,
    pub mode: PermissionMode,
    pub label: &'static str,
    pub selected: bool,
    pub enabled: bool,
}

pub fn parse_mode(text: Option<&str>) -> Option<PermissionMode> {
    match text {
        Some("ask_first") => Some(PermissionMode::AskFirst),
        Some("accept_edits") => Some(PermissionMode::AcceptEdits),
        Some("routine_actions") => Some(PermissionMode::RoutineActions),
        Some("unrestricted") => Some(PermissionMode::Unrestricted),
        _ => None,
    }
}

/// A stored mode that the app does not know gives Ask first. Spec 10 B12.
pub fn stored_mode(text: Option<&str>) -> PermissionMode {
    match text {
        None => DEFAULT_DRAFT_MODE,
        Some(raw) => parse_mode(Some(raw)).unwrap_or(PermissionMode::AskFirst),
    }
}

/// A thread record without a known mode runs as Ask first. Spec 10 B12.
pub fn thread_record_mode(text: Option<&str>) -> PermissionMode {
    parse_mode(text).unwrap_or(PermissionMode::AskFirst)
}

pub fn supported_modes(record_modes: &[PermissionMode]) -> Vec<PermissionMode> {
    if record_modes.is_empty() {
        return MODE_ORDER.to_vec();
    }
    MODE_ORDER
        .iter()
        .copied()
        .filter(|mode| record_modes.contains(mode))
        .collect()
}

pub fn effective_mode(stored: PermissionMode, record_modes: &[PermissionMode]) -> PermissionMode {
    if supported_modes(record_modes).contains(&stored) {
        stored
    } else {
        PermissionMode::AskFirst
    }
}

pub fn draft_mode(draft: &Draft, record_modes: &[PermissionMode]) -> PermissionMode {
    let stored = stored_mode(draft.permission_mode.as_deref());
    effective_mode(stored, record_modes)
}

pub fn with_draft_permission_mode(draft: &Draft, mode: PermissionMode) -> Draft {
    let mut next = draft.clone();
    next.permission_mode = Some(mode.as_str().to_string());
    next
}

pub fn mode_rows(record_modes: &[PermissionMode], shown: PermissionMode) -> Vec<ModeRow> {
    supported_modes(record_modes)
        .into_iter()
        .enumerate()
        .map(|(index, mode)| ModeRow {
            element_id: format!("{MODE_ROW_ID_PREFIX}{index}"),
            mode,
            label: chooser_texts::permission_mode_label(mode),
            selected: mode == shown,
            enabled: true,
        })
        .collect()
}

/// Where the mode name shows with words. Spec 10 B79.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModePlacement {
    BelowComposer,
    BesideChooser,
    ChooserOnly,
}

pub fn mode_placement(started_thread: bool, shown: PermissionMode) -> ModePlacement {
    if !started_thread {
        ModePlacement::BelowComposer
    } else if shown != DEFAULT_DRAFT_MODE {
        ModePlacement::BesideChooser
    } else {
        ModePlacement::ChooserOnly
    }
}

/// One command request that changes the permission mode of a started thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionModeCommand {
    pub command_id: String,
    pub input: SetThreadPermissionModeInput,
}

/// Interface of the mode command until the command of spec 04 B125 lands. Value only.
pub trait SetPermissionModeCall: Send + Sync + 'static {
    fn start_set_permission_mode(&self, command_id: String, input: SetThreadPermissionModeInput);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModeSendDecision {
    SendMessage,
    StartModeCommand(PermissionModeCommand),
    DoNothing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModeCommandOutcome {
    Ignored,
    StartModeCommand(PermissionModeCommand),
    SendMessage,
    DroppedWrongThread,
    Uncertain { reason: String },
    Failed { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadModeState {
    pub thread_id: String,
    pub confirmed_mode: PermissionMode,
    pub confirmed_known: bool,
    pub pending_mode: Option<PermissionMode>,
    pub in_flight: Option<PermissionModeCommand>,
    awaiting_send: bool,
    left_thread_while_waiting: bool,
    last_order: u64,
    last_live_order: u64,
    last_live_mode: PermissionMode,
}

impl ThreadModeState {
    pub fn new(thread_id: impl Into<String>, confirmed_mode: PermissionMode, order: u64) -> Self {
        Self {
            thread_id: thread_id.into(),
            confirmed_mode,
            confirmed_known: true,
            pending_mode: None,
            in_flight: None,
            awaiting_send: false,
            left_thread_while_waiting: false,
            last_order: order,
            last_live_order: order,
            last_live_mode: confirmed_mode,
        }
    }

    pub fn shown_mode(&self, record_modes: &[PermissionMode]) -> PermissionMode {
        let stored = self.pending_mode.unwrap_or(self.confirmed_mode);
        effective_mode(stored, record_modes)
    }

    pub fn choose_mode(&mut self, mode: PermissionMode) {
        self.pending_mode = Some(mode);
    }

    pub fn pending_change(&self) -> Option<PermissionMode> {
        if !self.confirmed_known {
            return Some(self.pending_mode.unwrap_or(self.confirmed_mode));
        }
        self.pending_mode
            .filter(|mode| *mode != self.confirmed_mode)
    }

    pub fn can_forget(&self) -> bool {
        self.pending_mode.is_none()
            && self.in_flight.is_none()
            && self.confirmed_known
            && self.last_live_order >= self.last_order
    }

    pub fn begin_send(&mut self, command_id: String) -> ModeSendDecision {
        if self.in_flight.is_some() {
            return ModeSendDecision::DoNothing;
        }
        let Some(mode) = self.pending_change() else {
            self.pending_mode = None;
            return ModeSendDecision::SendMessage;
        };
        let command = PermissionModeCommand {
            command_id,
            input: SetThreadPermissionModeInput {
                thread_id: self.thread_id.clone(),
                permission_mode: mode,
            },
        };
        self.in_flight = Some(command.clone());
        self.awaiting_send = true;
        self.left_thread_while_waiting = false;
        ModeSendDecision::StartModeCommand(command)
    }

    pub fn on_thread_left(&mut self) {
        if self.in_flight.is_some() && self.awaiting_send {
            self.left_thread_while_waiting = true;
        }
    }

    pub fn cancel_send(&mut self) {
        self.awaiting_send = false;
        self.left_thread_while_waiting = false;
    }

    pub fn on_command_finished(
        &mut self,
        command_id: &str,
        result: Result<(), String>,
        current_thread_id: Option<&str>,
        reply_order: u64,
        next_command_id: String,
    ) -> ModeCommandOutcome {
        let Some(command) = self.in_flight.clone() else {
            return ModeCommandOutcome::Ignored;
        };
        if command.command_id != command_id {
            return ModeCommandOutcome::Ignored;
        }
        self.in_flight = None;
        let waiting = std::mem::take(&mut self.awaiting_send);
        let left_thread = std::mem::take(&mut self.left_thread_while_waiting);
        match result {
            Ok(()) => self.finish_command_ok(
                &command,
                waiting,
                left_thread,
                current_thread_id,
                reply_order,
                next_command_id,
            ),
            Err(reason) => ModeCommandOutcome::Failed { reason },
        }
    }

    pub fn on_command_lost(&mut self, command_id: &str, reason: String) -> ModeCommandOutcome {
        let Some(command) = self.in_flight.clone() else {
            return ModeCommandOutcome::Ignored;
        };
        if command.command_id != command_id {
            return ModeCommandOutcome::Ignored;
        }
        self.in_flight = None;
        self.awaiting_send = false;
        self.left_thread_while_waiting = false;
        self.confirmed_known = false;
        ModeCommandOutcome::Uncertain { reason }
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_command_ok(
        &mut self,
        command: &PermissionModeCommand,
        waiting: bool,
        left_thread: bool,
        current_thread_id: Option<&str>,
        reply_order: u64,
        next_command_id: String,
    ) -> ModeCommandOutcome {
        let target = command.input.permission_mode;
        self.confirmed_known = true;
        let reply_is_newest = reply_order >= self.last_order;
        if reply_is_newest {
            self.last_order = reply_order;
            self.confirmed_mode = target;
        } else {
            self.confirmed_mode = self.last_live_mode;
        }
        let live_ok = reply_is_newest || self.last_live_mode == target;
        if !waiting {
            if self.pending_mode == Some(self.confirmed_mode) {
                self.pending_mode = None;
            }
            return ModeCommandOutcome::Ignored;
        }
        if left_thread || current_thread_id != Some(command.input.thread_id.as_str()) {
            if self.pending_mode == Some(self.confirmed_mode) {
                self.pending_mode = None;
            }
            return ModeCommandOutcome::DroppedWrongThread;
        }
        let screen = self.pending_mode.unwrap_or(self.confirmed_mode);
        if screen == target && live_ok {
            if self.pending_mode == Some(self.confirmed_mode) {
                self.pending_mode = None;
            }
            return ModeCommandOutcome::SendMessage;
        }
        self.start_next_command(screen, next_command_id)
    }

    fn start_next_command(
        &mut self,
        mode: PermissionMode,
        command_id: String,
    ) -> ModeCommandOutcome {
        let command = PermissionModeCommand {
            command_id,
            input: SetThreadPermissionModeInput {
                thread_id: self.thread_id.clone(),
                permission_mode: mode,
            },
        };
        self.in_flight = Some(command.clone());
        self.awaiting_send = true;
        ModeCommandOutcome::StartModeCommand(command)
    }

    /// Take the stored mode and order of the thread data. Old orders change nothing.
    pub fn apply_thread_mode(&mut self, mode: PermissionMode, order: u64) {
        if order <= self.last_order {
            self.last_live_order = self.last_live_order.max(order);
            return;
        }
        self.last_order = order;
        self.last_live_order = order;
        self.last_live_mode = mode;
        self.confirmed_mode = mode;
        self.confirmed_known = true;
        if self.in_flight.is_none() && self.pending_mode == Some(mode) {
            self.pending_mode = None;
        }
    }
}

pub fn failure_notice(reason: &str) -> String {
    chooser_texts::mode_command_failed_notice(reason)
}

pub fn uncertain_notice(reason: &str) -> String {
    chooser_texts::mode_command_uncertain_notice(reason)
}

#[cfg(test)]
#[path = "permission_mode_view_tests.rs"]
mod tests;
