//! Pure approval card view model and answer state of spec 12.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use raktar_client::{AnswerApprovalRequestInput, ApprovalDecision, ClientError};
use raktar_wire::{ErrorReason, ErrorTag};

use crate::approval_text::ApprovalText;
use crate::approval_texts::{
    APPROVAL_CONNECTION_NOT_READY_REASON, APPROVAL_MISSING_RIGHT_REASON, APPROVAL_NO_TEXT,
    APPROVAL_PATHS_UNKNOWN_NOTE, APPROVAL_STALE_NOTICE, APPROVAL_UNKNOWN_REQUEST_REASON,
    answer_error_text,
};

pub const APPROVAL_ROW_STATUS_WAITING: &str = "waiting";
pub const APPROVAL_ANSWER_LIVE: &str = "live";
/// The slice-1 local server grants every scope to the local desktop session.
/// The add step uses the same value for its operate checks until scopes arrive here.
pub const LOCAL_SESSION_CAN_OPERATE: bool = true;
const KIND_COMMAND: &str = "command";
const KIND_FILE_CHANGE: &str = "file change";
const KIND_FILE_READ: &str = "file read";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingApprovalRequest {
    pub request_id: String,
    pub kind: String,
    pub answer_state: String,
}

impl PendingApprovalRequest {
    pub fn is_live(&self) -> bool {
        self.answer_state == APPROVAL_ANSWER_LIVE
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRow {
    pub item_id: String,
    pub request_id: String,
    pub kind: String,
    pub detail: String,
    pub paths_unknown: bool,
    pub reason: Option<String>,
    pub status: String,
    pub pending: Option<PendingApprovalRequest>,
}

impl ApprovalRow {
    pub fn shows_card(&self) -> bool {
        self.pending.is_some() && self.status == APPROVAL_ROW_STATUS_WAITING
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalKind {
    Command,
    FileChange,
    FileRead,
    Other,
}

impl ApprovalKind {
    pub fn from_wire(kind: &str) -> Self {
        match kind {
            KIND_COMMAND => Self::Command,
            KIND_FILE_CHANGE => Self::FileChange,
            KIND_FILE_READ => Self::FileRead,
            _ => Self::Other,
        }
    }

    pub const fn kind_word(self) -> &'static str {
        match self {
            Self::Command => "Command",
            Self::FileChange => "File change",
            Self::FileRead => "File read",
            Self::Other => "Request",
        }
    }

    pub const fn kind_name(self) -> &'static str {
        match self {
            Self::Command => KIND_COMMAND,
            Self::FileChange => KIND_FILE_CHANGE,
            Self::FileRead => KIND_FILE_READ,
            Self::Other => "request",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalCardInputs<'a> {
    pub row: &'a ApprovalRow,
    pub record: &'a PendingApprovalRequest,
    pub has_state_operate: bool,
    pub connection_ready: bool,
    pub answer_unavailable: bool,
    pub running_answer: Option<ApprovalDecision>,
    pub failed_answer: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalCard {
    pub request_id: String,
    pub kind: ApprovalKind,
    pub kind_word: &'static str,
    pub kind_name: &'static str,
    pub detail: Arc<ApprovalText>,
    pub reason: Option<Arc<ApprovalText>>,
    pub paths_note: Option<&'static str>,
    pub stale_notice: Option<&'static str>,
    pub actions_visible: bool,
    pub approve_enabled: bool,
    pub decline_enabled: bool,
    pub answer_error: Option<Arc<ApprovalText>>,
    pub connection_ready: bool,
    pub sending: Option<ApprovalDecision>,
}

impl ApprovalCard {
    pub fn detail_source(row: &ApprovalRow) -> &str {
        if row.detail.is_empty() {
            APPROVAL_NO_TEXT
        } else {
            row.detail.as_str()
        }
    }

    pub fn build(input: ApprovalCardInputs<'_>) -> Self {
        let detail = Arc::new(ApprovalText::parse(Self::detail_source(input.row)));
        let reason = input
            .row
            .reason
            .as_deref()
            .map(|text| Arc::new(ApprovalText::parse(text)));
        Self::build_with_texts(input, detail, reason)
    }

    pub(crate) fn build_with_texts(
        input: ApprovalCardInputs<'_>,
        detail: Arc<ApprovalText>,
        reason: Option<Arc<ApprovalText>>,
    ) -> Self {
        let kind = ApprovalKind::from_wire(&input.row.kind);
        let live = input.record.is_live() && !input.answer_unavailable;
        let actions_visible = live && input.row.status == APPROVAL_ROW_STATUS_WAITING;
        let enabled = actions_visible && input.has_state_operate && input.running_answer.is_none();
        let needs_paths_note = kind == ApprovalKind::FileChange && input.row.paths_unknown;
        Self {
            request_id: input.record.request_id.clone(),
            kind,
            kind_word: kind.kind_word(),
            kind_name: kind.kind_name(),
            detail,
            reason,
            paths_note: needs_paths_note.then_some(APPROVAL_PATHS_UNKNOWN_NOTE),
            stale_notice: (!live).then_some(APPROVAL_STALE_NOTICE),
            actions_visible,
            approve_enabled: enabled,
            decline_enabled: enabled,
            answer_error: input
                .failed_answer
                .map(|reason| Arc::new(ApprovalText::parse(&answer_error_text(reason)))),
            connection_ready: input.connection_ready,
            sending: input.running_answer,
        }
    }

    pub fn kind_label(&self) -> String {
        crate::approval_texts::card_label(self.kind_word)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalAnswerCall {
    pub command_id: String,
    pub input: AnswerApprovalRequestInput,
}

pub trait ApprovalAnswerPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalAnswerError {
    UnknownRequest,
    RequestEnded,
    RequestUnavailable,
    Message(String),
}

pub fn answer_failure(error: &ClientError) -> ApprovalAnswerError {
    let Some(refusal) = error.refusal() else {
        return ApprovalAnswerError::Message(error.message().to_string());
    };
    if refusal.tag == ErrorTag::ScopeDenied {
        return ApprovalAnswerError::Message(APPROVAL_MISSING_RIGHT_REASON.to_string());
    }
    match refusal.reason {
        Some(ErrorReason::UnknownRequest) => ApprovalAnswerError::UnknownRequest,
        Some(ErrorReason::RequestEnded) => ApprovalAnswerError::RequestEnded,
        Some(ErrorReason::RequestUnavailable) => ApprovalAnswerError::RequestUnavailable,
        _ => ApprovalAnswerError::Message(error.message().to_string()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalPressRequest {
    pub thread_id: String,
    pub request_id: String,
    pub decision: ApprovalDecision,
    pub click_count: usize,
    pub has_state_operate: bool,
    pub live_answer: bool,
    pub connection_ready: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalPressOutcome {
    Ignored,
    Started(ApprovalDecision),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalFinishOutcome {
    Ignored,
    Cleared { request_id: String },
    Held { request_id: String },
    Stale { request_id: String },
    Failed { request_id: String, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RunningAnswer {
    command_id: String,
    thread_id: String,
    request_id: String,
    decision: ApprovalDecision,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FailedAnswer {
    thread_id: String,
    reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApprovalAnswers {
    running: BTreeMap<String, RunningAnswer>,
    failed: BTreeMap<String, FailedAnswer>,
    unavailable: BTreeMap<String, String>,
    pending: BTreeMap<String, BTreeSet<String>>,
}

impl ApprovalAnswers {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe_pending(&mut self, thread_id: &str, request_ids: &[String]) {
        let next: BTreeSet<String> = request_ids.iter().cloned().collect();
        self.running
            .retain(|_, answer| answer.thread_id != thread_id || next.contains(&answer.request_id));
        self.failed.retain(|request_id, answer| {
            answer.thread_id != thread_id || next.contains(request_id)
        });
        self.unavailable.retain(|request_id, answer_thread| {
            answer_thread != thread_id || next.contains(request_id)
        });
        self.pending.insert(thread_id.to_string(), next);
    }

    pub fn running(&self, request_id: &str) -> Option<ApprovalDecision> {
        self.running.get(request_id).map(|answer| answer.decision)
    }

    pub fn failed_reason(&self, request_id: &str) -> Option<&str> {
        self.failed
            .get(request_id)
            .map(|answer| answer.reason.as_str())
    }

    pub fn is_running(&self, request_id: &str) -> bool {
        self.running.contains_key(request_id)
    }

    pub fn answer_unavailable(&self, request_id: &str) -> bool {
        self.unavailable.contains_key(request_id)
    }

    pub fn press(
        &mut self,
        request: &ApprovalPressRequest,
        mut make_command_id: impl FnMut() -> Result<String, String>,
        port: &mut (impl ApprovalAnswerPort + ?Sized),
    ) -> ApprovalPressOutcome {
        if self.is_blocked(request) {
            return ApprovalPressOutcome::Ignored;
        }
        if !request.connection_ready {
            return self.fail_press(request, APPROVAL_CONNECTION_NOT_READY_REASON.to_string());
        }
        let command_id = match make_command_id() {
            Ok(id) => id,
            Err(reason) => return self.fail_press(request, reason),
        };
        self.failed.remove(&request.request_id);
        let call = self.insert_running(request, command_id);
        match port.start_answer(call) {
            Ok(()) => ApprovalPressOutcome::Started(request.decision),
            Err(reason) => {
                self.running.remove(&request.request_id);
                self.fail_press(request, reason)
            }
        }
    }

    fn is_blocked(&self, request: &ApprovalPressRequest) -> bool {
        request.click_count != 1
            || !request.has_state_operate
            || !request.live_answer
            || self.running.contains_key(&request.request_id)
            || self.unavailable.contains_key(&request.request_id)
    }

    fn insert_running(
        &mut self,
        request: &ApprovalPressRequest,
        command_id: String,
    ) -> ApprovalAnswerCall {
        let call = ApprovalAnswerCall {
            command_id: command_id.clone(),
            input: AnswerApprovalRequestInput {
                thread_id: request.thread_id.clone(),
                request_id: request.request_id.clone(),
                decision: request.decision,
            },
        };
        self.running.insert(
            request.request_id.clone(),
            RunningAnswer {
                command_id,
                thread_id: request.thread_id.clone(),
                request_id: request.request_id.clone(),
                decision: request.decision,
            },
        );
        call
    }

    fn fail_press(
        &mut self,
        request: &ApprovalPressRequest,
        reason: String,
    ) -> ApprovalPressOutcome {
        self.set_failed(request, reason.clone());
        ApprovalPressOutcome::Failed(reason)
    }

    pub fn finish(
        &mut self,
        command_id: &str,
        result: Result<(), ApprovalAnswerError>,
    ) -> ApprovalFinishOutcome {
        let Some((request_id, answer)) = self
            .running
            .iter()
            .find(|(_, answer)| answer.command_id == command_id)
            .map(|(id, answer)| (id.clone(), answer.clone()))
        else {
            return ApprovalFinishOutcome::Ignored;
        };
        let pending = self
            .pending
            .get(&answer.thread_id)
            .is_some_and(|ids| ids.contains(&answer.request_id));
        match result {
            Ok(()) => {
                self.running.remove(&request_id);
                self.failed.remove(&request_id);
                self.unavailable.remove(&request_id);
                ApprovalFinishOutcome::Cleared { request_id }
            }
            Err(ApprovalAnswerError::RequestEnded) if pending => {
                self.failed.remove(&request_id);
                self.unavailable.remove(&request_id);
                ApprovalFinishOutcome::Held { request_id }
            }
            Err(error) => {
                self.running.remove(&request_id);
                if !pending {
                    self.failed.remove(&request_id);
                    self.unavailable.remove(&request_id);
                    return ApprovalFinishOutcome::Cleared { request_id };
                }
                match error {
                    ApprovalAnswerError::RequestUnavailable => {
                        self.failed.remove(&request_id);
                        self.unavailable
                            .insert(request_id.clone(), answer.thread_id);
                        ApprovalFinishOutcome::Stale { request_id }
                    }
                    ApprovalAnswerError::UnknownRequest => {
                        let reason = APPROVAL_UNKNOWN_REQUEST_REASON.to_string();
                        self.set_finished_failure(&request_id, answer.thread_id, &reason);
                        ApprovalFinishOutcome::Failed { request_id, reason }
                    }
                    ApprovalAnswerError::Message(reason) => {
                        self.set_finished_failure(&request_id, answer.thread_id, &reason);
                        ApprovalFinishOutcome::Failed { request_id, reason }
                    }
                    ApprovalAnswerError::RequestEnded => {
                        self.failed.remove(&request_id);
                        self.unavailable.remove(&request_id);
                        ApprovalFinishOutcome::Cleared { request_id }
                    }
                }
            }
        }
    }

    fn set_finished_failure(&mut self, request_id: &str, thread_id: String, reason: &str) {
        self.failed.insert(
            request_id.to_string(),
            FailedAnswer {
                thread_id,
                reason: reason.to_string(),
            },
        );
    }

    fn set_failed(&mut self, request: &ApprovalPressRequest, reason: String) {
        self.failed.insert(
            request.request_id.clone(),
            FailedAnswer {
                thread_id: request.thread_id.clone(),
                reason,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approval_text::ApprovalTextPart;
    use crate::approval_texts::{APPROVAL_PATHS_UNKNOWN_NOTE, APPROVAL_STALE_NOTICE};

    struct StandInPort {
        calls: Vec<ApprovalAnswerCall>,
        result: Result<(), String>,
    }

    impl StandInPort {
        fn ok() -> Self {
            Self {
                calls: Vec::new(),
                result: Ok(()),
            }
        }
    }

    impl ApprovalAnswerPort for StandInPort {
        fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
            self.calls.push(call);
            self.result.clone()
        }
    }

    fn row(kind: &str, detail: &str) -> ApprovalRow {
        ApprovalRow {
            item_id: "request:r1".to_string(),
            request_id: "r1".to_string(),
            kind: kind.to_string(),
            detail: detail.to_string(),
            paths_unknown: false,
            reason: None,
            status: APPROVAL_ROW_STATUS_WAITING.to_string(),
            pending: Some(PendingApprovalRequest {
                request_id: "r1".to_string(),
                kind: kind.to_string(),
                answer_state: APPROVAL_ANSWER_LIVE.to_string(),
            }),
        }
    }

    fn inputs<'a>(
        row: &'a ApprovalRow,
        record: &'a PendingApprovalRequest,
    ) -> ApprovalCardInputs<'a> {
        ApprovalCardInputs {
            row,
            record,
            has_state_operate: true,
            connection_ready: true,
            answer_unavailable: false,
            running_answer: None,
            failed_answer: None,
        }
    }

    #[test]
    fn b3_b4_b17_kinds_texts_paths_note_and_stale_notice() {
        let parent = row("file change", "/work/a.txt\n/work/b.txt");
        let record = parent.pending.clone().expect("record");
        let mut card = ApprovalCard::build(inputs(&parent, &record));
        assert_eq!(card.kind_word, "File change");
        assert_eq!(card.detail.plain_text(), "/work/a.txt\n/work/b.txt");
        assert_eq!(card.paths_note, None);
        assert_eq!(card.stale_notice, None);

        let mut unknown = parent.clone();
        unknown.paths_unknown = true;
        card = ApprovalCard::build(inputs(&unknown, &record));
        assert_eq!(card.paths_note, Some(APPROVAL_PATHS_UNKNOWN_NOTE));

        let command = row("command", "cargo test");
        let command_record = command.pending.clone().expect("record");
        let card = ApprovalCard::build(inputs(&command, &command_record));
        assert_eq!(card.kind_word, "Command");
        assert_eq!(card.paths_note, None);

        let read = row("file read", "https://example.test");
        let read_record = read.pending.clone().expect("record");
        let card = ApprovalCard::build(inputs(&read, &read_record));
        assert_eq!(card.kind_word, "File read");
        assert_eq!(card.paths_note, None);

        let mut stale_record = record.clone();
        stale_record.answer_state = "unavailable".to_string();
        let card = ApprovalCard::build(inputs(&parent, &stale_record));
        assert!(!card.actions_visible);
        assert_eq!(card.stale_notice, Some(APPROVAL_STALE_NOTICE));
        assert!(!card.approve_enabled && !card.decline_enabled);
    }

    #[test]
    fn b5_b6_b35_actions_follow_scope_send_running_and_failure() {
        let entry = row("command", "cargo test");
        let record = entry.pending.clone().expect("record");
        let card = ApprovalCard::build(inputs(&entry, &record));
        assert!(card.actions_visible && card.approve_enabled && card.decline_enabled);
        assert!(card.answer_error.is_none());

        let mut no_scope = ApprovalCardInputs {
            has_state_operate: false,
            ..inputs(&entry, &record)
        };
        let card = ApprovalCard::build(no_scope.clone());
        assert!(!card.approve_enabled && !card.decline_enabled);
        no_scope.connection_ready = false;
        let card = ApprovalCard::build(no_scope);
        assert!(!card.approve_enabled && !card.decline_enabled);

        let mut no_connection = inputs(&entry, &record);
        no_connection.connection_ready = false;
        let card = ApprovalCard::build(no_connection);
        assert!(card.approve_enabled && card.decline_enabled);
        assert!(!card.connection_ready);

        let mut running = inputs(&entry, &record);
        running.running_answer = Some(ApprovalDecision::Approve);
        let card = ApprovalCard::build(running);
        assert!(!card.approve_enabled && !card.decline_enabled);
        assert_eq!(card.sending, Some(ApprovalDecision::Approve));

        let mut failed = inputs(&entry, &record);
        failed.failed_answer = Some("server refused the answer");
        let card = ApprovalCard::build(failed);
        assert!(card.approve_enabled && card.decline_enabled);
        assert_eq!(
            card.answer_error.map(|text| text.plain_text()),
            Some("Could not answer the request: server refused the answer".to_string())
        );
    }

    #[test]
    fn b34_reason_names_hidden_characters_and_keeps_words_in_order() {
        let mut entry = row("command", "cargo test");
        entry.reason = Some("keep \u{202E}this\u{200B} order".to_string());
        let record = entry.pending.clone().expect("record");
        let card = ApprovalCard::build(inputs(&entry, &record));
        let reason = card.reason.expect("reason");
        assert_eq!(
            reason.parts,
            vec![
                ApprovalTextPart::Plain("keep ".to_string()),
                ApprovalTextPart::Named("U+202E".to_string()),
                ApprovalTextPart::Plain("this".to_string()),
                ApprovalTextPart::Named("U+200B".to_string()),
                ApprovalTextPart::Plain(" order".to_string()),
            ]
        );
    }

    fn press_request(request_id: &str, decision: ApprovalDecision) -> ApprovalPressRequest {
        ApprovalPressRequest {
            thread_id: "t1".to_string(),
            request_id: request_id.to_string(),
            decision,
            click_count: 1,
            has_state_operate: true,
            live_answer: true,
            connection_ready: true,
        }
    }

    #[test]
    fn b6_b7_b8_b12_press_sends_one_call_and_disables_both_actions() {
        let mut answers = ApprovalAnswers::new();
        let mut port = StandInPort::ok();
        let mut ids = 0u32;
        let mut next = || {
            ids += 1;
            Ok(format!("command-{ids}"))
        };
        let first = answers.press(
            &press_request("r1", ApprovalDecision::Approve),
            &mut next,
            &mut port,
        );
        assert_eq!(
            first,
            ApprovalPressOutcome::Started(ApprovalDecision::Approve)
        );
        assert_eq!(port.calls.len(), 1);
        let call = port.calls.first().expect("call");
        assert_eq!(call.command_id, "command-1");
        assert_eq!(call.input.thread_id, "t1");
        assert_eq!(call.input.request_id, "r1");
        assert_eq!(call.input.decision, ApprovalDecision::Approve);
        let again = answers.press(
            &press_request("r1", ApprovalDecision::Decline),
            &mut next,
            &mut port,
        );
        assert_eq!(again, ApprovalPressOutcome::Ignored);
        assert_eq!(port.calls.len(), 1);
        let double = answers.press(
            &press_request("r2", ApprovalDecision::Approve),
            &mut next,
            &mut port,
        );
        assert!(matches!(double, ApprovalPressOutcome::Started(_)));
        assert_eq!(port.calls.len(), 2);
        let mut second = press_request("r3", ApprovalDecision::Approve);
        second.click_count = 2;
        assert_eq!(
            answers.press(&second, &mut next, &mut port),
            ApprovalPressOutcome::Ignored
        );
        assert_eq!(port.calls.len(), 2);
    }

    #[test]
    fn b6_e10_no_scope_and_connection_down_do_not_send() {
        let mut answers = ApprovalAnswers::new();
        let mut port = StandInPort::ok();
        let mut next = || Ok("command-1".to_string());
        let mut no_scope = press_request("r1", ApprovalDecision::Approve);
        no_scope.has_state_operate = false;
        assert_eq!(
            answers.press(&no_scope, &mut next, &mut port),
            ApprovalPressOutcome::Ignored
        );
        let mut connection_down = press_request("r1", ApprovalDecision::Approve);
        connection_down.connection_ready = false;
        assert_eq!(
            answers.press(&connection_down, &mut next, &mut port),
            ApprovalPressOutcome::Failed(APPROVAL_CONNECTION_NOT_READY_REASON.to_string())
        );
        assert_eq!(port.calls.len(), 0);
        assert_eq!(
            answers.failed_reason("r1"),
            Some(APPROVAL_CONNECTION_NOT_READY_REASON)
        );
    }

    #[test]
    fn b35_immediate_error_keeps_actions_and_manual_retry_works() {
        let mut answers = ApprovalAnswers::new();
        let mut port = StandInPort::ok();
        let mut next = || Ok("command-1".to_string());
        answers.observe_pending("t1", &["r1".to_string()]);
        port.result = Err("server refused the answer".to_string());
        let outcome = answers.press(
            &press_request("r1", ApprovalDecision::Approve),
            &mut next,
            &mut port,
        );
        assert_eq!(
            outcome,
            ApprovalPressOutcome::Failed("server refused the answer".to_string())
        );
        assert_eq!(port.calls.len(), 1);
        assert!(!answers.is_running("r1"));
        assert_eq!(
            answers.failed_reason("r1"),
            Some("server refused the answer")
        );
        port.result = Ok(());
        let retry = answers.press(
            &press_request("r1", ApprovalDecision::Approve),
            &mut next,
            &mut port,
        );
        assert_eq!(
            retry,
            ApprovalPressOutcome::Started(ApprovalDecision::Approve)
        );
        assert_eq!(port.calls.len(), 2);
    }

    #[test]
    fn b11_b18_b35_end_before_reply_clears_without_notice_and_after_reply_fails() {
        let mut answers = ApprovalAnswers::new();
        let mut port = StandInPort::ok();
        let mut next = || Ok("command-1".to_string());
        answers.observe_pending("t1", &["r1".to_string()]);
        answers.press(
            &press_request("r1", ApprovalDecision::Approve),
            &mut next,
            &mut port,
        );
        answers.observe_pending("t1", &[]);
        assert!(!answers.is_running("r1"));
        assert_eq!(
            answers.finish("command-1", Err(ApprovalAnswerError::RequestEnded)),
            ApprovalFinishOutcome::Ignored
        );
        assert_eq!(answers.failed_reason("r1"), None);

        let mut ids = 1u32;
        let mut next = || {
            ids += 1;
            Ok(format!("command-{ids}"))
        };
        answers.observe_pending("t1", &["r2".to_string()]);
        answers.press(
            &press_request("r2", ApprovalDecision::Decline),
            &mut next,
            &mut port,
        );
        assert_eq!(
            answers.finish(
                "command-2",
                Err(ApprovalAnswerError::Message("server refused".to_string()))
            ),
            ApprovalFinishOutcome::Failed {
                request_id: "r2".to_string(),
                reason: "server refused".to_string(),
            }
        );
        assert_eq!(answers.failed_reason("r2"), Some("server refused"));
        answers.observe_pending("t1", &[]);
        assert_eq!(answers.failed_reason("r2"), None);
    }

    #[test]
    fn b12_one_answer_changes_no_other_request() {
        let mut answers = ApprovalAnswers::new();
        let mut port = StandInPort::ok();
        let mut next = || Ok("command-1".to_string());
        answers.press(
            &press_request("r1", ApprovalDecision::Approve),
            &mut next,
            &mut port,
        );
        assert!(answers.running("r1").is_some());
        assert!(answers.running("r2").is_none());
        assert!(!answers.is_running("r2"));
    }

    #[test]
    fn b6_e7_scope_denied_tag_shows_missing_right_words() {
        use raktar_wire::ErrorPayload;

        let denied = ClientError::server(ErrorPayload::new(
            ErrorTag::ScopeDenied,
            "the session lacks the right",
        ));
        assert_eq!(
            answer_failure(&denied),
            ApprovalAnswerError::Message(APPROVAL_MISSING_RIGHT_REASON.to_string())
        );
        let other = ClientError::server(ErrorPayload::new(
            ErrorTag::NotFound,
            "the request is not found",
        ));
        assert_eq!(
            answer_failure(&other),
            ApprovalAnswerError::Message("the request is not found".to_string())
        );
    }

    fn server_error(reason: &str, message: &str) -> ClientError {
        use raktar_wire::ErrorPayload;

        let mut details = serde_json::Map::new();
        details.insert(
            "reason".to_string(),
            serde_json::Value::String(reason.to_string()),
        );
        ClientError::server(ErrorPayload::new(ErrorTag::Conflict, message).with_details(details))
    }

    #[test]
    fn e1_e2_e3_e7_answer_failure_matches_typed_reasons_and_unknown_reason() {
        assert_eq!(
            answer_failure(&server_error(
                "unknown-request",
                "the approval request was not found"
            )),
            ApprovalAnswerError::UnknownRequest
        );
        assert_eq!(
            answer_failure(&server_error(
                "request-ended",
                "the approval request has ended"
            )),
            ApprovalAnswerError::RequestEnded
        );
        assert_eq!(
            answer_failure(&server_error(
                "request-unavailable",
                "the approval request has no live answer path"
            )),
            ApprovalAnswerError::RequestUnavailable
        );
        assert_eq!(
            answer_failure(&server_error("future-reason", "the server said no")),
            ApprovalAnswerError::Message("the server said no".to_string())
        );
    }

    #[test]
    fn e2_request_ended_holds_actions_before_update_and_clears_after_update() {
        let mut answers = ApprovalAnswers::new();
        let mut port = StandInPort::ok();
        let mut next = || Ok("command-1".to_string());
        answers.observe_pending("t1", &["r1".to_string()]);
        answers.press(
            &press_request("r1", ApprovalDecision::Approve),
            &mut next,
            &mut port,
        );
        assert_eq!(
            answers.finish("command-1", Err(ApprovalAnswerError::RequestEnded)),
            ApprovalFinishOutcome::Held {
                request_id: "r1".to_string()
            }
        );
        assert!(answers.is_running("r1"));
        assert_eq!(answers.failed_reason("r1"), None);
        let entry = row("command", "cargo test");
        let record = entry.pending.clone().expect("record");
        let mut inputs = inputs(&entry, &record);
        inputs.running_answer = answers.running("r1");
        let card = ApprovalCard::build(inputs);
        assert!(!card.approve_enabled && !card.decline_enabled);
        answers.observe_pending("t1", &[]);
        assert!(!answers.is_running("r1"));
        assert_eq!(answers.failed_reason("r1"), None);

        let mut later = ApprovalAnswers::new();
        let mut next = || Ok("command-2".to_string());
        later.observe_pending("t1", &["r1".to_string()]);
        later.press(
            &press_request("r1", ApprovalDecision::Decline),
            &mut next,
            &mut port,
        );
        later.observe_pending("t1", &[]);
        assert_eq!(
            later.finish("command-2", Err(ApprovalAnswerError::RequestEnded)),
            ApprovalFinishOutcome::Ignored
        );
        assert!(!later.is_running("r1"));
        assert_eq!(later.failed_reason("r1"), None);
    }

    #[test]
    fn e3_request_unavailable_shows_stale_notice_and_hides_actions() {
        let mut answers = ApprovalAnswers::new();
        let mut port = StandInPort::ok();
        let mut next = || Ok("command-1".to_string());
        answers.observe_pending("t1", &["r1".to_string()]);
        answers.press(
            &press_request("r1", ApprovalDecision::Approve),
            &mut next,
            &mut port,
        );
        assert_eq!(
            answers.finish("command-1", Err(ApprovalAnswerError::RequestUnavailable)),
            ApprovalFinishOutcome::Stale {
                request_id: "r1".to_string()
            }
        );
        let entry = row("command", "cargo test");
        let record = entry.pending.clone().expect("record");
        let mut inputs = inputs(&entry, &record);
        inputs.answer_unavailable = answers.answer_unavailable("r1");
        inputs.running_answer = answers.running("r1");
        let card = ApprovalCard::build(inputs);
        assert_eq!(card.stale_notice, Some(APPROVAL_STALE_NOTICE));
        assert!(!card.actions_visible && !card.approve_enabled && !card.decline_enabled);
        assert!(card.answer_error.is_none());
    }

    #[test]
    fn e1_unknown_request_shows_plain_words_and_keeps_actions() {
        let mut answers = ApprovalAnswers::new();
        let mut port = StandInPort::ok();
        let mut next = || Ok("command-1".to_string());
        answers.observe_pending("t1", &["r1".to_string()]);
        answers.press(
            &press_request("r1", ApprovalDecision::Approve),
            &mut next,
            &mut port,
        );
        let outcome = answers.finish("command-1", Err(ApprovalAnswerError::UnknownRequest));
        assert_eq!(
            outcome,
            ApprovalFinishOutcome::Failed {
                request_id: "r1".to_string(),
                reason: APPROVAL_UNKNOWN_REQUEST_REASON.to_string(),
            }
        );
        assert_eq!(
            answers.failed_reason("r1"),
            Some(APPROVAL_UNKNOWN_REQUEST_REASON)
        );
        let entry = row("command", "cargo test");
        let record = entry.pending.clone().expect("record");
        let mut inputs = inputs(&entry, &record);
        inputs.failed_answer = answers.failed_reason("r1");
        let card = ApprovalCard::build(inputs);
        assert!(card.approve_enabled && card.decline_enabled);
        assert_eq!(
            card.answer_error.map(|text| text.plain_text()),
            Some(format!(
                "Could not answer the request: {APPROVAL_UNKNOWN_REQUEST_REASON}"
            ))
        );
    }

    #[test]
    fn e7_unknown_reason_uses_server_text_with_visible_names() {
        let error = server_error("future-reason", "stop \u{202E}now");
        let reason = match answer_failure(&error) {
            ApprovalAnswerError::Message(text) => text,
            _ => String::new(),
        };
        let entry = row("command", "cargo test");
        let record = entry.pending.clone().expect("record");
        let mut inputs = inputs(&entry, &record);
        inputs.failed_answer = Some(&reason);
        let card = ApprovalCard::build(inputs);
        let answer_error = card.answer_error.expect("error");
        assert!(answer_error.plain_text().contains("stop "));
        assert!(
            answer_error
                .parts
                .iter()
                .any(|part| { matches!(part, ApprovalTextPart::Named(name) if name == "U+202E") })
        );
    }
}
