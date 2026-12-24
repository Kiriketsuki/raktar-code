//! Pure send state machine of spec 10 B19 to B25 and spec 14 B144, B167.

use raktar_client::MessageDelivery;

use crate::local_state::ThreadTextKey;
use crate::notices::{NoticeEnd, NoticeKind};
use crate::saved_text::SendSave;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendRequest {
    pub key: ThreadTextKey,
    pub text: String,
    pub delivery: MessageDelivery,
    pub message_id: String,
    pub command_id: String,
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
            | SendState::Ended { request, .. } => request.command_id == command_id,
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
        let save = SendSave::Thread {
            key: request.key.clone(),
            message_id: request.message_id.clone(),
            text: request.text.clone(),
        };
        let message_id = request.message_id.clone();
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
        if request.message_id != message_id {
            return Vec::new();
        }
        let request = request.clone();
        match outcome {
            Ok(()) => {
                self.state = SendState::Sent(request.clone());
                vec![
                    SendAction::SendMessage {
                        command_id: request.command_id.clone(),
                        request: request.clone(),
                    },
                    SendAction::ShowEarlyRow {
                        key: request.key.clone(),
                        message_id: request.message_id.clone(),
                        text: request.text.clone(),
                    },
                ]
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
        if request.command_id != command_id {
            return self.late_finished(command_id, outcome);
        }
        let request = request.clone();
        match outcome {
            SendOutcome::Accepted => self.finish_end(
                request.clone(),
                SendEnd::Accepted,
                composer_empty,
                None,
                false,
            ),
            SendOutcome::Refused { reason } => self.finish_end(
                request,
                SendEnd::Refused,
                composer_empty,
                Some(NoticeCause::SendRefused { reason }),
                false,
            ),
            SendOutcome::NotConfirmed => self.finish_end(
                request,
                SendEnd::NotConfirmed,
                composer_empty,
                Some(NoticeCause::NotConfirmed),
                true,
            ),
            SendOutcome::ConnectionLost { reason } => self.finish_end(
                request,
                SendEnd::ConnectionLost,
                composer_empty,
                Some(NoticeCause::ConnectionLost { reason }),
                true,
            ),
        }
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
            None => vec![SendAction::ClearSavedCopy {
                key: request.key,
                message_id: request.message_id,
            }],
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
        self.abandoned.push(AbandonedSend {
            command_id: request.command_id.clone(),
            message_id: request.message_id.clone(),
            key: request.key.clone(),
        });
    }
}

fn failure_actions(
    request: &SendRequest,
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
mod tests {
    use super::*;

    fn sample_request(message: &str, command: &str) -> SendRequest {
        SendRequest {
            key: ThreadTextKey::new("env", "thread"),
            text: " hello ".to_string(),
            delivery: MessageDelivery::Automatic,
            message_id: message.to_string(),
            command_id: command.to_string(),
        }
    }

    fn saved_machine() -> (SendMachine, SendRequest) {
        let mut machine = SendMachine::new();
        let request = sample_request("m1", "c1");
        machine.on_event(SendEvent::Requested(request.clone()));
        machine.on_event(SendEvent::SaveFinished {
            message_id: "m1".to_string(),
            outcome: Ok(()),
            composer_empty: true,
        });
        (machine, request)
    }

    #[test]
    fn b167_save_comes_before_send_and_early_row_and_second_press_waits() {
        let mut machine = SendMachine::new();
        let request = sample_request("m1", "c1");
        let first = machine.on_event(SendEvent::Requested(request.clone()));
        assert_eq!(
            first,
            vec![SendAction::SaveBeforeSend {
                message_id: "m1".to_string(),
                save: SendSave::Thread {
                    key: request.key.clone(),
                    message_id: "m1".to_string(),
                    text: " hello ".to_string(),
                },
            }]
        );
        assert_eq!(machine.state(), &SendState::Saving(request.clone()));
        assert!(
            machine
                .on_event(SendEvent::Requested(sample_request("m2", "c2")))
                .is_empty()
        );
        let next = machine.on_event(SendEvent::SaveFinished {
            message_id: "m1".to_string(),
            outcome: Ok(()),
            composer_empty: true,
        });
        assert_eq!(next.len(), 2);
        assert!(matches!(
            next.first(),
            Some(SendAction::SendMessage { command_id, .. }) if command_id == "c1"
        ));
        assert!(matches!(
            next.get(1),
            Some(SendAction::ShowEarlyRow { message_id, .. }) if message_id == "m1"
        ));
        assert_eq!(machine.state(), &SendState::Sent(request.clone()));
        assert!(
            machine
                .on_event(SendEvent::Requested(sample_request("m2", "c2")))
                .is_empty()
        );
    }

    #[test]
    fn save_failure_sends_nothing_keeps_text_and_pushes_reason_notice() {
        let mut machine = SendMachine::new();
        let request = sample_request("m1", "c1");
        machine.on_event(SendEvent::Requested(request.clone()));
        let actions = machine.on_event(SendEvent::SaveFinished {
            message_id: "m1".to_string(),
            outcome: Err("saved state could not be written".to_string()),
            composer_empty: true,
        });
        assert_eq!(
            actions,
            vec![
                SendAction::ClearEarlyRow {
                    key: request.key.clone(),
                },
                SendAction::PutTextBack {
                    key: request.key.clone(),
                    message_id: "m1".to_string(),
                    text: " hello ".to_string(),
                },
                SendAction::PushNotice(ComposerNoticeSpec {
                    id: "send-failed-m1".to_string(),
                    kind: NoticeKind::Error,
                    cause: NoticeCause::SaveFailed {
                        reason: "saved state could not be written".to_string(),
                    },
                    copy: None,
                    end: NoticeEnd::AfterFiveSeconds,
                }),
            ]
        );
        assert_eq!(machine.state(), &SendState::Idle);
        assert!(!actions.iter().any(|action| matches!(
            action,
            SendAction::SendMessage { .. } | SendAction::ShowEarlyRow { .. }
        )));
    }

    #[test]
    fn save_failure_with_filled_composer_offers_copy() {
        let mut machine = SendMachine::new();
        let request = sample_request("m1", "c1");
        machine.on_event(SendEvent::Requested(request.clone()));
        let actions = machine.on_event(SendEvent::SaveFinished {
            message_id: "m1".to_string(),
            outcome: Err("saved state could not be written".to_string()),
            composer_empty: false,
        });
        assert!(matches!(
            actions.as_slice(),
            [
                SendAction::ClearEarlyRow { .. },
                SendAction::PushNotice(ComposerNoticeSpec {
                    cause: NoticeCause::SaveFailed { .. },
                    copy: Some(CopyOffer { .. }),
                    end: NoticeEnd::UntilRemoved,
                    ..
                })
            ]
        ));
    }

    #[test]
    fn accepted_keeps_early_row_and_clears_saved_copy_and_new_press_gets_new_ids() {
        let (mut machine, request) = saved_machine();
        let actions = machine.on_event(SendEvent::CommandFinished {
            command_id: "c1".to_string(),
            outcome: SendOutcome::Accepted,
            composer_empty: true,
        });
        assert_eq!(
            actions,
            vec![SendAction::ClearSavedCopy {
                key: request.key.clone(),
                message_id: "m1".to_string(),
            }]
        );
        assert_eq!(
            machine.state(),
            &SendState::Ended {
                end: SendEnd::Accepted,
                request: request.clone(),
            }
        );
        let next = machine.on_event(SendEvent::Requested(sample_request("m2", "c2")));
        assert!(matches!(
            next.as_slice(),
            [SendAction::SaveBeforeSend { message_id, .. }] if message_id == "m2"
        ));
    }

    #[test]
    fn refused_with_empty_composer_puts_text_back() {
        let (mut empty, request) = saved_machine();
        let actions = empty.on_event(SendEvent::CommandFinished {
            command_id: "c1".to_string(),
            outcome: SendOutcome::Refused {
                reason: "conflict".to_string(),
            },
            composer_empty: true,
        });
        assert_eq!(
            actions,
            vec![
                SendAction::ClearEarlyRow {
                    key: request.key.clone(),
                },
                SendAction::PutTextBack {
                    key: request.key.clone(),
                    message_id: "m1".to_string(),
                    text: " hello ".to_string(),
                },
                SendAction::PushNotice(ComposerNoticeSpec {
                    id: "send-failed-m1".to_string(),
                    kind: NoticeKind::Error,
                    cause: NoticeCause::SendRefused {
                        reason: "conflict".to_string(),
                    },
                    copy: None,
                    end: NoticeEnd::AfterFiveSeconds,
                }),
            ]
        );
    }

    #[test]
    fn not_confirmed_with_filled_composer_offers_copy() {
        let (mut filled, request) = saved_machine();
        let actions = filled.on_event(SendEvent::CommandFinished {
            command_id: "c1".to_string(),
            outcome: SendOutcome::NotConfirmed,
            composer_empty: false,
        });
        assert_eq!(
            actions,
            vec![
                SendAction::ClearEarlyRow {
                    key: request.key.clone(),
                },
                SendAction::PushNotice(ComposerNoticeSpec {
                    id: "send-copy-m1".to_string(),
                    kind: NoticeKind::Error,
                    cause: NoticeCause::NotConfirmed,
                    copy: Some(CopyOffer {
                        key: request.key.clone(),
                        message_id: "m1".to_string(),
                        text: " hello ".to_string(),
                    }),
                    end: NoticeEnd::UntilRemoved,
                }),
            ]
        );
        assert_eq!(
            filled.state(),
            &SendState::Ended {
                end: SendEnd::NotConfirmed,
                request,
            }
        );
    }

    #[test]
    fn timeout_restores_text_and_late_message_clears_saved_copy_without_screen_change() {
        let (mut machine, request) = saved_machine();
        let actions = machine.on_event(SendEvent::CommandFinished {
            command_id: "c1".to_string(),
            outcome: SendOutcome::NotConfirmed,
            composer_empty: true,
        });
        assert!(matches!(
            actions.as_slice(),
            [
                SendAction::ClearEarlyRow { .. },
                SendAction::PutTextBack { .. },
                SendAction::PushNotice(ComposerNoticeSpec {
                    cause: NoticeCause::NotConfirmed,
                    ..
                })
            ]
        ));
        let late = machine.on_event(SendEvent::MessageSeen {
            message_id: "m1".to_string(),
        });
        assert_eq!(
            late,
            vec![SendAction::ClearSavedCopy {
                key: request.key.clone(),
                message_id: "m1".to_string(),
            }]
        );
        assert!(
            machine
                .on_event(SendEvent::MessageSeen {
                    message_id: "m1".to_string()
                })
                .is_empty()
        );
    }

    #[test]
    fn connection_lost_ends_with_failure_and_late_reply_changes_nothing_but_clears_copy() {
        let (mut machine, request) = saved_machine();
        machine.on_event(SendEvent::CommandFinished {
            command_id: "c1".to_string(),
            outcome: SendOutcome::ConnectionLost {
                reason: "connection break".to_string(),
            },
            composer_empty: false,
        });
        assert_eq!(
            machine.state(),
            &SendState::Ended {
                end: SendEnd::ConnectionLost,
                request: request.clone(),
            }
        );
        let late = machine.on_event(SendEvent::CommandFinished {
            command_id: "c1".to_string(),
            outcome: SendOutcome::Accepted,
            composer_empty: false,
        });
        assert_eq!(
            late,
            vec![SendAction::ClearSavedCopy {
                key: request.key,
                message_id: "m1".to_string(),
            }]
        );
    }

    #[test]
    fn o3_waits_for_late_is_false_until_a_send_is_abandoned() {
        let mut machine = SendMachine::new();
        assert!(!machine.waits_for_late());
        let request = sample_request("m1", "c1");
        machine.on_event(SendEvent::Requested(request));
        assert!(!machine.waits_for_late());
        machine.on_event(SendEvent::SaveFinished {
            message_id: "m1".to_string(),
            outcome: Ok(()),
            composer_empty: true,
        });
        assert!(!machine.waits_for_late());
        machine.on_event(SendEvent::CommandFinished {
            command_id: "c1".to_string(),
            outcome: SendOutcome::NotConfirmed,
            composer_empty: true,
        });
        assert!(machine.waits_for_late());
        machine.on_event(SendEvent::MessageSeen {
            message_id: "m1".to_string(),
        });
        assert!(!machine.waits_for_late());
    }
}
