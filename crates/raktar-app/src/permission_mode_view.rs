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
    SendMessage,
    DroppedWrongThread,
    Failed { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadModeState {
    pub thread_id: String,
    pub confirmed_mode: PermissionMode,
    pub pending_mode: Option<PermissionMode>,
    pub in_flight: Option<PermissionModeCommand>,
    awaiting_send: bool,
}

impl ThreadModeState {
    pub fn new(thread_id: impl Into<String>, confirmed_mode: PermissionMode) -> Self {
        Self {
            thread_id: thread_id.into(),
            confirmed_mode,
            pending_mode: None,
            in_flight: None,
            awaiting_send: false,
        }
    }

    pub fn shown_mode(&self, record_modes: &[PermissionMode]) -> PermissionMode {
        let stored = self.pending_mode.unwrap_or(self.confirmed_mode);
        effective_mode(stored, record_modes)
    }

    pub fn choose_mode(&mut self, mode: PermissionMode) {
        self.pending_mode = if mode == self.confirmed_mode {
            None
        } else {
            Some(mode)
        };
    }

    pub fn pending_change(&self) -> Option<PermissionMode> {
        self.pending_mode
            .filter(|mode| *mode != self.confirmed_mode)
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
        ModeSendDecision::StartModeCommand(command)
    }

    pub fn on_command_finished(
        &mut self,
        command_id: &str,
        result: Result<(), String>,
        current_thread_id: Option<&str>,
    ) -> ModeCommandOutcome {
        let Some(command) = self.in_flight.clone() else {
            return ModeCommandOutcome::Ignored;
        };
        if command.command_id != command_id {
            return ModeCommandOutcome::Ignored;
        }
        self.in_flight = None;
        let waiting = std::mem::take(&mut self.awaiting_send);
        match result {
            Ok(()) => {
                let mode = command.input.permission_mode;
                self.confirmed_mode = mode;
                if self.pending_mode == Some(mode) {
                    self.pending_mode = None;
                }
                if !waiting {
                    return ModeCommandOutcome::Ignored;
                }
                if current_thread_id == Some(command.input.thread_id.as_str()) {
                    ModeCommandOutcome::SendMessage
                } else {
                    ModeCommandOutcome::DroppedWrongThread
                }
            }
            Err(reason) => ModeCommandOutcome::Failed { reason },
        }
    }

    /// Take the stored mode of the thread data. A pending choice stays unless it matches.
    pub fn apply_thread_mode(&mut self, mode: PermissionMode) {
        self.confirmed_mode = mode;
        if self.pending_mode == Some(mode) {
            self.pending_mode = None;
        }
    }
}

pub fn failure_notice(reason: &str) -> String {
    chooser_texts::mode_command_failed_notice(reason)
}

#[cfg(test)]
mod tests {
    use super::*;
    use raktar_client::PermissionMode::{AcceptEdits, AskFirst, RoutineActions, Unrestricted};
    use std::sync::{Arc, Mutex};

    const LOCAL_MODES: [PermissionMode; 3] = [AskFirst, AcceptEdits, Unrestricted];

    #[test]
    fn b12_a5_local_modes_in_order_and_unsupported_mode_shows_ask_first() {
        assert_eq!(supported_modes(&LOCAL_MODES), LOCAL_MODES.to_vec());
        assert_eq!(supported_modes(&[]), MODE_ORDER.to_vec());
        assert_eq!(effective_mode(RoutineActions, &LOCAL_MODES), AskFirst);
        assert_eq!(effective_mode(Unrestricted, &LOCAL_MODES), Unrestricted);
        let rows = mode_rows(&LOCAL_MODES, AskFirst);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].label, "Ask first");
        assert_eq!(rows[1].label, "Accept edits");
        assert_eq!(rows[2].label, "Unrestricted");
        assert!(rows[0].selected);
        assert!(!rows[1].selected);
        assert_eq!(rows[0].element_id, "permission-mode-row-0");
        let no_list = mode_rows(&[], Unrestricted);
        assert_eq!(no_list.len(), 4);
        assert_eq!(no_list[2].label, "Routine actions");
        assert!(no_list[3].selected);
    }

    #[test]
    fn b13_b15_draft_mode_defaults_and_stores_in_the_draft() {
        let draft = Draft {
            draft_id: "d1".to_string(),
            environment_id: "e".to_string(),
            project_id: "p".to_string(),
            created_at_ms: 1,
            text: String::new(),
            configured_provider: None,
            model: None,
            permission_mode: None,
            promotion_target: None,
            first_message_id: None,
            promotion_started_this_run: false,
        };
        assert_eq!(draft_mode(&draft, &LOCAL_MODES), Unrestricted);
        let changed = with_draft_permission_mode(&draft, AskFirst);
        assert_eq!(changed.permission_mode.as_deref(), Some("ask_first"));
        assert_eq!(draft_mode(&changed, &LOCAL_MODES), AskFirst);
        let mut routine = changed.clone();
        routine.permission_mode = Some("routine_actions".to_string());
        assert_eq!(draft_mode(&routine, &LOCAL_MODES), AskFirst);
        let mut unknown = changed.clone();
        unknown.permission_mode = Some("future_mode".to_string());
        assert_eq!(draft_mode(&unknown, &LOCAL_MODES), AskFirst);
        assert_eq!(stored_mode(Some("future_mode")), AskFirst);
        assert_eq!(stored_mode(None), Unrestricted);
    }

    #[test]
    fn b79_mode_placement_words_below_in_draft_beside_in_thread() {
        assert_eq!(
            mode_placement(false, Unrestricted),
            ModePlacement::BelowComposer
        );
        assert_eq!(
            mode_placement(false, AskFirst),
            ModePlacement::BelowComposer
        );
        assert_eq!(
            mode_placement(true, Unrestricted),
            ModePlacement::ChooserOnly
        );
        assert_eq!(mode_placement(true, AskFirst), ModePlacement::BesideChooser);
        assert_eq!(
            mode_placement(true, AcceptEdits),
            ModePlacement::BesideChooser
        );
    }

    #[test]
    fn b15_e14_thread_mode_state_sends_command_before_message() {
        let mut state = ThreadModeState::new("t1", Unrestricted);
        assert_eq!(state.pending_change(), None);
        state.choose_mode(AskFirst);
        assert_eq!(state.shown_mode(&LOCAL_MODES), AskFirst);
        let decision = state.begin_send("c1".to_string());
        let command = match decision {
            ModeSendDecision::StartModeCommand(command) => command,
            _ => unreachable!("the test expects a mode command"),
        };
        assert_eq!(command.input.thread_id, "t1");
        assert_eq!(command.input.permission_mode, AskFirst);
        assert_eq!(
            state.begin_send("c2".to_string()),
            ModeSendDecision::DoNothing
        );
        let outcome = state.on_command_finished("c1", Ok(()), Some("t1"));
        assert_eq!(outcome, ModeCommandOutcome::SendMessage);
        assert_eq!(state.pending_mode, None);
        assert_eq!(
            state.begin_send("c3".to_string()),
            ModeSendDecision::SendMessage
        );
    }

    #[test]
    fn b15_mode_command_failure_keeps_text_and_reports_reason() {
        let mut state = ThreadModeState::new("t1", Unrestricted);
        state.choose_mode(AskFirst);
        let _ = state.begin_send("c1".to_string());
        let outcome = state.on_command_finished("c1", Err("scope denied".to_string()), Some("t1"));
        assert_eq!(
            outcome,
            ModeCommandOutcome::Failed {
                reason: "scope denied".to_string()
            }
        );
        assert_eq!(state.pending_mode, Some(AskFirst));
        assert_eq!(state.confirmed_mode, Unrestricted);
        assert!(failure_notice("scope denied").contains("scope denied"));
        assert_eq!(
            state.on_command_finished("missing", Ok(()), Some("t1")),
            ModeCommandOutcome::Ignored
        );
    }

    #[test]
    fn b15_thread_switch_before_mode_reply_sends_nothing_into_wrong_thread() {
        let mut state = ThreadModeState::new("t1", Unrestricted);
        state.choose_mode(AskFirst);
        let _ = state.begin_send("c1".to_string());
        assert_eq!(
            state.on_command_finished("c1", Ok(()), Some("t2")),
            ModeCommandOutcome::DroppedWrongThread
        );
        assert_eq!(
            state.begin_send("c2".to_string()),
            ModeSendDecision::SendMessage
        );
        let stand_in = StandInCall::default();
        let mut second = ThreadModeState::new("t2", Unrestricted);
        second.choose_mode(AcceptEdits);
        let decision = second.begin_send("c9".to_string());
        let ModeSendDecision::StartModeCommand(command) = decision else {
            return;
        };
        stand_in.start_set_permission_mode(command.command_id.clone(), command.input.clone());
        assert_eq!(
            stand_in.calls(),
            vec![(command.command_id.clone(), command.input.clone())]
        );
    }

    #[test]
    fn p4_apply_thread_mode_without_pending_choice_updates_confirmed_mode() {
        let mut state = ThreadModeState::new("t1", Unrestricted);
        state.apply_thread_mode(AskFirst);
        assert_eq!(state.confirmed_mode, AskFirst);
        assert_eq!(state.pending_mode, None);
        assert_eq!(state.shown_mode(&LOCAL_MODES), AskFirst);
        assert_eq!(
            state.begin_send("c1".to_string()),
            ModeSendDecision::SendMessage
        );
    }

    #[test]
    fn p4_apply_thread_mode_keeps_a_different_pending_choice_and_clears_an_equal_one() {
        let mut state = ThreadModeState::new("t1", Unrestricted);
        state.choose_mode(AcceptEdits);
        state.apply_thread_mode(AskFirst);
        assert_eq!(state.confirmed_mode, AskFirst);
        assert_eq!(state.pending_mode, Some(AcceptEdits));
        state.apply_thread_mode(AcceptEdits);
        assert_eq!(state.confirmed_mode, AcceptEdits);
        assert_eq!(state.pending_mode, None);
    }

    #[test]
    fn p4_apply_thread_mode_during_command_in_flight_keeps_the_command_guard() {
        let mut state = ThreadModeState::new("t1", Unrestricted);
        state.choose_mode(AskFirst);
        let decision = state.begin_send("c1".to_string());
        let ModeSendDecision::StartModeCommand(command) = decision else {
            return;
        };
        state.apply_thread_mode(AskFirst);
        assert_eq!(state.confirmed_mode, AskFirst);
        assert_eq!(state.pending_mode, None);
        assert_eq!(state.in_flight.as_ref(), Some(&command));
        assert_eq!(
            state.begin_send("c2".to_string()),
            ModeSendDecision::DoNothing
        );
        assert_eq!(
            state.on_command_finished("c1", Ok(()), Some("t1")),
            ModeCommandOutcome::SendMessage
        );
        let mut changed = ThreadModeState::new("t2", Unrestricted);
        changed.choose_mode(AskFirst);
        let _ = changed.begin_send("c3".to_string());
        changed.apply_thread_mode(AcceptEdits);
        assert_eq!(changed.confirmed_mode, AcceptEdits);
        assert_eq!(changed.pending_mode, Some(AskFirst));
        assert!(changed.in_flight.is_some());
    }

    #[derive(Default)]
    struct StandInCall {
        calls: Arc<Mutex<Vec<(String, SetThreadPermissionModeInput)>>>,
    }

    impl StandInCall {
        fn calls(&self) -> Vec<(String, SetThreadPermissionModeInput)> {
            self.calls.lock().expect("calls").clone()
        }
    }

    impl SetPermissionModeCall for StandInCall {
        fn start_set_permission_mode(
            &self,
            command_id: String,
            input: SetThreadPermissionModeInput,
        ) {
            self.calls.lock().expect("calls").push((command_id, input));
        }
    }
}
