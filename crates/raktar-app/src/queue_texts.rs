//! Texts, labels and selectors for the queued message list, edit and notices.

use crate::composer_model::TEXT_LIMIT_UTF16;
use crate::composer_texts;

pub const QUEUE_HEADER_ID: &str = "queue-list-header";
pub const QUEUE_ROW_PREFIX: &str = "queue-row-";
pub const QUEUE_TEXT_PREFIX: &str = "queue-row-text-";
pub const QUEUE_EDIT_PREFIX: &str = "queue-edit-";
pub const QUEUE_REMOVE_PREFIX: &str = "queue-remove-";
pub const QUEUE_CANCEL_PREFIX: &str = "queue-cancel-";
pub const QUEUE_EDITING_LABEL_PREFIX: &str = "queue-editing-label-";

pub const EDIT_LABEL: &str = "Edit";
pub const EDIT_ARIA_LABEL: &str = "Edit queued message";
pub const EDIT_DISABLED_SENDING: &str = "Disabled. Sending a message.";
pub const REMOVE_LABEL: &str = "Remove";
pub const REMOVE_ARIA_LABEL: &str = "Remove queued message";
pub const REMOVING_LABEL: &str = "Removing";
pub const REMOVING_DISABLED_REASON: &str = "Disabled. Removing the queued message.";
pub const CANCEL_LABEL: &str = "Cancel";
pub const CANCEL_ARIA_LABEL: &str = "Cancel queued message edit";
pub const EDITING_BADGE_LABEL: &str = "Editing";
pub const EDITING_BADGE_ARIA_LABEL: &str = "Editing this queued message";

pub const SAVE_LABEL: &str = "Save";
pub const SAVING_LABEL: &str = "Saving";
pub const SAVE_ARIA_LABEL: &str = "Update queued message";
pub const SAVE_DISABLED_BLANK: &str = "Disabled. Enter a message to update.";
pub const SAVE_DISABLED_UPDATING: &str = "Disabled. Updating the queued message.";
pub const REMOVE_DISABLED_CONNECTION: &str = "Disabled. The local connection is not ready.";

pub const EDIT_NOTICE_ID: &str = "queue-edit-notice";
pub const EDIT_NOTICE_TEXT_ID: &str = "queue-edit-notice-text";
pub const EDIT_NOTICE_COPY_ID: &str = "queue-edit-notice-copy";
pub const EDIT_NOTICE_CLOSE_ID: &str = "queue-edit-notice-close";
pub const EDIT_NOTICE_COPY_LABEL: &str = "Copy";
pub const EDIT_NOTICE_COPY_ARIA_LABEL: &str = "Copy update error";
pub const EDIT_NOTICE_CLOSE_LABEL: &str = "Close";
pub const EDIT_NOTICE_CLOSE_ARIA_LABEL: &str = "Close update error";

pub const B50_MOVED_NOTICE_ID: &str = "queue-edit-left-moved";
pub const B50_DROPPED_NOTICE_ID: &str = "queue-edit-left-dropped";
pub const EDIT_LOST_NOTICE_ID: &str = "queue-edit-not-confirmed";
pub const REMOVE_FAILED_NOTICE_ID: &str = "queue-remove-failed";
pub const QUEUE_COMMAND_ID_NOTICE_ID: &str = "queue-command-id-failed";

pub const B50_MOVED_NOTICE_TEXT: &str =
    "The queued message left the queue. The changed text moved into the composer.";
pub const B50_DROPPED_NOTICE_TEXT: &str =
    "The queued message left the queue. The app dropped the changed text.";
pub const EDIT_LOST_NOTICE_TEXT: &str =
    "The server did not confirm the update. You can save again once connected.";

const EDIT_FAILED_PREFIX: &str = "Could not update the queued message";
const REMOVE_FAILED_PREFIX: &str = "Could not remove the queued message";
const SEPARATOR: &str = ": ";

pub fn queue_header_label(count: usize) -> String {
    format!("Queued ({count})")
}

pub fn queue_header_aria_label(count: usize) -> String {
    if count == 1 {
        "1 queued message".to_string()
    } else {
        format!("{count} queued messages")
    }
}

pub fn edit_refused_text(reason: &str) -> String {
    let clean = reason.trim();
    if clean.is_empty() {
        format!("{EDIT_FAILED_PREFIX}.")
    } else {
        format!("{EDIT_FAILED_PREFIX}{SEPARATOR}{clean}")
    }
}

pub fn remove_failed_text(reason: &str) -> String {
    let clean = reason.trim();
    if clean.is_empty() {
        format!("{REMOVE_FAILED_PREFIX}.")
    } else {
        format!("{REMOVE_FAILED_PREFIX}{SEPARATOR}{clean}")
    }
}

pub fn command_id_failed_text(reason: &str) -> String {
    let clean = reason.trim();
    if clean.is_empty() {
        "Could not start the queue command.".to_string()
    } else {
        format!("Could not start the queue command{SEPARATOR}{clean}")
    }
}

pub fn too_long_update_reason(excess: usize) -> String {
    let _ = TEXT_LIMIT_UTF16;
    composer_texts::too_long_notice(excess)
}

pub fn one_line_display(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
