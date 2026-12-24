//! Pure view model for thread deletion, confirmation, next-thread fallback and unsent text cleanup.
//! Covers spec 09 B24 to B30, E6 to E12, E14, spec 08 B37 and spec 14 B166.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use raktar_client::CatalogPhase;

use crate::catalog_data::CatalogData;
use crate::route_view::Route;
use crate::thread_actions_texts::{
    DELETE_DIALOG_CONFIRM_LABEL, DELETE_DIALOG_TITLE, DELETE_DISCONNECTED_NOTICE_ID,
    DELETE_DISCONNECTED_NOTICE_TEXT, DELETE_FAILED_NOTICE_PREFIX,
    DELETE_NAVIGATION_FAILED_NOTICE_ID, delete_dialog_text, delete_failed_notice,
    delete_navigation_failed_notice,
};

const REDACTED_DEBUG: &str = "[redacted]";

#[derive(Clone, PartialEq, Eq)]
pub struct PendingDeleteConfirm {
    pub thread_id: String,
    pub environment_id: String,
    pub project_id: String,
    title: String,
}

impl fmt::Debug for PendingDeleteConfirm {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PendingDeleteConfirm")
            .field("thread_id", &self.thread_id)
            .field("environment_id", &self.environment_id)
            .field("project_id", &self.project_id)
            .field("title", &REDACTED_DEBUG)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InFlightDelete {
    command_id: String,
    thread_id: String,
    environment_id: String,
    project_id: String,
    route_handled: bool,
    accepted: bool,
    confirmed_gone: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub enum DeleteEffect {
    OpenDialog {
        title: String,
        text: String,
        confirm_label: String,
    },
    CloseDialog,
    SendDelete {
        command_id: String,
        thread_id: String,
    },
    ReplaceRoute(Route),
    ClearSavedText {
        environment_id: String,
        thread_id: String,
    },
    ShowError {
        id: String,
        text: String,
        reason: String,
    },
}

impl fmt::Debug for DeleteEffect {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OpenDialog {
                title,
                confirm_label,
                ..
            } => formatter
                .debug_struct("DeleteEffect::OpenDialog")
                .field("title", title)
                .field("text", &REDACTED_DEBUG)
                .field("confirm_label", confirm_label)
                .finish(),
            Self::CloseDialog => formatter.write_str("DeleteEffect::CloseDialog"),
            Self::SendDelete {
                command_id,
                thread_id,
            } => formatter
                .debug_struct("DeleteEffect::SendDelete")
                .field("command_id", command_id)
                .field("thread_id", thread_id)
                .finish(),
            Self::ReplaceRoute(route) => formatter
                .debug_tuple("DeleteEffect::ReplaceRoute")
                .field(route)
                .finish(),
            Self::ClearSavedText {
                environment_id,
                thread_id,
            } => formatter
                .debug_struct("DeleteEffect::ClearSavedText")
                .field("environment_id", environment_id)
                .field("thread_id", thread_id)
                .finish(),
            Self::ShowError { id, text, reason } => formatter
                .debug_struct("DeleteEffect::ShowError")
                .field("id", id)
                .field("text", text)
                .field("reason", reason)
                .finish(),
        }
    }
}

/// Choose the next thread after deleting the open thread (spec 09 B27).
/// Takes another active non-retired thread of the same project in which the person wrote last.
/// Falls back to creation time when the person wrote no message, then greater thread id as text.
pub fn pick_next_thread_after_delete(
    deleted_thread_id: &str,
    deleted_project_id: &str,
    catalog: &CatalogData,
) -> Option<String> {
    catalog
        .threads
        .iter()
        .filter(|row| {
            row.thread_id != deleted_thread_id
                && row.project_id == deleted_project_id
                && !row.retired
        })
        .max_by(|left, right| {
            left.activity_time()
                .cmp(&right.activity_time())
                .then_with(|| left.thread_id.cmp(&right.thread_id))
        })
        .map(|row| row.thread_id.clone())
}

/// Compute the replacement route after an own delete of an open thread (spec 09 B27, 08 B37).
pub fn next_route_after_delete(
    deleted_thread_id: &str,
    environment_id: &str,
    project_id: &str,
    catalog: &CatalogData,
) -> Route {
    match pick_next_thread_after_delete(deleted_thread_id, project_id, catalog) {
        Some(thread_id) => Route::Thread {
            environment_id: environment_id.to_string(),
            thread_id,
        },
        None => Route::Home,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreadDeleteModel {
    confirming: Option<PendingDeleteConfirm>,
    in_flight: BTreeMap<String, InFlightDelete>,
    seen_live_threads: BTreeSet<String>,
}

impl ThreadDeleteModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn confirming(&self) -> Option<&PendingDeleteConfirm> {
        self.confirming.as_ref()
    }

    pub fn is_confirming(&self) -> bool {
        self.confirming.is_some()
    }

    pub fn is_own_delete(&self, thread_id: &str) -> bool {
        self.in_flight.contains_key(thread_id)
    }

    pub fn in_flight_count(&self) -> usize {
        self.in_flight.len()
    }

    /// Start a delete from the row menu (spec 09 B24, B25, E14).
    #[allow(clippy::too_many_arguments)]
    pub fn request_delete<F>(
        mut self,
        thread_id: impl Into<String>,
        environment_id: impl Into<String>,
        project_id: impl Into<String>,
        title: impl Into<String>,
        can_operate: bool,
        connected: bool,
        confirm_before_delete: bool,
        new_command_id: F,
    ) -> (Self, Vec<DeleteEffect>)
    where
        F: FnOnce() -> Result<String, String>,
    {
        if !can_operate {
            return (self, Vec::new());
        }
        let thread_id = thread_id.into();
        if self.in_flight.contains_key(&thread_id) {
            return (self, Vec::new());
        }
        if !connected {
            return (self, vec![disconnected_delete_error()]);
        }
        let environment_id = environment_id.into();
        let project_id = project_id.into();
        let title = title.into();
        if confirm_before_delete {
            let text = delete_dialog_text(&title);
            self.confirming = Some(PendingDeleteConfirm {
                thread_id,
                environment_id,
                project_id,
                title,
            });
            return (
                self,
                vec![DeleteEffect::OpenDialog {
                    title: DELETE_DIALOG_TITLE.to_string(),
                    text,
                    confirm_label: DELETE_DIALOG_CONFIRM_LABEL.to_string(),
                }],
            );
        }
        self.begin_delete(thread_id, environment_id, project_id, new_command_id)
    }

    /// Confirm the open delete dialog (spec 09 B25, B26).
    pub fn confirm_dialog<F>(
        mut self,
        connected: bool,
        can_operate: bool,
        new_command_id: F,
    ) -> (Self, Vec<DeleteEffect>)
    where
        F: FnOnce() -> Result<String, String>,
    {
        let Some(pending) = self.confirming.take() else {
            return (self, Vec::new());
        };
        let mut effects = vec![DeleteEffect::CloseDialog];
        if !can_operate || self.in_flight.contains_key(&pending.thread_id) {
            return (self, effects);
        }
        if !connected {
            effects.push(disconnected_delete_error());
            return (self, effects);
        }
        let (next, mut started) = self.begin_delete(
            pending.thread_id,
            pending.environment_id,
            pending.project_id,
            new_command_id,
        );
        effects.append(&mut started);
        (next, effects)
    }

    /// Cancel the open delete dialog without sending any command (spec 09 B25, E6).
    pub fn cancel_dialog(mut self) -> (Self, Vec<DeleteEffect>) {
        if self.confirming.take().is_some() {
            return (self, vec![DeleteEffect::CloseDialog]);
        }
        (self, Vec::new())
    }

    /// Close confirmation if `state-operate` scope is lost.
    pub fn on_scope_changed(mut self, can_operate: bool) -> (Self, Vec<DeleteEffect>) {
        if !can_operate && self.confirming.take().is_some() {
            return (self, vec![DeleteEffect::CloseDialog]);
        }
        (self, Vec::new())
    }

    /// Handle a completed delete command reply (spec 09 B26 to B28, E8, E10, E11).
    pub fn on_command_finished(
        mut self,
        command_id: &str,
        result: Result<i64, String>,
        current_route: &Route,
        catalog: &CatalogData,
    ) -> (Self, Vec<DeleteEffect>) {
        let thread_id = self
            .in_flight
            .iter()
            .find(|(_, entry)| entry.command_id == command_id)
            .map(|(thread_id, _)| thread_id.clone());
        let Some(thread_id) = thread_id else {
            return (self, Vec::new());
        };
        match result {
            Ok(_cursor) => self.handle_delete_accepted(&thread_id, current_route, catalog),
            Err(reason) => self.handle_delete_failed(&thread_id, reason),
        }
    }

    /// Observe a catalog update. Only a live catalog counts as proof of removal (14 B166).
    pub fn on_catalog_changed(
        mut self,
        catalog: &CatalogData,
        current_route: &Route,
        environment_id: &str,
    ) -> (Self, Vec<DeleteEffect>) {
        if catalog.phase != CatalogPhase::Live {
            return (self, Vec::new());
        }
        let mut effects = Vec::new();
        if self
            .confirming
            .as_ref()
            .is_some_and(|pending| catalog.thread(&pending.thread_id).is_none())
        {
            self.confirming = None;
            effects.push(DeleteEffect::CloseDialog);
        }
        let live_ids: BTreeSet<String> = catalog
            .threads
            .iter()
            .map(|row| row.thread_id.clone())
            .collect();
        let mut cleared = BTreeSet::new();
        self.apply_own_catalog_removals(
            catalog,
            current_route,
            &live_ids,
            &mut cleared,
            &mut effects,
        );
        for previous_id in &self.seen_live_threads {
            if !live_ids.contains(previous_id) && cleared.insert(previous_id.clone()) {
                effects.push(DeleteEffect::ClearSavedText {
                    environment_id: environment_id.to_string(),
                    thread_id: previous_id.clone(),
                });
            }
        }
        self.seen_live_threads = live_ids;
        (self, effects)
    }

    /// Observe `ThreadPhase::Deleted` on the thread stream (never `absent`).
    pub fn on_thread_deleted_phase(
        mut self,
        thread_id: &str,
        environment_id: &str,
        current_route: &Route,
        catalog: &CatalogData,
    ) -> (Self, Vec<DeleteEffect>) {
        let mut effects = Vec::new();
        if self
            .confirming
            .as_ref()
            .is_some_and(|pending| pending.thread_id == thread_id)
        {
            self.confirming = None;
            effects.push(DeleteEffect::CloseDialog);
        }
        effects.push(DeleteEffect::ClearSavedText {
            environment_id: environment_id.to_string(),
            thread_id: thread_id.to_string(),
        });
        if let Some(entry) = self.in_flight.get_mut(thread_id) {
            entry.confirmed_gone = true;
            if !entry.route_handled && route_matches_thread(current_route, thread_id) {
                entry.route_handled = true;
                effects.push(DeleteEffect::ReplaceRoute(next_route_after_delete(
                    thread_id,
                    &entry.environment_id,
                    &entry.project_id,
                    catalog,
                )));
            }
            if entry.accepted {
                self.in_flight.remove(thread_id);
            }
        }
        self.seen_live_threads.remove(thread_id);
        (self, effects)
    }

    /// Build the error notice when navigation fails after delete (spec 09 B27, E12, A20).
    pub fn navigation_failed_effect(reason: impl Into<String>) -> DeleteEffect {
        let reason = reason.into();
        DeleteEffect::ShowError {
            id: DELETE_NAVIGATION_FAILED_NOTICE_ID.to_string(),
            text: delete_navigation_failed_notice(&reason),
            reason,
        }
    }

    fn begin_delete<F>(
        mut self,
        thread_id: String,
        environment_id: String,
        project_id: String,
        new_command_id: F,
    ) -> (Self, Vec<DeleteEffect>)
    where
        F: FnOnce() -> Result<String, String>,
    {
        match new_command_id() {
            Ok(command_id) => {
                self.in_flight.insert(
                    thread_id.clone(),
                    InFlightDelete {
                        command_id: command_id.clone(),
                        thread_id: thread_id.clone(),
                        environment_id,
                        project_id,
                        route_handled: false,
                        accepted: false,
                        confirmed_gone: false,
                    },
                );
                (
                    self,
                    vec![DeleteEffect::SendDelete {
                        command_id,
                        thread_id,
                    }],
                )
            }
            Err(reason) => (
                self,
                vec![DeleteEffect::ShowError {
                    id: format!("{DELETE_FAILED_NOTICE_PREFIX}{thread_id}"),
                    text: delete_failed_notice(&reason),
                    reason,
                }],
            ),
        }
    }

    fn handle_delete_accepted(
        mut self,
        thread_id: &str,
        current_route: &Route,
        catalog: &CatalogData,
    ) -> (Self, Vec<DeleteEffect>) {
        let mut effects = Vec::new();
        let mut remove = false;
        if let Some(entry) = self.in_flight.get_mut(thread_id) {
            entry.accepted = true;
            effects.push(DeleteEffect::ClearSavedText {
                environment_id: entry.environment_id.clone(),
                thread_id: entry.thread_id.clone(),
            });
            if !entry.route_handled && route_matches_thread(current_route, thread_id) {
                entry.route_handled = true;
                effects.push(DeleteEffect::ReplaceRoute(next_route_after_delete(
                    thread_id,
                    &entry.environment_id,
                    &entry.project_id,
                    catalog,
                )));
            }
            remove = entry.confirmed_gone;
        }
        if remove {
            self.in_flight.remove(thread_id);
        }
        (self, effects)
    }

    fn handle_delete_failed(
        mut self,
        thread_id: &str,
        reason: String,
    ) -> (Self, Vec<DeleteEffect>) {
        let Some(entry) = self.in_flight.remove(thread_id) else {
            return (self, Vec::new());
        };
        if entry.confirmed_gone {
            return (self, Vec::new());
        }
        (
            self,
            vec![DeleteEffect::ShowError {
                id: format!("{DELETE_FAILED_NOTICE_PREFIX}{thread_id}"),
                text: delete_failed_notice(&reason),
                reason,
            }],
        )
    }

    fn apply_own_catalog_removals(
        &mut self,
        catalog: &CatalogData,
        current_route: &Route,
        live_ids: &BTreeSet<String>,
        cleared: &mut BTreeSet<String>,
        effects: &mut Vec<DeleteEffect>,
    ) {
        let gone_ids: Vec<String> = self
            .in_flight
            .keys()
            .filter(|thread_id| !live_ids.contains(*thread_id))
            .cloned()
            .collect();
        for thread_id in gone_ids {
            let mut remove = false;
            if let Some(entry) = self.in_flight.get_mut(&thread_id) {
                entry.confirmed_gone = true;
                if cleared.insert(thread_id.clone()) {
                    effects.push(DeleteEffect::ClearSavedText {
                        environment_id: entry.environment_id.clone(),
                        thread_id: thread_id.clone(),
                    });
                }
                if !entry.route_handled && route_matches_thread(current_route, &thread_id) {
                    entry.route_handled = true;
                    effects.push(DeleteEffect::ReplaceRoute(next_route_after_delete(
                        &thread_id,
                        &entry.environment_id,
                        &entry.project_id,
                        catalog,
                    )));
                }
                remove = entry.accepted;
            }
            if remove {
                self.in_flight.remove(&thread_id);
            }
        }
    }
}

fn route_matches_thread(route: &Route, thread_id: &str) -> bool {
    route.thread_id() == Some(thread_id)
}

fn disconnected_delete_error() -> DeleteEffect {
    DeleteEffect::ShowError {
        id: DELETE_DISCONNECTED_NOTICE_ID.to_string(),
        text: DELETE_DISCONNECTED_NOTICE_TEXT.to_string(),
        reason: DELETE_DISCONNECTED_NOTICE_TEXT.to_string(),
    }
}

#[cfg(test)]
#[path = "thread_delete_model_tests.rs"]
mod tests;
