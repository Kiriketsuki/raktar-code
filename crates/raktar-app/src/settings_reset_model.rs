//! Pure view model for the rejected settings file notice and reset dialog.

use raktar_client::ClientError;
use raktar_wire::{ErrorReason, ErrorTag, SETTINGS_FILE_NOT_REJECTED, SETTINGS_FILE_REJECTED};

use crate::client_ids::{IdError, new_command_id};
use crate::notices::NoticeKind;
use crate::settings_reset_texts::{
    RESET_ALREADY_CLEAR_NOTICE, RESET_CONTROL_LABEL, RESET_DIALOG_BUSY_LABEL,
    RESET_DIALOG_CONFIRM_LABEL, RESET_DIALOG_TEXT, RESET_DIALOG_TITLE, RESET_SUCCESS_NOTICE,
    SETTINGS_REJECTED_NOTICE_ID, SETTINGS_RESET_ACTION_ID, SETTINGS_RESET_ALREADY_CLEAR_NOTICE_ID,
    SETTINGS_RESET_FAILED_NOTICE_ID, SETTINGS_RESET_ID_FAILED_NOTICE_ID,
    SETTINGS_RESET_SUCCESS_NOTICE_ID, id_failure_notice, notice_text_for_problem,
    reset_failed_notice, reset_failed_reason,
};

pub const PROBLEM_FIELD: &str = "problem";
pub const PROBLEM_KIND_FIELD: &str = "kind";
pub const PROBLEM_MESSAGE_FIELD: &str = "message";

const VIEWPORT_SIDE_COUNT: f32 = 2.0;

/// Read a rejected settings file problem from server settings JSON.
pub fn read_settings_file_problem(server_settings: &serde_json::Value) -> Option<String> {
    let problem = server_settings.get(PROBLEM_FIELD)?.as_object()?;
    let kind = problem.get(PROBLEM_KIND_FIELD)?.as_str()?;
    if kind != SETTINGS_FILE_REJECTED {
        return None;
    }
    let message = problem
        .get(PROBLEM_MESSAGE_FIELD)
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    Some(notice_text_for_problem(message))
}

/// True when the server reports that the settings file is not rejected.
pub fn is_not_rejected_error(error: &ClientError) -> bool {
    let Some(refusal) = error.refusal() else {
        return false;
    };
    if refusal.tag != ErrorTag::Conflict {
        return false;
    }
    matches!(
        refusal.reason,
        Some(ErrorReason::Other(reason)) if reason == SETTINGS_FILE_NOT_REJECTED
    )
}

/// Clamp a dialog width and maximum height inside the viewport margins.
pub fn dialog_box_bounds(
    viewport_width: f32,
    viewport_height: f32,
    max_width: f32,
    margin: f32,
) -> (f32, f32) {
    let side_space = VIEWPORT_SIDE_COUNT * margin;
    let width = max_width.min((viewport_width - side_space).max(0.0));
    let max_height = (viewport_height - side_space).max(0.0);
    (width, max_height)
}

/// Clamp a notice width and maximum height inside the viewport gaps.
pub fn notice_box_bounds(
    viewport_width: f32,
    viewport_height: f32,
    max_width: f32,
    top: f32,
    right_gap: f32,
    bottom_gap: f32,
) -> (f32, f32) {
    let side_space = VIEWPORT_SIDE_COUNT * right_gap;
    let width = max_width.min((viewport_width - side_space).max(0.0));
    let max_height = (viewport_height - top - bottom_gap).max(0.0);
    (width, max_height)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResetDialogState {
    #[default]
    Closed,
    Open,
    Resetting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsProblemBanner {
    pub text: String,
    pub show_reset_control: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetDialogContent {
    pub title: String,
    pub text: String,
    pub confirm_label: String,
    pub busy_label: String,
    pub busy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsResetEvent {
    EnvironmentLive {
        problem: Option<String>,
    },
    NoticeClosed,
    ResetRequested,
    DialogCancelled,
    DialogConfirmed,
    ResetReply {
        command_id: String,
        result: Result<(), ClientError>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsResetAction {
    ShowProblemNotice {
        id: &'static str,
        text: String,
        action_id: &'static str,
        action_label: &'static str,
    },
    RemoveProblemNotice {
        id: &'static str,
    },
    OpenDialog(ResetDialogContent),
    SetDialogBusy(bool),
    CloseDialog,
    SendReset {
        command_id: String,
    },
    ShowStatusNotice {
        id: &'static str,
        kind: NoticeKind,
        text: String,
        reason: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SettingsResetModel {
    problem_text: Option<String>,
    notice_shown_for_episode: bool,
    notice_visible: bool,
    dialog: ResetDialogState,
    in_flight_command_id: Option<String>,
}

impl SettingsResetModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub const fn problem_active(&self) -> bool {
        self.problem_text.is_some()
    }

    pub fn problem_text(&self) -> Option<&str> {
        self.problem_text.as_deref()
    }

    pub const fn notice_visible(&self) -> bool {
        self.notice_visible
    }

    pub const fn dialog_state(&self) -> ResetDialogState {
        self.dialog
    }

    pub fn in_flight_command_id(&self) -> Option<&str> {
        self.in_flight_command_id.as_deref()
    }

    pub fn providers_banner(
        &self,
        connected: bool,
        is_local_environment: bool,
    ) -> Option<SettingsProblemBanner> {
        if !connected {
            return None;
        }
        let text = self.problem_text.as_ref()?;
        Some(SettingsProblemBanner {
            text: text.clone(),
            show_reset_control: is_local_environment,
        })
    }

    pub fn apply(
        mut self,
        event: SettingsResetEvent,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
    ) -> (Self, Vec<SettingsResetAction>) {
        match event {
            SettingsResetEvent::EnvironmentLive { problem } => self.apply_environment_live(problem),
            SettingsResetEvent::NoticeClosed => {
                self.notice_visible = false;
                (self, Vec::new())
            }
            SettingsResetEvent::ResetRequested => self.apply_reset_requested(),
            SettingsResetEvent::DialogCancelled => self.apply_dialog_cancelled(),
            SettingsResetEvent::DialogConfirmed => self.apply_dialog_confirmed(id_source),
            SettingsResetEvent::ResetReply { command_id, result } => {
                self.apply_reset_reply(command_id, result)
            }
        }
    }

    fn apply_environment_live(
        mut self,
        problem: Option<String>,
    ) -> (Self, Vec<SettingsResetAction>) {
        if let Some(text) = problem {
            self.problem_text = Some(text.clone());
            if self.notice_shown_for_episode {
                return (self, Vec::new());
            }
            self.notice_shown_for_episode = true;
            self.notice_visible = true;
            let action = SettingsResetAction::ShowProblemNotice {
                id: SETTINGS_REJECTED_NOTICE_ID,
                text,
                action_id: SETTINGS_RESET_ACTION_ID,
                action_label: RESET_CONTROL_LABEL,
            };
            return (self, vec![action]);
        }

        self.problem_text = None;
        self.notice_shown_for_episode = false;
        let mut actions = Vec::new();
        if self.notice_visible {
            self.notice_visible = false;
            actions.push(SettingsResetAction::RemoveProblemNotice {
                id: SETTINGS_REJECTED_NOTICE_ID,
            });
        }
        // Leave the dialog open while a reset call is waiting for its reply.
        if self.dialog == ResetDialogState::Open {
            self.dialog = ResetDialogState::Closed;
            actions.push(SettingsResetAction::CloseDialog);
        }
        (self, actions)
    }

    fn apply_reset_requested(mut self) -> (Self, Vec<SettingsResetAction>) {
        if self.problem_text.is_none() || self.dialog != ResetDialogState::Closed {
            return (self, Vec::new());
        }
        self.dialog = ResetDialogState::Open;
        let content = ResetDialogContent {
            title: RESET_DIALOG_TITLE.to_string(),
            text: RESET_DIALOG_TEXT.to_string(),
            confirm_label: RESET_DIALOG_CONFIRM_LABEL.to_string(),
            busy_label: RESET_DIALOG_BUSY_LABEL.to_string(),
            busy: false,
        };
        (self, vec![SettingsResetAction::OpenDialog(content)])
    }

    fn apply_dialog_cancelled(mut self) -> (Self, Vec<SettingsResetAction>) {
        if self.dialog != ResetDialogState::Open {
            return (self, Vec::new());
        }
        self.dialog = ResetDialogState::Closed;
        (self, vec![SettingsResetAction::CloseDialog])
    }

    fn apply_dialog_confirmed(
        mut self,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
    ) -> (Self, Vec<SettingsResetAction>) {
        if self.dialog != ResetDialogState::Open {
            return (self, Vec::new());
        }
        match new_command_id(id_source) {
            Ok(command_id) => {
                self.dialog = ResetDialogState::Resetting;
                self.in_flight_command_id = Some(command_id.clone());
                let actions = vec![
                    SettingsResetAction::SetDialogBusy(true),
                    SettingsResetAction::SendReset { command_id },
                ];
                (self, actions)
            }
            Err(error) => {
                let actions = vec![
                    SettingsResetAction::ShowStatusNotice {
                        id: SETTINGS_RESET_ID_FAILED_NOTICE_ID,
                        kind: NoticeKind::Error,
                        text: id_failure_notice(error.message()),
                        reason: Some(error.message().to_string()),
                    },
                    SettingsResetAction::SetDialogBusy(false),
                ];
                (self, actions)
            }
        }
    }

    fn apply_reset_reply(
        mut self,
        command_id: String,
        result: Result<(), ClientError>,
    ) -> (Self, Vec<SettingsResetAction>) {
        if self.dialog != ResetDialogState::Resetting
            || self.in_flight_command_id.as_deref() != Some(command_id.as_str())
        {
            return (self, Vec::new());
        }
        self.in_flight_command_id = None;
        match result {
            Ok(()) => self.finish_reset_cleared(
                SETTINGS_RESET_SUCCESS_NOTICE_ID,
                NoticeKind::Success,
                RESET_SUCCESS_NOTICE,
            ),
            Err(error) if is_not_rejected_error(&error) => self.finish_reset_cleared(
                SETTINGS_RESET_ALREADY_CLEAR_NOTICE_ID,
                NoticeKind::Info,
                RESET_ALREADY_CLEAR_NOTICE,
            ),
            Err(error) => self.finish_reset_failed(&error),
        }
    }

    fn finish_reset_cleared(
        mut self,
        id: &'static str,
        kind: NoticeKind,
        text: &str,
    ) -> (Self, Vec<SettingsResetAction>) {
        self.dialog = ResetDialogState::Closed;
        self.problem_text = None;
        self.notice_shown_for_episode = false;
        let mut actions = Vec::new();
        if self.notice_visible {
            self.notice_visible = false;
            actions.push(SettingsResetAction::RemoveProblemNotice {
                id: SETTINGS_REJECTED_NOTICE_ID,
            });
        }
        actions.push(SettingsResetAction::CloseDialog);
        actions.push(SettingsResetAction::ShowStatusNotice {
            id,
            kind,
            text: text.to_string(),
            reason: None,
        });
        (self, actions)
    }

    fn finish_reset_failed(mut self, error: &ClientError) -> (Self, Vec<SettingsResetAction>) {
        let mut actions = vec![SettingsResetAction::ShowStatusNotice {
            id: SETTINGS_RESET_FAILED_NOTICE_ID,
            kind: NoticeKind::Error,
            text: reset_failed_notice(error),
            reason: Some(reset_failed_reason(error).to_string()),
        }];
        if self.problem_text.is_some() {
            self.dialog = ResetDialogState::Open;
            actions.push(SettingsResetAction::SetDialogBusy(false));
        } else {
            self.dialog = ResetDialogState::Closed;
            actions.push(SettingsResetAction::CloseDialog);
        }
        (self, actions)
    }
}

/// Pure state machine for the keyboard binding problem notice of spec 15 B159.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BindingProblemNoticeModel {
    last_shown_message: Option<String>,
}

impl BindingProblemNoticeModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn apply_live_problems(mut self, first_message: Option<String>) -> (Self, Option<String>) {
        let normalized = first_message
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty());
        match normalized {
            Some(message) => {
                if self.last_shown_message.as_deref() == Some(message.as_str()) {
                    return (self, None);
                }
                self.last_shown_message = Some(message.clone());
                (self, Some(message))
            }
            None => {
                self.last_shown_message = None;
                (self, None)
            }
        }
    }
}

#[cfg(test)]
#[path = "settings_reset_model_tests.rs"]
mod tests;
