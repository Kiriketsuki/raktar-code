//! Pure send state machine of spec 10 B19 to B32 and spec 14 B144, B167.

use std::fmt;

use raktar_client::{MessageDelivery, PermissionMode, WorkStyle};

use crate::local_state::{PromotionTarget, ThreadTextKey, debug_text_len};
use crate::notices::{NoticeEnd, NoticeKind};
use crate::saved_text::SendSave;

pub const FIRST_SEND_RETRY_LIMIT: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendEnd {
    Accepted,
    Refused,
    NotConfirmed,
    ConnectionLost,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendState {
    Idle,
    Saving(SendRequest),
    Sent(SendRequest),
    Ended { end: SendEnd, request: SendRequest },
}

#[derive(Clone, PartialEq, Eq)]
pub struct ThreadSendRequest {
    pub key: ThreadTextKey,
    pub text: String,
    pub delivery: MessageDelivery,
    pub message_id: String,
    pub command_id: String,
}

/// The first send of a draft with every field of Create thread. Spec 10 B28.
#[derive(Clone, PartialEq, Eq)]
pub struct DraftSendRequest {
    pub draft_id: String,
    pub key: ThreadTextKey,
    pub project_id: String,
    pub title: String,
    pub provider_id: String,
    pub model: String,
    pub permission_mode: PermissionMode,
    pub work_style: WorkStyle,
    pub text: String,
    pub message_id: String,
    pub command_id: String,
    pub retries_left: u8,
}

impl fmt::Debug for ThreadSendRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ThreadSendRequest")
            .field("key", &self.key)
            .field("text_len", &debug_text_len(&self.text))
            .field("delivery", &self.delivery)
            .field("message_id", &self.message_id)
            .field("command_id", &self.command_id)
            .finish()
    }
}

impl fmt::Debug for DraftSendRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DraftSendRequest")
            .field("draft_id", &self.draft_id)
            .field("key", &self.key)
            .field("project_id", &self.project_id)
            .field("title_len", &debug_text_len(&self.title))
            .field("provider_id", &self.provider_id)
            .field("model", &self.model)
            .field("permission_mode", &self.permission_mode)
            .field("work_style", &self.work_style)
            .field("text_len", &debug_text_len(&self.text))
            .field("message_id", &self.message_id)
            .field("command_id", &self.command_id)
            .field("retries_left", &self.retries_left)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendRequest {
    Thread(ThreadSendRequest),
    Draft(DraftSendRequest),
}

impl SendRequest {
    pub fn key(&self) -> &ThreadTextKey {
        match self {
            Self::Thread(request) => &request.key,
            Self::Draft(request) => &request.key,
        }
    }

    pub fn text(&self) -> &str {
        match self {
            Self::Thread(request) => &request.text,
            Self::Draft(request) => &request.text,
        }
    }

    pub fn message_id(&self) -> &str {
        match self {
            Self::Thread(request) => &request.message_id,
            Self::Draft(request) => &request.message_id,
        }
    }

    pub fn command_id(&self) -> &str {
        match self {
            Self::Thread(request) => &request.command_id,
            Self::Draft(request) => &request.command_id,
        }
    }

    pub fn as_draft(&self) -> Option<&DraftSendRequest> {
        match self {
            Self::Thread(_) => None,
            Self::Draft(request) => Some(request),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendOutcome {
    Accepted,
    Refused { reason: String },
    NotConfirmed,
    ConnectionLost { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoticeCause {
    SaveFailed { reason: String },
    SendRefused { reason: String },
    NotConfirmed,
    ConnectionLost { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyOffer {
    pub key: ThreadTextKey,
    pub message_id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposerNoticeSpec {
    pub id: String,
    pub kind: NoticeKind,
    pub cause: NoticeCause,
    pub copy: Option<CopyOffer>,
    pub end: NoticeEnd,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendAction {
    SaveBeforeSend {
        message_id: String,
        save: SendSave,
    },
    SendMessage {
        command_id: String,
        request: SendRequest,
    },
    CreateThread {
        command_id: String,
        request: DraftSendRequest,
    },
    ShowEarlyRow {
        key: ThreadTextKey,
        message_id: String,
        text: String,
    },
    ClearEarlyRow {
        key: ThreadTextKey,
    },
    PutTextBack {
        key: ThreadTextKey,
        message_id: String,
        text: String,
    },
    ClearSavedCopy {
        key: ThreadTextKey,
        message_id: String,
    },
    FirstSendAccepted {
        draft_id: String,
        key: ThreadTextKey,
    },
    FirstSendRetry {
        request: DraftSendRequest,
    },
    FirstSendFailed {
        draft_id: String,
        key: ThreadTextKey,
        message_id: String,
        text: String,
        composer_empty: bool,
        cause: NoticeCause,
    },
    PushNotice(ComposerNoticeSpec),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendEvent {
    Requested(SendRequest),
    SaveFinished {
        message_id: String,
        outcome: Result<(), String>,
        composer_empty: bool,
    },
    CommandFinished {
        command_id: String,
        outcome: SendOutcome,
        composer_empty: bool,
    },
    MessageSeen {
        message_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AbandonedSend {
    command_id: String,
    message_id: String,
    key: ThreadTextKey,
}

pub struct SendMachine {
    state: SendState,
    abandoned: Vec<AbandonedSend>,
}

impl Default for SendMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl SendMachine {
    pub fn new() -> Self {
        Self {
            state: SendState::Idle,
            abandoned: Vec::new(),
        }
    }

    pub fn state(&self) -> &SendState {
        &self.state
    }

    pub fn current_request(&self) -> Option<&SendRequest> {
        match &self.state {
            SendState::Idle => None,
            SendState::Saving(request)
            | SendState::Sent(request)
            | SendState::Ended { request, .. } => Some(request),
        }
    }

    pub fn is_sending(&self) -> bool {
        matches!(self.state, SendState::Saving(_) | SendState::Sent(_))
    }

    pub fn has_command(&self, command_id: &str) -> bool {
        let state_match = match &self.state {
            SendState::Idle => false,
            SendState::Saving(request)
            | SendState::Sent(request)
            | SendState::Ended { request, .. } => request.command_id() == command_id,
        };
        state_match
            || self
                .abandoned
                .iter()
                .any(|send| send.command_id == command_id)
    }

    pub fn waits_for_late(&self) -> bool {
        !self.abandoned.is_empty()
    }

    pub fn message_seen_actions(
        &mut self,
        message_ids: &std::collections::BTreeSet<String>,
    ) -> Vec<SendAction> {
        let mut actions = Vec::new();
        for message_id in message_ids {
            actions.extend(self.message_seen(message_id));
        }
        actions
    }

    pub fn on_event(&mut self, event: SendEvent) -> Vec<SendAction> {
        match event {
            SendEvent::Requested(request) => self.requested(request),
            SendEvent::SaveFinished {
                message_id,
                outcome,
                composer_empty,
            } => self.save_finished(&message_id, outcome, composer_empty),
            SendEvent::CommandFinished {
                command_id,
                outcome,
                composer_empty,
            } => self.command_finished(&command_id, outcome, composer_empty),
            SendEvent::MessageSeen { message_id } => self.message_seen(&message_id),
        }
    }

    fn requested(&mut self, request: SendRequest) -> Vec<SendAction> {
        if matches!(self.state, SendState::Saving(_) | SendState::Sent(_)) {
            return Vec::new();
        }
        let save = match &request {
            SendRequest::Thread(thread) => SendSave::Thread {
                key: thread.key.clone(),
                message_id: thread.message_id.clone(),
                text: thread.text.clone(),
            },
            SendRequest::Draft(draft) => SendSave::Draft {
                draft_id: draft.draft_id.clone(),
                target: PromotionTarget {
                    environment_id: draft.key.environment_id.clone(),
                    thread_id: draft.key.thread_id.clone(),
                },
                message_id: draft.message_id.clone(),
            },
        };
        let message_id = request.message_id().to_string();
        self.state = SendState::Saving(request);
        vec![SendAction::SaveBeforeSend { message_id, save }]
    }

    fn save_finished(
        &mut self,
        message_id: &str,
        outcome: Result<(), String>,
        composer_empty: bool,
    ) -> Vec<SendAction> {
        let SendState::Saving(request) = &self.state else {
            return Vec::new();
        };
        if request.message_id() != message_id {
            return Vec::new();
        }
        let request = request.clone();
        match outcome {
            Ok(()) => {
                self.state = SendState::Sent(request.clone());
                send_started_actions(request)
            }
            Err(reason) => {
                self.state = SendState::Idle;
                failure_actions(&request, composer_empty, NoticeCause::SaveFailed { reason })
            }
        }
    }

    fn command_finished(
        &mut self,
        command_id: &str,
        outcome: SendOutcome,
        composer_empty: bool,
    ) -> Vec<SendAction> {
        let SendState::Sent(request) = &self.state else {
            return self.late_finished(command_id, outcome);
        };
        if request.command_id() != command_id {
            return self.late_finished(command_id, outcome);
        }
        let request = request.clone();
        if let SendRequest::Draft(draft) = &request {
            return self.draft_command_finished(draft.clone(), outcome, composer_empty);
        }
        let SendRequest::Thread(thread) = &request else {
            return Vec::new();
        };
        let request = thread.clone();
        self.thread_command_finished(request, outcome, composer_empty)
    }

    fn thread_command_finished(
        &mut self,
        request: ThreadSendRequest,
        outcome: SendOutcome,
        composer_empty: bool,
    ) -> Vec<SendAction> {
        match outcome {
            SendOutcome::Accepted => self.finish_end(
                SendRequest::Thread(request.clone()),
                SendEnd::Accepted,
                composer_empty,
                None,
                false,
            ),
            SendOutcome::Refused { reason } => self.finish_end(
                SendRequest::Thread(request),
                SendEnd::Refused,
                composer_empty,
                Some(NoticeCause::SendRefused { reason }),
                false,
            ),
            SendOutcome::NotConfirmed => self.finish_end(
                SendRequest::Thread(request),
                SendEnd::NotConfirmed,
                composer_empty,
                Some(NoticeCause::NotConfirmed),
                true,
            ),
            SendOutcome::ConnectionLost { reason } => self.finish_end(
                SendRequest::Thread(request),
                SendEnd::ConnectionLost,
                composer_empty,
                Some(NoticeCause::ConnectionLost { reason }),
                true,
            ),
        }
    }

    fn draft_command_finished(
        &mut self,
        draft: DraftSendRequest,
        outcome: SendOutcome,
        composer_empty: bool,
    ) -> Vec<SendAction> {
        let request = SendRequest::Draft(draft.clone());
        match outcome {
            SendOutcome::Accepted => {
                self.state = SendState::Ended {
                    end: SendEnd::Accepted,
                    request,
                };
                vec![SendAction::FirstSendAccepted {
                    draft_id: draft.draft_id,
                    key: draft.key,
                }]
            }
            SendOutcome::ConnectionLost { .. } if draft.retries_left > 0 => {
                let mut retry = draft;
                retry.retries_left = retry.retries_left.saturating_sub(1);
                self.state = SendState::Sent(SendRequest::Draft(retry.clone()));
                vec![SendAction::FirstSendRetry { request: retry }]
            }
            SendOutcome::Refused { reason } => self.end_draft(
                request,
                SendEnd::Refused,
                composer_empty,
                NoticeCause::SendRefused { reason },
            ),
            SendOutcome::NotConfirmed => self.end_draft(
                request,
                SendEnd::NotConfirmed,
                composer_empty,
                NoticeCause::NotConfirmed,
            ),
            SendOutcome::ConnectionLost { reason } => self.end_draft(
                request,
                SendEnd::ConnectionLost,
                composer_empty,
                NoticeCause::ConnectionLost { reason },
            ),
        }
    }

    fn end_draft(
        &mut self,
        request: SendRequest,
        end: SendEnd,
        composer_empty: bool,
        cause: NoticeCause,
    ) -> Vec<SendAction> {
        self.state = SendState::Ended {
            end,
            request: request.clone(),
        };
        failure_actions(&request, composer_empty, cause)
    }

    fn finish_end(
        &mut self,
        request: SendRequest,
        end: SendEnd,
        composer_empty: bool,
        cause: Option<NoticeCause>,
        abandon: bool,
    ) -> Vec<SendAction> {
        self.state = SendState::Ended {
            end,
            request: request.clone(),
        };
        if abandon {
            self.abandon(&request);
        }
        match cause {
            Some(cause) => failure_actions(&request, composer_empty, cause),
            None => match &request {
                SendRequest::Thread(thread) => vec![SendAction::ClearSavedCopy {
                    key: thread.key.clone(),
                    message_id: thread.message_id.clone(),
                }],
                SendRequest::Draft(_) => Vec::new(),
            },
        }
    }

    fn late_finished(&mut self, command_id: &str, outcome: SendOutcome) -> Vec<SendAction> {
        let Some(index) = self
            .abandoned
            .iter()
            .position(|send| send.command_id == command_id)
        else {
            return Vec::new();
        };
        let send = self.abandoned.remove(index);
        match outcome {
            SendOutcome::Accepted => vec![SendAction::ClearSavedCopy {
                key: send.key,
                message_id: send.message_id,
            }],
            _ => Vec::new(),
        }
    }

    fn message_seen(&mut self, message_id: &str) -> Vec<SendAction> {
        let Some(index) = self
            .abandoned
            .iter()
            .position(|send| send.message_id == message_id)
        else {
            return Vec::new();
        };
        let send = self.abandoned.remove(index);
        vec![SendAction::ClearSavedCopy {
            key: send.key,
            message_id: send.message_id,
        }]
    }

    fn abandon(&mut self, request: &SendRequest) {
        let Some(thread) = thread_request(request) else {
            return;
        };
        self.abandoned.push(AbandonedSend {
            command_id: thread.command_id.clone(),
            message_id: thread.message_id.clone(),
            key: thread.key.clone(),
        });
    }
}

fn thread_request(request: &SendRequest) -> Option<&ThreadSendRequest> {
    match request {
        SendRequest::Thread(thread) => Some(thread),
        SendRequest::Draft(_) => None,
    }
}

fn send_started_actions(request: SendRequest) -> Vec<SendAction> {
    let key = request.key().clone();
    let message_id = request.message_id().to_string();
    let text = request.text().to_string();
    let early = SendAction::ShowEarlyRow {
        key,
        message_id,
        text,
    };
    match request {
        SendRequest::Thread(thread) => vec![
            SendAction::SendMessage {
                command_id: thread.command_id.clone(),
                request: SendRequest::Thread(thread),
            },
            early,
        ],
        SendRequest::Draft(draft) => vec![
            SendAction::CreateThread {
                command_id: draft.command_id.clone(),
                request: draft,
            },
            early,
        ],
    }
}

fn failure_actions(
    request: &SendRequest,
    composer_empty: bool,
    cause: NoticeCause,
) -> Vec<SendAction> {
    if let SendRequest::Draft(draft) = request {
        return vec![
            SendAction::ClearEarlyRow {
                key: draft.key.clone(),
            },
            SendAction::FirstSendFailed {
                draft_id: draft.draft_id.clone(),
                key: draft.key.clone(),
                message_id: draft.message_id.clone(),
                text: draft.text.clone(),
                composer_empty,
                cause,
            },
        ];
    }
    let Some(thread) = thread_request(request) else {
        return Vec::new();
    };
    failure_actions_thread(thread, composer_empty, cause)
}

fn failure_actions_thread(
    request: &ThreadSendRequest,
    composer_empty: bool,
    cause: NoticeCause,
) -> Vec<SendAction> {
    if composer_empty {
        vec![
            SendAction::ClearEarlyRow {
                key: request.key.clone(),
            },
            SendAction::PutTextBack {
                key: request.key.clone(),
                message_id: request.message_id.clone(),
                text: request.text.clone(),
            },
            notice_action(
                &format!("send-failed-{}", request.message_id),
                cause,
                None,
                NoticeEnd::AfterFiveSeconds,
            ),
        ]
    } else {
        let copy = CopyOffer {
            key: request.key.clone(),
            message_id: request.message_id.clone(),
            text: request.text.clone(),
        };
        vec![
            SendAction::ClearEarlyRow {
                key: request.key.clone(),
            },
            notice_action(
                &format!("send-copy-{}", request.message_id),
                cause,
                Some(copy),
                NoticeEnd::UntilRemoved,
            ),
        ]
    }
}

fn notice_action(
    id: &str,
    cause: NoticeCause,
    copy: Option<CopyOffer>,
    end: NoticeEnd,
) -> SendAction {
    SendAction::PushNotice(ComposerNoticeSpec {
        id: id.to_string(),
        kind: NoticeKind::Error,
        cause,
        copy,
        end,
    })
}

#[cfg(test)]
#[path = "send_machine_tests.rs"]
mod tests;
