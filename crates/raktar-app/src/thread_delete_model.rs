//! Pure view model for thread deletion, confirmation, next-thread fallback and unsent text cleanup.
//! Covers spec 09 B24 to B30, E6 to E12, E14, spec 08 B37 and spec 14 B161, B166.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use raktar_client::CatalogPhase;

use crate::catalog_data::CatalogData;
use crate::route_view::Route;
use crate::thread_actions_texts::{
    DELETE_DIALOG_CONFIRM_LABEL, DELETE_DIALOG_TITLE, DELETE_DISCONNECTED_NOTICE_ID,
    DELETE_DISCONNECTED_NOTICE_TEXT, DELETE_FAILED_NOTICE_PREFIX,
    DELETE_NAVIGATION_FAILED_NOTICE_ID, DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX,
    DELETE_OUTCOME_UNKNOWN_NOTICE_TEXT, delete_dialog_text, delete_failed_notice,
    delete_navigation_failed_notice,
};

const REDACTED_DEBUG: &str = "[redacted]";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ThreadDeleteKey {
    pub environment_id: String,
    pub thread_id: String,
}

impl ThreadDeleteKey {
    pub fn new(environment_id: impl Into<String>, thread_id: impl Into<String>) -> Self {
        Self {
            environment_id: environment_id.into(),
            thread_id: thread_id.into(),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct PendingDeleteConfirm {
    pub thread_id: String,
    pub environment_id: String,
    pub project_id: String,
    title: String,
}

impl PendingDeleteConfirm {
    pub fn key(&self) -> ThreadDeleteKey {
        ThreadDeleteKey::new(self.environment_id.clone(), self.thread_id.clone())
    }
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
    key: ThreadDeleteKey,
    project_id: String,
    after_unknown: bool,
    gone_during_call: bool,
    route_handled: bool,
    cleared_saved_text: bool,
}

/// Outcome of a delete thread command returned by the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteCommandOutcome {
    Accepted(i64),
    Refused {
        reason: String,
        unknown_thread: bool,
    },
    OutcomeUnknown,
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
    ShowWarning {
        id: String,
        text: String,
    },
    DismissNotice {
        id: String,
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
            Self::ShowWarning { id, text } => formatter
                .debug_struct("DeleteEffect::ShowWarning")
                .field("id", id)
                .field("text", text)
                .finish(),
            Self::DismissNotice { id } => formatter
                .debug_struct("DeleteEffect::DismissNotice")
                .field("id", id)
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
    in_flight: BTreeMap<ThreadDeleteKey, InFlightDelete>,
    unknown_own_deletes: BTreeMap<ThreadDeleteKey, String>,
    unknown_notices: BTreeSet<ThreadDeleteKey>,
    cleared_threads: BTreeSet<ThreadDeleteKey>,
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

    pub fn is_own_delete(&self, environment_id: &str, thread_id: &str) -> bool {
        let key = ThreadDeleteKey::new(environment_id, thread_id);
        self.in_flight.contains_key(&key) || self.unknown_own_deletes.contains_key(&key)
    }

    pub fn has_unknown_delete(&self, environment_id: &str, thread_id: &str) -> bool {
        self.unknown_own_deletes
            .contains_key(&ThreadDeleteKey::new(environment_id, thread_id))
    }

    pub fn in_flight_count(&self) -> usize {
        self.in_flight.len()
    }

    pub fn key_for_command(&self, command_id: &str) -> Option<ThreadDeleteKey> {
        self.in_flight
            .iter()
            .find(|(_, entry)| entry.command_id == command_id)
            .map(|(key, _)| key.clone())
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
        let key = ThreadDeleteKey::new(environment_id.into(), thread_id.into());
        if self.in_flight.contains_key(&key) {
            return (self, Vec::new());
        }
        if !connected {
            return (self, vec![disconnected_delete_error()]);
        }
        let project_id = project_id.into();
        let title = title.into();
        if confirm_before_delete {
            let text = delete_dialog_text(&title);
            self.confirming = Some(PendingDeleteConfirm {
                thread_id: key.thread_id,
                environment_id: key.environment_id,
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
        self.begin_delete(key, project_id, new_command_id)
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
        let key = pending.key();
        if !can_operate || self.in_flight.contains_key(&key) {
            return (self, effects);
        }
        if !connected {
            effects.push(disconnected_delete_error());
            return (self, effects);
        }
        let (next, mut started) = self.begin_delete(key, pending.project_id, new_command_id);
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

    /// Reset dialog, in-flight, unknown and cleared tracking on a new environment identity (14 B161).
    pub fn on_environment_changed(mut self) -> (Self, Vec<DeleteEffect>) {
        self.in_flight.clear();
        self.unknown_own_deletes.clear();
        self.cleared_threads.clear();
        let mut effects: Vec<DeleteEffect> = std::mem::take(&mut self.unknown_notices)
            .into_iter()
            .map(|key| DeleteEffect::DismissNotice {
                id: unknown_delete_notice_id(&key.thread_id),
            })
            .collect();
        if self.confirming.take().is_some() {
            effects.push(DeleteEffect::CloseDialog);
        }
        (self, effects)
    }

    /// Handle a completed delete command reply (spec 09 B26 to B28, E8, E10, E11, K1).
    pub fn on_command_finished(
        self,
        command_id: &str,
        outcome: DeleteCommandOutcome,
        current_route: &Route,
        catalog: &CatalogData,
    ) -> (Self, Vec<DeleteEffect>) {
        let Some(key) = self.key_for_command(command_id) else {
            return (self, Vec::new());
        };
        match outcome {
            DeleteCommandOutcome::Accepted(_cursor) => {
                self.handle_delete_accepted(&key, current_route, catalog)
            }
            DeleteCommandOutcome::OutcomeUnknown => self.handle_delete_outcome_unknown(&key),
            DeleteCommandOutcome::Refused {
                reason,
                unknown_thread,
            } => self.handle_delete_refused(&key, reason, unknown_thread, current_route, catalog),
        }
    }

    /// Observe explicit thread deletions from `thread_removed` catalog changes (14 B166, J3, K1e).
    pub fn on_threads_deleted(
        mut self,
        thread_ids: &[String],
        environment_id: &str,
        current_route: &Route,
        catalog: &CatalogData,
    ) -> (Self, Vec<DeleteEffect>) {
        let mut effects = Vec::new();
        for thread_id in thread_ids {
            let key = ThreadDeleteKey::new(environment_id, thread_id);
            self.close_confirming_for_key(&key, &mut effects);
            self.settle_known_delete(&key, current_route, catalog, &mut effects);
            self.dismiss_unknown_notice_if_shown(&key, &mut effects);
            self.emit_clear_saved_text_once(&key, &mut effects);
        }
        (self, effects)
    }

    /// Observe a catalog update. A missing row in a live catalog is not a known delete (Q5).
    /// Retired or archived rows close the confirm dialog while keeping their saved texts.
    /// Live catalogs that still contain a thread decide nothing for in-flight or unknown deletes (K1e).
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
        self.close_confirming_if_inactive(catalog, environment_id, &mut effects);
        let live_keys: BTreeSet<ThreadDeleteKey> = catalog
            .threads
            .iter()
            .map(|row| ThreadDeleteKey::new(environment_id, row.thread_id.clone()))
            .collect();
        self.settle_missing_on_live_catalog(
            catalog,
            current_route,
            environment_id,
            &live_keys,
            &mut effects,
        );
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
        let key = ThreadDeleteKey::new(environment_id, thread_id);
        let mut effects = Vec::new();
        self.close_confirming_for_key(&key, &mut effects);
        self.settle_known_delete(&key, current_route, catalog, &mut effects);
        self.dismiss_unknown_notice_if_shown(&key, &mut effects);
        self.emit_clear_saved_text_once(&key, &mut effects);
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

    fn close_confirming_for_key(&mut self, key: &ThreadDeleteKey, effects: &mut Vec<DeleteEffect>) {
        if self
            .confirming
            .as_ref()
            .is_some_and(|pending| pending.key() == *key)
        {
            self.confirming = None;
            effects.push(DeleteEffect::CloseDialog);
        }
    }

    fn close_confirming_if_inactive(
        &mut self,
        catalog: &CatalogData,
        environment_id: &str,
        effects: &mut Vec<DeleteEffect>,
    ) {
        let inactive = self.confirming.as_ref().is_some_and(|pending| {
            pending.environment_id == environment_id
                && !catalog
                    .thread(&pending.thread_id)
                    .is_some_and(|row| !row.retired)
        });
        if inactive {
            self.confirming = None;
            effects.push(DeleteEffect::CloseDialog);
        }
    }

    fn settle_known_delete(
        &mut self,
        key: &ThreadDeleteKey,
        current_route: &Route,
        catalog: &CatalogData,
        effects: &mut Vec<DeleteEffect>,
    ) {
        if let Some(entry) = self.in_flight.get_mut(key) {
            entry.gone_during_call = true;
            entry.cleared_saved_text = true;
            if !entry.route_handled && route_matches_thread(current_route, &entry.key) {
                entry.route_handled = true;
                effects.push(DeleteEffect::ReplaceRoute(next_route_after_delete(
                    &entry.key.thread_id,
                    &entry.key.environment_id,
                    &entry.project_id,
                    catalog,
                )));
            }
            return;
        }
        if let Some(project_id) = self.unknown_own_deletes.remove(key)
            && route_matches_thread(current_route, key)
        {
            effects.push(DeleteEffect::ReplaceRoute(next_route_after_delete(
                &key.thread_id,
                &key.environment_id,
                &project_id,
                catalog,
            )));
        }
    }

    fn dismiss_unknown_notice_if_shown(
        &mut self,
        key: &ThreadDeleteKey,
        effects: &mut Vec<DeleteEffect>,
    ) {
        if self.unknown_notices.remove(key) {
            effects.push(DeleteEffect::DismissNotice {
                id: unknown_delete_notice_id(&key.thread_id),
            });
        }
    }

    fn emit_clear_saved_text_once(
        &mut self,
        key: &ThreadDeleteKey,
        effects: &mut Vec<DeleteEffect>,
    ) {
        if self.cleared_threads.insert(key.clone()) {
            effects.push(DeleteEffect::ClearSavedText {
                environment_id: key.environment_id.clone(),
                thread_id: key.thread_id.clone(),
            });
        }
    }

    fn begin_delete<F>(
        mut self,
        key: ThreadDeleteKey,
        project_id: String,
        new_command_id: F,
    ) -> (Self, Vec<DeleteEffect>)
    where
        F: FnOnce() -> Result<String, String>,
    {
        match new_command_id() {
            Ok(command_id) => {
                let after_unknown = self.unknown_own_deletes.remove(&key).is_some();
                let mut effects = Vec::new();
                self.dismiss_unknown_notice_if_shown(&key, &mut effects);
                let thread_id = key.thread_id.clone();
                self.in_flight.insert(
                    key.clone(),
                    InFlightDelete {
                        command_id: command_id.clone(),
                        key,
                        project_id,
                        after_unknown,
                        gone_during_call: false,
                        route_handled: false,
                        cleared_saved_text: false,
                    },
                );
                effects.push(DeleteEffect::SendDelete {
                    command_id,
                    thread_id,
                });
                (self, effects)
            }
            Err(reason) => (
                self,
                vec![DeleteEffect::ShowError {
                    id: format!("{DELETE_FAILED_NOTICE_PREFIX}{}", key.thread_id),
                    text: delete_failed_notice(&reason),
                    reason,
                }],
            ),
        }
    }

    fn handle_delete_accepted(
        mut self,
        key: &ThreadDeleteKey,
        current_route: &Route,
        catalog: &CatalogData,
    ) -> (Self, Vec<DeleteEffect>) {
        let Some(entry) = self.in_flight.remove(key) else {
            return (self, Vec::new());
        };
        self.unknown_own_deletes.remove(key);
        let mut effects = Vec::new();
        self.dismiss_unknown_notice_if_shown(key, &mut effects);
        if !entry.cleared_saved_text {
            self.emit_clear_saved_text_once(key, &mut effects);
        }
        if !entry.route_handled && route_matches_thread(current_route, &entry.key) {
            effects.push(DeleteEffect::ReplaceRoute(next_route_after_delete(
                &entry.key.thread_id,
                &entry.key.environment_id,
                &entry.project_id,
                catalog,
            )));
        }
        (self, effects)
    }

    fn handle_delete_outcome_unknown(mut self, key: &ThreadDeleteKey) -> (Self, Vec<DeleteEffect>) {
        let Some(entry) = self.in_flight.remove(key) else {
            return (self, Vec::new());
        };
        if entry.gone_during_call {
            return (self, Vec::new());
        }
        self.unknown_own_deletes
            .insert(entry.key.clone(), entry.project_id);
        self.unknown_notices.insert(entry.key.clone());
        (
            self,
            vec![DeleteEffect::ShowWarning {
                id: unknown_delete_notice_id(&entry.key.thread_id),
                text: DELETE_OUTCOME_UNKNOWN_NOTICE_TEXT.to_string(),
            }],
        )
    }

    fn handle_delete_refused(
        mut self,
        key: &ThreadDeleteKey,
        reason: String,
        unknown_thread: bool,
        current_route: &Route,
        catalog: &CatalogData,
    ) -> (Self, Vec<DeleteEffect>) {
        if unknown_thread
            && self
                .in_flight
                .get(key)
                .is_some_and(|entry| entry.after_unknown)
        {
            return self.handle_delete_accepted(key, current_route, catalog);
        }
        let Some(entry) = self.in_flight.remove(key) else {
            return (self, Vec::new());
        };
        self.unknown_own_deletes.remove(key);
        if entry.gone_during_call {
            return (self, Vec::new());
        }
        (
            self,
            vec![DeleteEffect::ShowError {
                id: format!("{DELETE_FAILED_NOTICE_PREFIX}{}", key.thread_id),
                text: delete_failed_notice(&reason),
                reason,
            }],
        )
    }

    fn settle_missing_on_live_catalog(
        &mut self,
        catalog: &CatalogData,
        current_route: &Route,
        environment_id: &str,
        live_keys: &BTreeSet<ThreadDeleteKey>,
        effects: &mut Vec<DeleteEffect>,
    ) {
        let missing_in_flight: Vec<ThreadDeleteKey> = self
            .in_flight
            .keys()
            .filter(|key| key.environment_id == environment_id && !live_keys.contains(*key))
            .cloned()
            .collect();
        for key in missing_in_flight {
            if let Some(entry) = self.in_flight.get_mut(&key)
                && !entry.route_handled
                && route_matches_thread(current_route, &entry.key)
            {
                entry.route_handled = true;
                effects.push(DeleteEffect::ReplaceRoute(next_route_after_delete(
                    &entry.key.thread_id,
                    &entry.key.environment_id,
                    &entry.project_id,
                    catalog,
                )));
            }
        }
        let missing_unknown: Vec<ThreadDeleteKey> = self
            .unknown_own_deletes
            .keys()
            .filter(|key| key.environment_id == environment_id && !live_keys.contains(*key))
            .cloned()
            .collect();
        for key in missing_unknown {
            if let Some(project_id) = self.unknown_own_deletes.remove(&key)
                && route_matches_thread(current_route, &key)
            {
                effects.push(DeleteEffect::ReplaceRoute(next_route_after_delete(
                    &key.thread_id,
                    &key.environment_id,
                    &project_id,
                    catalog,
                )));
            }
        }
    }
}

fn unknown_delete_notice_id(thread_id: &str) -> String {
    format!("{DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX}{thread_id}")
}

fn route_matches_thread(route: &Route, key: &ThreadDeleteKey) -> bool {
    matches!(
        route,
        Route::Thread {
            environment_id,
            thread_id,
        } if environment_id == &key.environment_id && thread_id == &key.thread_id
    )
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
