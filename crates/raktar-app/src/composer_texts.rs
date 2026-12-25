//! Texts of the composer, its notices and the send control.

use crate::composer_model::{SendBlocker, TEXT_LIMIT_UTF16};
use crate::send_machine::{ComposerNoticeSpec, NoticeCause};

pub const SEND_LABEL: &str = "Send";
pub const SEND_ARIA_LABEL: &str = "Send message";
pub const COPY_MESSAGE_LABEL: &str = "Copy";
pub const COPY_MESSAGE_ARIA_LABEL: &str = "Copy message";
pub const COMPOSER_LIMIT_NOTICE_ID: &str = "composer-limit-notice";
pub const SEND_DISABLED_BLANK: &str = "Disabled. Enter a message to send.";
pub const SEND_DISABLED_CONNECTION: &str = "Disabled. The local connection is not ready.";
pub const SEND_DISABLED_PROVIDER: &str = "Disabled. No agent is available.";
pub const SEND_DISABLED_SCOPE: &str = "Disabled. This connection cannot change threads.";
pub const SEND_NO_OPERATE_REASON: &str = "the session lacks permission to change threads";
pub const SEND_DISABLED_PROJECT: &str = "The project is not available.";
pub const SEND_DISABLED_MODE_PENDING: &str = "Disabled. The app changes the permission mode first.";
pub const SEND_DISABLED_THREAD_LOADING: &str = "Disabled. The thread data is not ready.";
pub const SEND_DISABLED_PROMOTING: &str = "Disabled. The draft is sending.";
pub const SEND_PENDING_NOTICE_TEXT: &str = "The app still sends the previous message.";
pub const SEND_DISABLED_PENDING: &str = "Disabled. The app still sends the previous message.";
pub const SEND_PENDING_NOTICE_ID: &str = "send-pending";
pub const RECOVERED_COPY_NOTICE: &str =
    "A message from before the restart was not confirmed. Copy its text or close this notice.";

pub fn send_disabled_reason(blocker: SendBlocker) -> String {
    match blocker {
        SendBlocker::Blank => SEND_DISABLED_BLANK.to_string(),
        SendBlocker::TooLong { excess } => too_long_notice(excess),
        SendBlocker::NoConnection => SEND_DISABLED_CONNECTION.to_string(),
        SendBlocker::NoProvider => SEND_DISABLED_PROVIDER.to_string(),
        SendBlocker::NoOperateScope => SEND_DISABLED_SCOPE.to_string(),
        SendBlocker::NoProject => SEND_DISABLED_PROJECT.to_string(),
        SendBlocker::ModeChangePending => SEND_DISABLED_MODE_PENDING.to_string(),
        SendBlocker::ThreadLoading => SEND_DISABLED_THREAD_LOADING.to_string(),
        SendBlocker::Sending => SEND_DISABLED_PENDING.to_string(),
        SendBlocker::Promoting => SEND_DISABLED_PROMOTING.to_string(),
    }
}

pub fn too_long_notice(excess: usize) -> String {
    let limit = TEXT_LIMIT_UTF16;
    if excess == 1 {
        format!("The message is 1 character over the {limit} character limit.")
    } else {
        format!("The message is {excess} characters over the {limit} character limit.")
    }
}

pub fn notice_text(notice: &ComposerNoticeSpec) -> String {
    match &notice.cause {
        NoticeCause::SaveFailed { reason } => {
            format!("The message was not sent because it could not be saved: {reason}")
        }
        NoticeCause::SendRefused { reason } => {
            if reason.trim().is_empty() {
                "The message was not sent.".to_string()
            } else {
                format!("The message was not sent: {reason}")
            }
        }
        NoticeCause::NotConfirmed => "The server did not confirm the message.".to_string(),
        NoticeCause::ConnectionLost { reason } => {
            if reason.trim().is_empty() {
                "The connection was lost before the server confirmed the message.".to_string()
            } else {
                format!("The connection was lost before the server confirmed the message: {reason}")
            }
        }
    }
}

pub fn recovered_copy_notice_text() -> String {
    RECOVERED_COPY_NOTICE.to_string()
}
