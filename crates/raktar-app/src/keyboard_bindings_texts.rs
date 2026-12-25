//! Texts and refusal words of the keyboard bindings page of spec 15 B31 to B38 and E3 to E22.

use raktar_client::{ClientError, ClientErrorKind};
use raktar_wire::{ErrorReason, ErrorTag};

use crate::environment_bindings::{
    CLOSE_PANEL_TAB_ACTION, NEW_THREAD_ACTION, NEW_THREAD_DEFAULT_CONDITION,
    SIDEBAR_SHOW_HIDE_ACTION, STOP_WORK_ACTION, STOP_WORK_DEFAULT_CONDITION,
    WORK_PANEL_SHOW_HIDE_ACTION, parse_chord,
};
use crate::settings_search_model::SettingEntry;
use crate::shortcuts::{Platform, shortcut_label};

pub const ROW_NEW_THREAD_ID: &str = "settings-row-keyboard-new-thread";
pub const PAGE_DESCRIPTION: &str =
    "Edit shortcuts for creating a new thread. Other shortcuts wait for a later release.";
pub const SECTION_NEW_THREAD: &str = "New thread";
pub const SEARCH_ENTRIES: &[SettingEntry] = &[SettingEntry {
    row_id: ROW_NEW_THREAD_ID,
    name: SECTION_NEW_THREAD,
    description: PAGE_DESCRIPTION,
}];
pub const RECORD_PROMPT: &str = "Press keys... Escape cancels.";
pub const EMPTY_CHORD_TEXT: &str = "No shortcut";
pub const RECORD_HINT: &str = "Select to record a shortcut";
pub const CLEAR_LABEL: &str = "Clear";
pub const CLEAR_ARIA_LABEL: &str = "Clear shortcut";
pub const SAVE_LABEL: &str = "Save";
pub const SAVE_BUSY_LABEL: &str = "Saving";
pub const RESET_LABEL: &str = "Reset";
pub const RESET_BUSY_LABEL: &str = "Resetting";
pub const EMPTY_ROWS_NOTE: &str = "No bindings for New thread are active.";
pub const READ_ONLY_NOTE: &str = "This connection cannot change keyboard bindings.";
pub const SAVE_IN_FLIGHT_NOTE: &str =
    "Saving a keyboard binding. Controls stay off until the server answers.";
pub const RESET_IN_FLIGHT_NOTE: &str =
    "Resetting a keyboard binding. Controls stay off until the server answers.";
pub const SAVE_UNKNOWN_NOTICE: &str = "The connection ended before the server answered the shortcut save. Check the binding after reconnecting.";
pub const RESET_UNKNOWN_NOTICE: &str = "The connection ended before the server answered the shortcut reset. Check the binding after reconnecting.";
pub const SAVE_REFUSED_NOTICE_ID: &str = "keyboard-bindings-save-refused";
pub const SAVE_UNKNOWN_NOTICE_ID: &str = "keyboard-bindings-save-unknown";
pub const ID_FAILED_NOTICE_ID: &str = "keyboard-bindings-id-failed";
pub const UNREADABLE_BINDING_NOTICE_ID: &str = "keyboard-bindings-unreadable-rule";
pub const GENERIC_BINDING_REFUSAL: &str = "the request was not accepted";

const REASON_BINDING_LIST_FULL: &str = "binding-list-full";

const ACTION_LABEL_NEW_THREAD: &str = SECTION_NEW_THREAD;
const ACTION_LABEL_SIDEBAR: &str = "Show and hide sidebar";
const ACTION_LABEL_WORK_PANEL: &str = "Show and hide work panel";
const ACTION_LABEL_CLOSE_PANEL_TAB: &str = "Close active panel tab";
const ACTION_LABEL_STOP: &str = "Stop";
const ACTION_LABEL_UNKNOWN: &str = "Unknown action";

const CONDITION_LABEL_ALWAYS: &str = "Always";
const CONDITION_LABEL_TERMINAL_NOT_FOCUSED: &str = "When no terminal has focus";
const CONDITION_LABEL_STOP_WORK: &str = "When focus is outside a terminal, the work panel and text";

const REFUSAL_LIST_FULL: &str = "the saved binding list is full";
const REFUSAL_INVALID: &str = "the keyboard binding is not valid";
const REFUSAL_CONFLICT: &str = "the server refused the keyboard binding change";
const REFUSAL_UNAUTHENTICATED: &str = "the session is not signed in";
const REFUSAL_UNAVAILABLE: &str = "the server is not available";
const REFUSAL_INTERNAL_ERROR: &str = "the server had an error";
const REFUSAL_PAYLOAD_TOO_LARGE: &str = "the request is too long";
const REFUSAL_VERSION_UNSUPPORTED: &str = "the app and the server versions do not fit";
const REFUSAL_TRANSPORT: &str = "the connection was lost";
const REFUSAL_RUNTIME: &str = "the connection client is not running";
const REFUSAL_PROTOCOL: &str = "the server reply could not be read";

/// Map one binding action identifier to its readable name.
pub fn action_label(action: &str) -> &'static str {
    match action {
        NEW_THREAD_ACTION => ACTION_LABEL_NEW_THREAD,
        SIDEBAR_SHOW_HIDE_ACTION => ACTION_LABEL_SIDEBAR,
        WORK_PANEL_SHOW_HIDE_ACTION => ACTION_LABEL_WORK_PANEL,
        CLOSE_PANEL_TAB_ACTION => ACTION_LABEL_CLOSE_PANEL_TAB,
        STOP_WORK_ACTION => ACTION_LABEL_STOP,
        _ => ACTION_LABEL_UNKNOWN,
    }
}

/// Map one optional binding condition to its readable label.
pub fn condition_label(condition: Option<&str>) -> String {
    match condition {
        None => CONDITION_LABEL_ALWAYS.to_string(),
        Some(NEW_THREAD_DEFAULT_CONDITION) => CONDITION_LABEL_TERMINAL_NOT_FOCUSED.to_string(),
        Some(STOP_WORK_DEFAULT_CONDITION) => CONDITION_LABEL_STOP_WORK.to_string(),
        Some(other) => other.to_string(),
    }
}

/// Note shown when the selected environment is not connected.
pub fn not_connected_note(environment_name: &str) -> String {
    format!("{environment_name} is not connected. Reconnect it to change keyboard bindings.")
}

/// Warning shown when a draft chord conflicts with another active binding.
pub fn conflict_warning(action_name: &str, chord_label: &str) -> String {
    format!("Conflicts with {action_name} ({chord_label}). You can still save.")
}

/// Notice text when a binding save or reset connection ends before a reply.
pub fn unknown_outcome_notice(is_reset: bool) -> &'static str {
    if is_reset {
        RESET_UNKNOWN_NOTICE
    } else {
        SAVE_UNKNOWN_NOTICE
    }
}

/// Notice text when a binding save request is refused or fails.
pub fn save_refusal_notice(words: &str) -> String {
    format!("The keyboard binding was not saved: {words}")
}

/// Notice text when a binding reset request is refused or fails.
pub fn reset_refusal_notice(words: &str) -> String {
    format!("The keyboard binding was not reset: {words}")
}

/// Notice text when a request identifier cannot be built.
pub fn id_failure_notice(message: &str) -> String {
    format!("The action could not start: {message}")
}

/// Notice text when the server reports an unreadable keyboard binding rule.
pub fn unreadable_rule_notice(message: &str) -> String {
    format!("An unreadable keyboard binding was ignored: {message}")
}

/// Translate one client error into plain words for a keyboard binding request.
pub fn binding_refusal_words(error: &ClientError) -> String {
    if let Some(refusal) = error.refusal() {
        if refusal.tag == ErrorTag::ScopeDenied {
            return READ_ONLY_NOTE.to_string();
        }
        if let Some(reason) = refusal.reason.as_ref()
            && let Some(words) = binding_reason_words(reason)
        {
            return words.to_string();
        }
        return binding_tag_words(refusal.tag)
            .unwrap_or(GENERIC_BINDING_REFUSAL)
            .to_string();
    }
    binding_kind_words(error.kind())
        .unwrap_or(GENERIC_BINDING_REFUSAL)
        .to_string()
}

/// Format one chord text for display on the given platform.
pub fn chord_display_label(chord_text: &str, platform: Platform) -> String {
    let trimmed = chord_text.trim();
    if trimmed.is_empty() {
        return EMPTY_CHORD_TEXT.to_string();
    }
    match parse_chord(trimmed) {
        Some(chord) => shortcut_label(&chord, platform),
        None => trimmed.to_string(),
    }
}

fn binding_reason_words(reason: &ErrorReason) -> Option<&'static str> {
    match reason {
        ErrorReason::InvalidRequest => Some(REFUSAL_INVALID),
        ErrorReason::Other(text) if text == REASON_BINDING_LIST_FULL => Some(REFUSAL_LIST_FULL),
        _ => None,
    }
}

fn binding_tag_words(tag: ErrorTag) -> Option<&'static str> {
    match tag {
        ErrorTag::ScopeDenied => Some(READ_ONLY_NOTE),
        ErrorTag::InvalidRequest => Some(REFUSAL_INVALID),
        ErrorTag::Conflict => Some(REFUSAL_CONFLICT),
        ErrorTag::Unauthenticated => Some(REFUSAL_UNAUTHENTICATED),
        ErrorTag::Unavailable => Some(REFUSAL_UNAVAILABLE),
        ErrorTag::InternalError => Some(REFUSAL_INTERNAL_ERROR),
        ErrorTag::PayloadTooLarge => Some(REFUSAL_PAYLOAD_TOO_LARGE),
        ErrorTag::VersionUnsupported => Some(REFUSAL_VERSION_UNSUPPORTED),
        ErrorTag::NotFound => None,
    }
}

fn binding_kind_words(kind: &ClientErrorKind) -> Option<&'static str> {
    match kind {
        ClientErrorKind::Transport => Some(REFUSAL_TRANSPORT),
        ClientErrorKind::Runtime => Some(REFUSAL_RUNTIME),
        ClientErrorKind::Protocol => Some(REFUSAL_PROTOCOL),
        ClientErrorKind::Input => Some(REFUSAL_INVALID),
        ClientErrorKind::Server(_) => None,
    }
}

pub fn binding_row_id(index: usize) -> String {
    format!("keyboard-binding-row-{index}")
}

pub fn binding_record_id(index: usize) -> String {
    format!("keyboard-binding-record-{index}")
}

pub fn binding_clear_id(index: usize) -> String {
    format!("keyboard-binding-clear-{index}")
}

pub fn binding_save_id(index: usize) -> String {
    format!("keyboard-binding-save-{index}")
}

pub fn binding_reset_id(index: usize) -> String {
    format!("keyboard-binding-reset-{index}")
}

pub fn binding_conflict_id(index: usize) -> String {
    format!("keyboard-binding-conflict-{index}")
}

pub fn binding_condition_id(index: usize) -> String {
    format!("keyboard-binding-condition-{index}")
}
