//! Pure composer rules of spec 10, 11 B75, 08 B26 to B28 and 15 B20 to B25.

use std::collections::BTreeSet;

use raktar_client::{CatalogPhase, MessageDelivery, ThreadPhase};
use serde_json::Value;

use crate::catalog_data::CatalogData;
use crate::environment_data::EnvironmentViewData;
use crate::local_state::ThreadTextKey;
use crate::preferences::SendShortcut;
use crate::saved_text::LiveDataFacts;
use crate::shortcuts::Platform;
use crate::thread_data::ThreadData;

pub const TEXT_LIMIT_UTF16: usize = 120_000;
const RUNS_FIELD: &str = "runs";
const ITEMS_FIELD: &str = "items";
const STATUS_FIELD: &str = "status";
const ITEM_ID_FIELD: &str = "item_id";
const QUEUED_MESSAGE_FIELD: &str = "queued_message";
const MESSAGE_ID_FIELD: &str = "message_id";
const PROVIDER_ID_FIELD: &str = "provider_id";
const PROVIDER_STATUS_FIELD: &str = "status";
const PROVIDER_READY: &str = "ready";
const PROVIDER_WARNING: &str = "warning";
const PROVIDER_ERROR: &str = "error";
const PROVIDER_DISABLED: &str = "disabled";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextCheck {
    #[default]
    Empty,
    TooLong {
        excess: usize,
    },
    Ok,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyModifiers {
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
    pub platform: bool,
    pub function: bool,
}

impl KeyModifiers {
    pub fn any(self) -> bool {
        self.shift || self.alt || self.control || self.platform || self.function
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposerKeyAction {
    Send,
    LineBreak,
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollAction {
    PageUp,
    PageDown,
    Home,
    End,
    Leave,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusPlace {
    Composer,
    OtherTextField,
    Control,
    Free,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnfocusedDecision {
    TypeText,
    Paste,
    Leave,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivationFocus {
    Composer,
    Free,
    OtherTextField,
    Control,
    SidebarRowFromKey,
    TimelineSelection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendBlocker {
    Blank,
    TooLong { excess: usize },
    NoConnection,
    NoProvider,
}

/// Trim the ECMAScript white space and line terminator set at both ends.
pub fn trim_white_space(text: &str) -> &str {
    text.trim_matches(|character| {
        matches!(
            character,
            '\u{0009}'
                | '\u{000A}'
                | '\u{000B}'
                | '\u{000C}'
                | '\u{000D}'
                | '\u{0020}'
                | '\u{00A0}'
                | '\u{1680}'
                | '\u{2000}'
                ..='\u{200A}'
                    | '\u{2028}'
                    | '\u{2029}'
                    | '\u{202F}'
                    | '\u{205F}'
                    | '\u{3000}'
                    | '\u{FEFF}'
        )
    })
}

/// Check the trimmed text against the message limit of spec 10 B24.
pub fn text_check(text: &str) -> TextCheck {
    let trimmed = trim_white_space(text);
    if trimmed.is_empty() {
        return TextCheck::Empty;
    }
    let units = trimmed.encode_utf16().count();
    if units > TEXT_LIMIT_UTF16 {
        TextCheck::TooLong {
            excess: units.saturating_sub(TEXT_LIMIT_UTF16),
        }
    } else {
        TextCheck::Ok
    }
}

pub fn trimmed_send_text(text: &str) -> String {
    trim_white_space(text).to_string()
}

/// Primary modifier state for the platform of spec 08 B34.
pub fn primary_down(modifiers: KeyModifiers, platform: Platform) -> bool {
    match platform {
        Platform::MacOs => modifiers.platform,
        Platform::Other => modifiers.control,
    }
}

fn extra_modifier_down(modifiers: KeyModifiers, platform: Platform) -> bool {
    let other_primary = match platform {
        Platform::MacOs => modifiers.control,
        Platform::Other => modifiers.platform,
    };
    other_primary || modifiers.function
}

/// Send shortcut, line break and composition rule of spec 08 B26 to B28 and 15 B20 to B25.
pub fn send_key_action(
    key: &str,
    modifiers: KeyModifiers,
    repeat: bool,
    composition_open: bool,
    setting: SendShortcut,
    line_count: usize,
    platform: Platform,
) -> ComposerKeyAction {
    if key != "enter" || repeat || composition_open || extra_modifier_down(modifiers, platform) {
        return ComposerKeyAction::Nothing;
    }
    if modifiers.shift || modifiers.alt {
        return ComposerKeyAction::LineBreak;
    }
    let primary = primary_down(modifiers, platform);
    match setting {
        SendShortcut::Enter => {
            if primary {
                ComposerKeyAction::Nothing
            } else {
                ComposerKeyAction::Send
            }
        }
        SendShortcut::PrimaryModifierEnterMultiline => {
            if primary || line_count <= 1 {
                ComposerKeyAction::Send
            } else {
                ComposerKeyAction::LineBreak
            }
        }
        SendShortcut::PrimaryModifierEnterAlways => {
            if primary {
                ComposerKeyAction::Send
            } else {
                ComposerKeyAction::LineBreak
            }
        }
    }
}

/// Scroll key rule of spec 11 B75 while the composer has focus.
pub fn timeline_scroll_action(
    key: &str,
    modifiers: KeyModifiers,
    composition_open: bool,
    composer_empty: bool,
    can_scroll_up: bool,
    can_scroll_down: bool,
) -> ScrollAction {
    if modifiers.any() || composition_open {
        return ScrollAction::Leave;
    }
    match key {
        "pageup" if !can_scroll_up => ScrollAction::PageUp,
        "pagedown" if !can_scroll_down => ScrollAction::PageDown,
        "home" if composer_empty => ScrollAction::Home,
        "end" if composer_empty => ScrollAction::End,
        _ => ScrollAction::Leave,
    }
}

/// Decision for typed text and paste while no control has focus. Spec 10 B89.
pub fn unfocused_key_decision(
    key: &str,
    modifiers: KeyModifiers,
    has_key_char: bool,
    platform: Platform,
    focus: FocusPlace,
    open_parts: usize,
) -> UnfocusedDecision {
    if open_parts > 0 || focus != FocusPlace::Free {
        return UnfocusedDecision::Leave;
    }
    let primary = primary_down(modifiers, platform);
    let other_control = platform == Platform::MacOs && modifiers.control;
    if key.eq_ignore_ascii_case("v")
        && primary
        && !modifiers.alt
        && !modifiers.shift
        && !other_control
    {
        return UnfocusedDecision::Paste;
    }
    if !has_key_char {
        return UnfocusedDecision::Leave;
    }
    let blocked = primary || modifiers.control || modifiers.alt || modifiers.function;
    let platform_key = platform == Platform::Other && modifiers.platform;
    if blocked || platform_key {
        UnfocusedDecision::Leave
    } else {
        UnfocusedDecision::TypeText
    }
}

/// Focus target when the window becomes active again. Spec 10 B90.
pub fn activation_focus_target(
    route_has_composer: bool,
    focus: ActivationFocus,
    open_parts: usize,
) -> bool {
    if !route_has_composer || open_parts > 0 {
        return false;
    }
    matches!(
        focus,
        ActivationFocus::Free | ActivationFocus::Control | ActivationFocus::Composer
    )
}

/// True when the thread projection holds an in-flight run of spec 04 B75.
pub fn thread_has_in_flight_run(projection: Option<&Value>) -> bool {
    let Some(projection) = projection else {
        return false;
    };
    projection
        .get(RUNS_FIELD)
        .and_then(Value::as_array)
        .is_some_and(|runs| {
            runs.iter().any(|run| {
                matches!(
                    run.get(STATUS_FIELD).and_then(Value::as_str),
                    Some("preparing" | "starting" | "running")
                )
            })
        })
}

pub fn delivery_for_projection(projection: Option<&Value>) -> MessageDelivery {
    if thread_has_in_flight_run(projection) {
        MessageDelivery::Steer
    } else {
        MessageDelivery::Automatic
    }
}

/// Send blocker of one started thread. Spec 10 B20, B24, B84 and 14 B9.
pub fn thread_send_blocker(
    text: &str,
    connection_connected: bool,
    provider_available: bool,
) -> Option<SendBlocker> {
    send_blocker_from_check(text_check(text), connection_connected, provider_available)
}

pub fn send_blocker_from_check(
    check: TextCheck,
    connection_connected: bool,
    provider_available: bool,
) -> Option<SendBlocker> {
    match check {
        TextCheck::Empty => Some(SendBlocker::Blank),
        TextCheck::TooLong { excess } => Some(SendBlocker::TooLong { excess }),
        TextCheck::Ok => {
            if !connection_connected {
                Some(SendBlocker::NoConnection)
            } else if !provider_available {
                Some(SendBlocker::NoProvider)
            } else {
                None
            }
        }
    }
}

/// Provider availability of spec 10 B10, B20 and B84 from the environment data.
pub fn provider_available(
    environment: &EnvironmentViewData,
    in_started_thread: bool,
    draft_has_model_choice: bool,
) -> bool {
    let Some(parts) = environment.parts() else {
        return true;
    };
    let records = provider_statuses(&parts.provider_records);
    let settings = &parts.local_agent_settings;
    if records.is_empty() && settings.is_empty() {
        return true;
    }
    if records.is_empty() {
        return settings.iter().any(|setting| setting.enabled);
    }
    let enabled_ids = enabled_provider_ids(settings, &records);
    if enabled_ids.is_empty() {
        return false;
    }
    records.iter().any(|(provider_id, status)| {
        if !enabled_ids.iter().any(|id| id == provider_id) {
            return false;
        }
        match status.as_str() {
            PROVIDER_READY | PROVIDER_WARNING => true,
            PROVIDER_ERROR => in_started_thread || draft_has_model_choice,
            PROVIDER_DISABLED => false,
            _ => true,
        }
    })
}

fn provider_statuses(value: &Value) -> Vec<(String, String)> {
    let Some(records) = value.as_array() else {
        return Vec::new();
    };
    records
        .iter()
        .filter_map(|record| {
            let provider_id = record.get(PROVIDER_ID_FIELD).and_then(Value::as_str)?;
            let status = record
                .get(PROVIDER_STATUS_FIELD)
                .and_then(Value::as_str)
                .unwrap_or_default();
            Some((provider_id.to_string(), status.to_string()))
        })
        .collect()
}

fn enabled_provider_ids(
    settings: &[crate::environment_parts::LocalAgentSettings],
    records: &[(String, String)],
) -> Vec<String> {
    if settings.is_empty() {
        return records
            .iter()
            .filter(|(_, status)| status != PROVIDER_DISABLED)
            .map(|(provider_id, _)| provider_id.clone())
            .collect();
    }
    settings
        .iter()
        .filter(|setting| setting.enabled)
        .map(|setting| setting.provider_id.clone())
        .collect()
}

/// Build live data facts of saved text recovery from the loaded data. Spec 14 B168.
pub fn live_data_facts(
    environment_id: &str,
    catalog: &CatalogData,
    loaded_thread: Option<&ThreadData>,
) -> LiveDataFacts {
    let live = catalog.phase == CatalogPhase::Live;
    let mut facts = if live {
        LiveDataFacts::live(environment_id)
    } else {
        LiveDataFacts::not_live(environment_id)
    };
    let held: BTreeSet<String> = catalog
        .threads
        .iter()
        .map(|row| row.thread_id.clone())
        .collect();
    facts = facts.with_held_threads(held);
    if let Some(thread) = loaded_thread {
        if live && thread.absent {
            facts = facts.with_unknown_threads([thread.thread_id.clone()]);
        }
        if thread.phase == ThreadPhase::Deleted {
            facts = facts.with_deleted_threads([thread.thread_id.clone()]);
        }
        if thread.has_projection
            && let Some(projection) = thread.content()
        {
            facts = facts
                .with_thread_messages(thread.thread_id.clone(), projection_message_ids(projection));
        }
    }
    facts
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryLoadedThread {
    pub thread_id: String,
    pub absent: bool,
    pub deleted: bool,
    pub has_projection: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryFactsKey {
    pub environment_id: String,
    pub live: bool,
    pub held_threads: Vec<String>,
    pub loaded_thread: Option<RecoveryLoadedThread>,
}

/// The facts that can change saved text recovery for an environment.
pub fn recovery_facts_key(
    environment_id: &str,
    catalog: &CatalogData,
    loaded: Option<&ThreadData>,
) -> RecoveryFactsKey {
    let live = catalog.phase == CatalogPhase::Live;
    let held: BTreeSet<String> = catalog
        .threads
        .iter()
        .map(|row| row.thread_id.clone())
        .collect();
    let loaded_thread = loaded.map(|thread| RecoveryLoadedThread {
        thread_id: thread.thread_id.clone(),
        absent: thread.absent,
        deleted: thread.phase == ThreadPhase::Deleted,
        has_projection: thread.has_projection,
    });
    RecoveryFactsKey {
        environment_id: environment_id.to_string(),
        live,
        held_threads: held.into_iter().collect(),
        loaded_thread,
    }
}

/// Message ids held by a thread projection, including queued messages.
pub fn projection_message_ids(projection: &Value) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    if let Some(items) = projection.get(ITEMS_FIELD).and_then(Value::as_array) {
        for item in items {
            if let Some(item_id) = item.get(ITEM_ID_FIELD).and_then(Value::as_str) {
                ids.insert(item_id.to_string());
            }
        }
    }
    if let Some(runs) = projection.get(RUNS_FIELD).and_then(Value::as_array) {
        for run in runs {
            if let Some(message_id) = run
                .get(QUEUED_MESSAGE_FIELD)
                .and_then(|queued| queued.get(MESSAGE_ID_FIELD))
                .and_then(Value::as_str)
            {
                ids.insert(message_id.to_string());
            }
        }
    }
    ids
}

pub fn projection_has_message(projection: Option<&Value>, message_id: &str) -> bool {
    projection.is_some_and(|value| projection_message_ids(value).contains(message_id))
}

/// The key of one started thread in the saved text store.
pub fn thread_text_key(environment_id: &str, thread_id: &str) -> ThreadTextKey {
    ThreadTextKey::new(environment_id, thread_id)
}

/// Read the unsent text of a started thread from local state.
pub fn saved_unsent_text(
    entries: &crate::local_state::SavedThreadTexts,
    key: &ThreadTextKey,
) -> Option<String> {
    entries.unsent_text(key).map(str::to_string)
}

#[cfg(test)]
#[path = "composer_model_tests.rs"]
mod tests;
