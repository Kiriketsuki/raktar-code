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
        run_id: Some("r1".to_string()),
        request_id: "r1".to_string(),
        kind: kind.to_string(),
        detail: detail.to_string(),
        paths_unknown: false,
        reason: None,
        status: APPROVAL_ROW_STATUS_WAITING.to_string(),
        approval_decision: None,
        tool_item_id: None,
        pending: Some(PendingApprovalRequest {
            request_id: "r1".to_string(),
            kind: kind.to_string(),
            answer_state: APPROVAL_ANSWER_LIVE.to_string(),
            reason: None,
        }),
    }
}

fn inputs<'a>(row: &'a ApprovalRow, record: &'a PendingApprovalRequest) -> ApprovalCardInputs<'a> {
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
fn b7_a3_accepted_answer_reply_first_holds_actions_until_update() {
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
        answers.finish("command-1", Ok(())),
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
}

#[test]
fn b7_a3_accepted_answer_update_first_ignores_the_reply() {
    let mut answers = ApprovalAnswers::new();
    let mut port = StandInPort::ok();
    let mut next = || Ok("command-1".to_string());
    answers.observe_pending("t1", &["r1".to_string()]);
    answers.press(
        &press_request("r1", ApprovalDecision::Decline),
        &mut next,
        &mut port,
    );
    answers.observe_pending("t1", &[]);
    assert_eq!(
        answers.finish("command-1", Ok(())),
        ApprovalFinishOutcome::Ignored
    );
    assert!(!answers.is_running("r1"));
    assert_eq!(answers.failed_reason("r1"), None);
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

#[test]
fn b16_approval_row_is_declined_matches_only_decline_decision() {
    let mut entry = row("command", "cargo test");
    assert!(!entry.is_declined());
    entry.approval_decision = Some("approve".to_string());
    assert!(!entry.is_declined());
    entry.approval_decision = Some(APPROVAL_DECISION_DECLINE.to_string());
    assert!(entry.is_declined());
}

#[test]
fn b4_b21_blank_reasons_are_treated_as_absent() {
    for blank in ["", "   \t\n "] {
        let mut entry = row("command", "cargo test");
        entry.reason = Some(blank.to_string());
        assert_eq!(ApprovalCard::reason_source(&entry), None);
        let record = entry.pending.clone().expect("record");
        let card = ApprovalCard::build(inputs(&entry, &record));
        assert_eq!(card.reason, None);
    }
}

#[test]
fn b4_pending_reason_is_fallback_and_row_reason_wins() {
    let mut entry = row("command", "cargo test");
    if let Some(pending) = entry.pending.as_mut() {
        pending.reason = Some("from pending".to_string());
    }
    let record = entry.pending.clone().expect("record");
    assert_eq!(ApprovalCard::reason_source(&entry), Some("from pending"));
    let card = ApprovalCard::build(inputs(&entry, &record));
    assert_eq!(
        card.reason.as_ref().map(|text| text.plain_text()),
        Some("from pending".to_string())
    );

    entry.reason = Some("   \n".to_string());
    assert_eq!(ApprovalCard::reason_source(&entry), Some("from pending"));

    entry.reason = Some("from row".to_string());
    assert_eq!(ApprovalCard::reason_source(&entry), Some("from row"));
    let card = ApprovalCard::build(inputs(&entry, &record));
    assert_eq!(
        card.reason.as_ref().map(|text| text.plain_text()),
        Some("from row".to_string())
    );
}

#[test]
fn b5_b6_can_answer_matches_build_without_parsing_text() {
    let mut entry = row("command", "cargo test");
    entry.reason = Some("a reason".to_string());
    let live_record = entry.pending.clone().expect("record");
    let mut stale_record = live_record.clone();
    stale_record.answer_state = "unavailable".to_string();
    let mut ended_row = entry.clone();
    ended_row.status = "completed".to_string();

    let cases = [
        inputs(&entry, &live_record),
        inputs(&entry, &stale_record),
        inputs(&ended_row, &live_record),
        ApprovalCardInputs {
            has_state_operate: false,
            ..inputs(&entry, &live_record)
        },
        ApprovalCardInputs {
            answer_unavailable: true,
            ..inputs(&entry, &live_record)
        },
        ApprovalCardInputs {
            running_answer: Some(ApprovalDecision::Approve),
            ..inputs(&entry, &live_record)
        },
        ApprovalCardInputs {
            connection_ready: false,
            ..inputs(&entry, &live_record)
        },
    ];

    for case in cases {
        crate::approval_text::reset_parse_count();
        let can = ApprovalCard::can_answer(&case);
        assert_eq!(crate::approval_text::parse_count(), 0);
        let card = ApprovalCard::build(case);
        assert_eq!(can, card.actions_visible && card.approve_enabled);
    }
}

#[test]
fn b34_debug_redacts_detail_and_reason_across_approval_types() {
    let detail_secret = "detail-secret-659";
    let reason_secret = "reason-secret-659";
    let mut entry = row("command", detail_secret);
    entry.reason = Some(reason_secret.to_string());
    if let Some(pending) = entry.pending.as_mut() {
        pending.reason = Some(reason_secret.to_string());
    }
    let record = entry.pending.clone().expect("record");
    let input = inputs(&entry, &record);
    let record_debug = format!("{record:?}");
    let row_debug = format!("{entry:?}");
    let input_debug = format!("{input:?}");
    let card = ApprovalCard::build(input);
    let card_debug = format!("{card:?}");
    let stamp = crate::control_look::ApprovalActionStamp {
        item_id: entry.item_id.clone(),
        request_id: entry.request_id.clone(),
        kind_word: card.kind_word,
        detail: detail_secret.to_string(),
        reason: Some(reason_secret.to_string()),
    };
    let stamp_debug = format!("{stamp:?}");

    for text in [
        record_debug,
        row_debug,
        input_debug,
        card_debug,
        stamp_debug,
    ] {
        assert!(!text.contains(detail_secret));
        assert!(!text.contains(reason_secret));
    }
}
