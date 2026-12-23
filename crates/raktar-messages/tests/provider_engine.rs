use raktar_messages::{
    ApprovalDecision, FailureItem, PermissionMode, RequestAnswer, RequestAnswerReply,
    TurnStartReply, TurnStartRequest, TurnStopReply, TurnStopRequest, WorkStyle, from_text,
    to_text,
};

fn sample_turn_start() -> TurnStartRequest {
    TurnStartRequest {
        thread_id: "thread-1".to_string(),
        run_id: "run-1".to_string(),
        attempt_id: "attempt-1".to_string(),
        configured_provider: "local-acp".to_string(),
        user_message: "Hello".to_string(),
        model: "default".to_string(),
        permission_mode: PermissionMode::AcceptEdits,
        work_style: WorkStyle::PlanOnly,
        folder: "/workspace".to_string(),
    }
}

#[test]
fn turn_start_round_trip() {
    let request = sample_turn_start();
    let text = to_text(&request).expect("write");
    assert_eq!(from_text::<TurnStartRequest>(&text).expect("read"), request);
    let reply = TurnStartReply::Accepted {
        turn_id: "turn-1".to_string(),
        conversation_id: "conversation-1".to_string(),
    };
    let text = to_text(&reply).expect("write reply");
    assert_eq!(
        from_text::<TurnStartReply>(&text).expect("read reply"),
        reply
    );
}

#[test]
fn turn_exchange_round_trips() {
    let stop = TurnStopRequest {
        thread_id: "thread-1".to_string(),
        conversation_id: "conversation-1".to_string(),
        turn_id: "turn-1".to_string(),
    };
    let text = to_text(&stop).expect("write stop");
    assert_eq!(
        from_text::<TurnStopRequest>(&text).expect("read stop"),
        stop
    );
    let error = FailureItem {
        tag: "stop-timeout".to_string(),
        code: Some("-32603".to_string()),
        message: "stop timeout".to_string(),
    };
    let reply = TurnStopReply::Failed {
        error: error.clone(),
    };
    let text = to_text(&reply).expect("write stop reply");
    assert_eq!(
        from_text::<TurnStopReply>(&text).expect("read stop reply"),
        reply
    );
    let answer = RequestAnswer {
        request_id: "worker-1-request-1".to_string(),
        decision: ApprovalDecision::Decline,
    };
    let text = to_text(&answer).expect("write answer");
    assert_eq!(
        from_text::<RequestAnswer>(&text).expect("read answer"),
        answer
    );
    let answer_reply = RequestAnswerReply::Failed { error };
    let text = to_text(&answer_reply).expect("write answer reply");
    assert_eq!(
        from_text::<RequestAnswerReply>(&text).expect("read answer reply"),
        answer_reply
    );
}
