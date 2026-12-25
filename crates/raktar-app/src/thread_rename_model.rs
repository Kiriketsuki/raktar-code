//! Pure view model for inline thread rename in both sidebar row and top bar.
//! Covers spec 09 B19 to B23, B49, E1 to E5, E14, E21 and spec 11 B1 to B6, E2 to E5.

use std::collections::BTreeMap;
use std::fmt;

use raktar_client::CatalogPhase;

use crate::catalog_data::CatalogData;
use crate::composer_model::trim_white_space;
use crate::thread_actions_texts::{
    RENAME_BLANK_NOTICE_ID, RENAME_BLANK_NOTICE_TEXT, RENAME_DISCONNECTED_NOTICE_ID,
    RENAME_DISCONNECTED_NOTICE_TEXT, RENAME_FAILED_NOTICE_PREFIX, RENAME_IN_FLIGHT_NOTICE_ID,
    RENAME_IN_FLIGHT_NOTICE_TEXT, rename_failed_notice,
};

const REDACTED_DEBUG: &str = "[redacted]";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameTarget {
    SidebarRow,
    TopBar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameKey {
    Enter,
    Escape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameBlurCause {
    WindowDeactivated,
    RowScrolledOut,
    MovedToButton,
    Other,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ActiveRename {
    pub thread_id: String,
    pub target: RenameTarget,
    server_title: String,
    draft_text: String,
}

impl ActiveRename {
    pub fn draft_text(&self) -> &str {
        &self.draft_text
    }

    pub fn server_title(&self) -> &str {
        &self.server_title
    }
}

impl fmt::Debug for ActiveRename {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ActiveRename")
            .field("thread_id", &self.thread_id)
            .field("target", &self.target)
            .field("server_title", &REDACTED_DEBUG)
            .field("draft_text", &REDACTED_DEBUG)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum RenameEffect {
    OpenField {
        thread_id: String,
        target: RenameTarget,
        initial_title: String,
    },
    CloseField {
        restore_row_focus: bool,
    },
    SendRename {
        command_id: String,
        thread_id: String,
        title: String,
    },
    ShowWarning {
        id: String,
        text: String,
    },
    ShowError {
        id: String,
        text: String,
        reason: String,
    },
}

impl fmt::Debug for RenameEffect {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OpenField {
                thread_id, target, ..
            } => formatter
                .debug_struct("RenameEffect::OpenField")
                .field("thread_id", thread_id)
                .field("target", target)
                .field("initial_title", &REDACTED_DEBUG)
                .finish(),
            Self::CloseField { restore_row_focus } => formatter
                .debug_struct("RenameEffect::CloseField")
                .field("restore_row_focus", restore_row_focus)
                .finish(),
            Self::SendRename {
                command_id,
                thread_id,
                ..
            } => formatter
                .debug_struct("RenameEffect::SendRename")
                .field("command_id", command_id)
                .field("thread_id", thread_id)
                .field("title", &REDACTED_DEBUG)
                .finish(),
            Self::ShowWarning { id, text } => formatter
                .debug_struct("RenameEffect::ShowWarning")
                .field("id", id)
                .field("text", text)
                .finish(),
            Self::ShowError { id, text, reason } => formatter
                .debug_struct("RenameEffect::ShowError")
                .field("id", id)
                .field("text", text)
                .field("reason", reason)
                .finish(),
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct ThreadRenameModel {
    active: Option<ActiveRename>,
    in_flight: BTreeMap<String, String>,
}

impl fmt::Debug for ThreadRenameModel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ThreadRenameModel")
            .field("active", &self.active)
            .field("in_flight_count", &self.in_flight.len())
            .finish()
    }
}

impl ThreadRenameModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn active(&self) -> Option<&ActiveRename> {
        self.active.as_ref()
    }

    pub fn is_open(&self) -> bool {
        self.active.is_some()
    }

    pub fn is_editing(&self, thread_id: &str, target: RenameTarget) -> bool {
        self.active
            .as_ref()
            .is_some_and(|session| session.thread_id == thread_id && session.target == target)
    }

    pub fn is_in_flight(&self, thread_id: &str) -> bool {
        self.in_flight.contains_key(thread_id)
    }

    /// Start inline rename for a thread in the sidebar row or top bar.
    /// If another rename field is already open, ends it by the blur rule first (D9).
    /// Blocks a second rename on the same thread while the first command is in flight.
    pub fn start<F>(
        mut self,
        thread_id: impl Into<String>,
        target: RenameTarget,
        current_title: impl Into<String>,
        can_operate: bool,
        connected: bool,
        new_command_id: F,
    ) -> (Self, Vec<RenameEffect>)
    where
        F: FnOnce() -> Result<String, String>,
    {
        if !can_operate {
            return (self, Vec::new());
        }
        let thread_id = thread_id.into();
        if self.is_editing(&thread_id, target) {
            return (self, Vec::new());
        }
        let (next, mut effects) = self.commit_prior_active(connected, can_operate, new_command_id);
        self = next;
        if self.in_flight.contains_key(&thread_id) {
            effects.push(RenameEffect::ShowWarning {
                id: RENAME_IN_FLIGHT_NOTICE_ID.to_string(),
                text: RENAME_IN_FLIGHT_NOTICE_TEXT.to_string(),
            });
            return (self, effects);
        }
        let title = current_title.into();
        self.active = Some(ActiveRename {
            thread_id: thread_id.clone(),
            target,
            server_title: title.clone(),
            draft_text: title.clone(),
        });
        effects.push(RenameEffect::OpenField {
            thread_id,
            target,
            initial_title: title,
        });
        (self, effects)
    }

    fn commit_prior_active<F>(
        self,
        connected: bool,
        can_operate: bool,
        new_command_id: F,
    ) -> (Self, Vec<RenameEffect>)
    where
        F: FnOnce() -> Result<String, String>,
    {
        if self.active.is_some() {
            self.on_blur(
                RenameBlurCause::Other,
                connected,
                can_operate,
                new_command_id,
            )
        } else {
            (self, Vec::new())
        }
    }

    /// Update the draft text as the person edits the rename field.
    pub fn set_draft(mut self, text: impl Into<String>) -> Self {
        if let Some(session) = self.active.as_mut() {
            session.draft_text = text.into();
        }
        self
    }

    /// Handle Enter or Escape inside the rename field (spec 09 B20, 11 B3).
    pub fn on_key<F>(
        mut self,
        key: RenameKey,
        repeat: bool,
        composition_open: bool,
        connected: bool,
        can_operate: bool,
        new_command_id: F,
    ) -> (Self, Vec<RenameEffect>)
    where
        F: FnOnce() -> Result<String, String>,
    {
        if self.active.is_none() || composition_open {
            return (self, Vec::new());
        }
        match key {
            RenameKey::Escape => {
                let target = self.active.take().map(|session| session.target);
                let restore_row_focus = target == Some(RenameTarget::SidebarRow);
                (self, vec![RenameEffect::CloseField { restore_row_focus }])
            }
            RenameKey::Enter => {
                if repeat {
                    return (self, Vec::new());
                }
                self.commit_active(connected, can_operate, true, new_command_id)
            }
        }
    }

    /// Handle focus loss of the rename field (spec 09 B20, 11 B3, window focus and scroll).
    pub fn on_blur<F>(
        mut self,
        cause: RenameBlurCause,
        connected: bool,
        can_operate: bool,
        new_command_id: F,
    ) -> (Self, Vec<RenameEffect>)
    where
        F: FnOnce() -> Result<String, String>,
    {
        let Some(target) = self.active.as_ref().map(|session| session.target) else {
            return (self, Vec::new());
        };
        match cause {
            RenameBlurCause::WindowDeactivated | RenameBlurCause::RowScrolledOut => {
                (self, Vec::new())
            }
            RenameBlurCause::MovedToButton if target == RenameTarget::TopBar => {
                self.active = None;
                (
                    self,
                    vec![RenameEffect::CloseField {
                        restore_row_focus: false,
                    }],
                )
            }
            RenameBlurCause::MovedToButton | RenameBlurCause::Other => {
                self.commit_active(connected, can_operate, false, new_command_id)
            }
        }
    }

    /// Close the open field without committing if `state-operate` scope is lost (09 B49, E21).
    pub fn on_scope_changed(mut self, can_operate: bool) -> (Self, Vec<RenameEffect>) {
        if !can_operate && self.active.take().is_some() {
            return (
                self,
                vec![RenameEffect::CloseField {
                    restore_row_focus: false,
                }],
            );
        }
        (self, Vec::new())
    }

    /// Clear rename state when the environment identity changes (spec 14 B161).
    pub fn on_environment_changed(mut self) -> (Self, Vec<RenameEffect>) {
        self.in_flight.clear();
        if self.active.take().is_some() {
            return (
                self,
                vec![RenameEffect::CloseField {
                    restore_row_focus: false,
                }],
            );
        }
        (self, Vec::new())
    }

    /// Keep draft text on external title updates, and close if the thread leaves or retires.
    pub fn on_catalog_changed(mut self, catalog: &CatalogData) -> (Self, Vec<RenameEffect>) {
        let Some((thread_id, target)) = self
            .active
            .as_ref()
            .map(|session| (session.thread_id.clone(), session.target))
        else {
            return (self, Vec::new());
        };
        if let Some(row) = catalog.thread(&thread_id) {
            if catalog.phase == CatalogPhase::Live
                && target == RenameTarget::SidebarRow
                && row.retired
            {
                self.active = None;
                return (
                    self,
                    vec![RenameEffect::CloseField {
                        restore_row_focus: false,
                    }],
                );
            }
            if let Some(session) = self.active.as_mut() {
                session.server_title = row.title.clone();
            }
            return (self, Vec::new());
        }
        if catalog.phase == CatalogPhase::Live {
            self.active = None;
            return (
                self,
                vec![RenameEffect::CloseField {
                    restore_row_focus: false,
                }],
            );
        }
        (self, Vec::new())
    }

    /// Update the known server title from a thread event while keeping the typed text.
    pub fn on_thread_title_changed(mut self, thread_id: &str, new_title: &str) -> Self {
        if let Some(session) = self.active.as_mut()
            && session.thread_id == thread_id
        {
            session.server_title = new_title.to_string();
        }
        self
    }

    /// Close the field if the thread view reports deletion.
    pub fn on_thread_deleted(mut self, thread_id: &str) -> (Self, Vec<RenameEffect>) {
        if self
            .active
            .as_ref()
            .is_some_and(|session| session.thread_id == thread_id)
        {
            self.active = None;
            return (
                self,
                vec![RenameEffect::CloseField {
                    restore_row_focus: false,
                }],
            );
        }
        (self, Vec::new())
    }

    /// Apply a completed rename command reply.
    pub fn on_command_finished(
        mut self,
        command_id: &str,
        result: Result<i64, String>,
    ) -> (Self, Vec<RenameEffect>) {
        let thread_id = self
            .in_flight
            .iter()
            .find(|(_, pending_id)| pending_id.as_str() == command_id)
            .map(|(thread_id, _)| thread_id.clone());
        let Some(thread_id) = thread_id else {
            return (self, Vec::new());
        };
        self.in_flight.remove(&thread_id);
        match result {
            Ok(_cursor) => (self, Vec::new()),
            Err(reason) => (
                self,
                vec![RenameEffect::ShowError {
                    id: format!("{RENAME_FAILED_NOTICE_PREFIX}{thread_id}"),
                    text: rename_failed_notice(&reason),
                    reason,
                }],
            ),
        }
    }

    /// Fail any in-flight renames when the connection drops so the thread never stays locked.
    pub fn on_connection_changed(mut self, connected: bool) -> (Self, Vec<RenameEffect>) {
        if connected || self.in_flight.is_empty() {
            return (self, Vec::new());
        }
        let pending = std::mem::take(&mut self.in_flight);
        let effects = pending
            .into_keys()
            .map(|thread_id| RenameEffect::ShowError {
                id: format!("{RENAME_FAILED_NOTICE_PREFIX}{thread_id}"),
                text: RENAME_DISCONNECTED_NOTICE_TEXT.to_string(),
                reason: RENAME_DISCONNECTED_NOTICE_TEXT.to_string(),
            })
            .collect();
        (self, effects)
    }

    fn commit_active<F>(
        mut self,
        connected: bool,
        can_operate: bool,
        from_enter: bool,
        new_command_id: F,
    ) -> (Self, Vec<RenameEffect>)
    where
        F: FnOnce() -> Result<String, String>,
    {
        let Some(session) = self.active.take() else {
            return (self, Vec::new());
        };
        let restore_row_focus = from_enter && session.target == RenameTarget::SidebarRow;
        let mut effects = vec![RenameEffect::CloseField { restore_row_focus }];
        if let Some(effect) =
            self.validate_and_send(session, connected, can_operate, new_command_id)
        {
            effects.push(effect);
        }
        (self, effects)
    }

    fn validate_and_send<F>(
        &mut self,
        session: ActiveRename,
        connected: bool,
        can_operate: bool,
        new_command_id: F,
    ) -> Option<RenameEffect>
    where
        F: FnOnce() -> Result<String, String>,
    {
        if !can_operate {
            return None;
        }
        let trimmed = trim_white_space(&session.draft_text);
        if trimmed.is_empty() {
            return Some(RenameEffect::ShowWarning {
                id: RENAME_BLANK_NOTICE_ID.to_string(),
                text: RENAME_BLANK_NOTICE_TEXT.to_string(),
            });
        }
        if trimmed == trim_white_space(&session.server_title) {
            return None;
        }
        if !connected {
            return Some(RenameEffect::ShowError {
                id: RENAME_DISCONNECTED_NOTICE_ID.to_string(),
                text: RENAME_DISCONNECTED_NOTICE_TEXT.to_string(),
                reason: RENAME_DISCONNECTED_NOTICE_TEXT.to_string(),
            });
        }
        if self.in_flight.contains_key(&session.thread_id) {
            return Some(RenameEffect::ShowWarning {
                id: RENAME_IN_FLIGHT_NOTICE_ID.to_string(),
                text: RENAME_IN_FLIGHT_NOTICE_TEXT.to_string(),
            });
        }
        self.record_and_send(session.thread_id, trimmed.to_string(), new_command_id)
    }

    fn record_and_send<F>(
        &mut self,
        thread_id: String,
        title: String,
        new_command_id: F,
    ) -> Option<RenameEffect>
    where
        F: FnOnce() -> Result<String, String>,
    {
        match new_command_id() {
            Ok(command_id) => {
                self.in_flight.insert(thread_id.clone(), command_id.clone());
                Some(RenameEffect::SendRename {
                    command_id,
                    thread_id,
                    title,
                })
            }
            Err(reason) => Some(RenameEffect::ShowError {
                id: format!("{RENAME_FAILED_NOTICE_PREFIX}{thread_id}"),
                text: rename_failed_notice(&reason),
                reason,
            }),
        }
    }
}

#[cfg(test)]
#[path = "thread_rename_model_tests.rs"]
mod tests;
