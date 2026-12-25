mod support;

use std::path::Path;

use raktar_provider_acp::{
    AcpOptions, ApprovalDecision, ApprovalRequest, MAX_AGENT_LINE_BYTES, PermissionMode, TurnEvent,
    TurnRequest, TurnStatus, WorkStyle,
};
use serde_json::{Value, json};

use support::transport::{PipeEnd, run_raw_scenario, write_line};

const SESSION_ID: &str = "native-reason";
const TOOL_CALL_ID: &str = "call-reason-1";
const ALLOW_OPTION_ID: &str = "allow-1";
const INIT_REPLY_TEMPLATE: &str = r#"{"jsonrpc":"2.0","id":__ID__,"result":{"protocolVersion":1,"agentCapabilities":{},"agentInfo":{"name":"raw-agent","version":"1.0.0"}}}"#;
const NORMAL_REASON: &str = "Need to run the test suite before the edit.";
const DESCRIPTION_REASON: &str = "Verify the build in this folder.";
const INPUT_REASON: &str = "Check the current test output.";
const UPDATE_REASON: &str = "Carried from the earlier tool call.";

fn normal_turn() -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: "model".to_owned(),
        permission_mode: PermissionMode::AskFirst,
        work_style: WorkStyle::Normal,
    }
}

fn permission_options() -> Value {
    json!([{
        "optionId": ALLOW_OPTION_ID,
        "name": "Allow once",
        "kind": "allow_once",
    }])
}

fn raw_permission_message(params: Value) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": "perm-1",
        "method": "session/request_permission",
        "params": params,
    })
    .to_string()
}

fn raw_tool_call_message(update: Value) -> String {
    json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {
            "sessionId": SESSION_ID,
            "update": update,
        },
    })
    .to_string()
}

async fn run_raw_permission_peer(mut peer: PipeEnd, messages: Vec<String>) {
    while let Some(line) = peer.reader.next_line().await {
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let (Some(method), Some(id)) = (value["method"].as_str(), value.get("id")) else {
            continue;
        };
        let reply = match method {
            "initialize" => INIT_REPLY_TEMPLATE.replace("__ID__", &id.to_string()),
            "session/new" => {
                format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{{"sessionId":"{SESSION_ID}"}}}}"#)
            }
            "session/prompt" => {
                for message in &messages {
                    write_line(&mut peer.writer, message).await.expect("write");
                }
                while let Some(next) = peer.reader.next_line().await {
                    let is_reply = serde_json::from_str::<Value>(&next)
                        .is_ok_and(|item| item.get("method").is_none());
                    if is_reply {
                        break;
                    }
                }
                format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{{"stopReason":"end_turn"}}}}"#)
            }
            _ => continue,
        };
        write_line(&mut peer.writer, &reply).await.expect("write");
    }
}

fn run_permission_turn(messages: Vec<String>) -> ApprovalRequest {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
    let events = run_raw_scenario(
        move |peer| run_raw_permission_peer(peer, messages),
        AcpOptions::default(),
        async move |connection| {
            let mut conn = connection.expect("connection");
            let _init = conn.initialize().await.expect("initialize");
            let _session = conn.open_session(&folder).await.expect("session");
            conn.start_turn(normal_turn()).await.expect("start turn");
            support::timeout::with_timeout(async {
                let mut events = Vec::new();
                loop {
                    let event = conn.next_turn_event().await.expect("turn event");
                    if let TurnEvent::ApprovalRequest(request) = &event {
                        conn.answer_approval(&request.request_id, ApprovalDecision::Approve)
                            .expect("approve");
                    }
                    let done = matches!(event, TurnEvent::End(_));
                    events.push(event);
                    if done {
                        return events;
                    }
                }
            })
            .await
        },
    );
    let end_status = events.iter().find_map(|event| match event {
        TurnEvent::End(end) => Some(end.status),
        _ => None,
    });
    assert_eq!(end_status, Some(TurnStatus::Completed));
    events
        .into_iter()
        .find_map(|event| match event {
            TurnEvent::ApprovalRequest(request) => Some(request),
            _ => None,
        })
        .expect("approval request")
}

#[test]
// Spec 12 B4: extracts the normal reason from permission params, tool call and input.
fn spec12_b4_extracts_normal_reason_from_permission_ask() {
    let from_params = run_permission_turn(vec![raw_permission_message(json!({
        "sessionId": SESSION_ID,
        "reason": NORMAL_REASON,
        "toolCall": {
            "toolCallId": TOOL_CALL_ID,
            "title": "Run tests",
            "kind": "execute",
            "rawInput": {"command": "cargo test"},
        },
        "options": permission_options(),
    }))]);
    assert_eq!(from_params.reason.as_deref(), Some(NORMAL_REASON));

    let from_description = run_permission_turn(vec![raw_permission_message(json!({
        "sessionId": SESSION_ID,
        "description": DESCRIPTION_REASON,
        "toolCall": {
            "toolCallId": TOOL_CALL_ID,
            "kind": "execute",
            "rawInput": {"command": "cargo test"},
        },
        "options": permission_options(),
    }))]);
    assert_eq!(from_description.reason.as_deref(), Some(DESCRIPTION_REASON));

    let from_tool_call = run_permission_turn(vec![raw_permission_message(json!({
        "sessionId": SESSION_ID,
        "toolCall": {
            "toolCallId": TOOL_CALL_ID,
            "kind": "execute",
            "reason": NORMAL_REASON,
            "rawInput": {"command": "cargo test"},
        },
        "options": permission_options(),
    }))]);
    assert_eq!(from_tool_call.reason.as_deref(), Some(NORMAL_REASON));

    let from_input = run_permission_turn(vec![raw_permission_message(json!({
        "sessionId": SESSION_ID,
        "toolCall": {
            "toolCallId": TOOL_CALL_ID,
            "kind": "execute",
            "rawInput": {"command": "cargo test", "reason": INPUT_REASON},
        },
        "options": permission_options(),
    }))]);
    assert_eq!(from_input.reason.as_deref(), Some(INPUT_REASON));
}

#[test]
// Spec 12 B4 and spec 05 B193: inherits input reason from an earlier update of the call.
fn spec12_b4_b193_inherits_reason_from_earlier_tool_call_update() {
    let messages = vec![
        raw_tool_call_message(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": TOOL_CALL_ID,
            "kind": "execute",
            "rawInput": {"command": "cargo test", "description": UPDATE_REASON},
        })),
        raw_permission_message(json!({
            "sessionId": SESSION_ID,
            "toolCall": {"toolCallId": TOOL_CALL_ID},
            "options": permission_options(),
        })),
    ];
    let request = run_permission_turn(messages);
    assert_eq!(request.reason.as_deref(), Some(UPDATE_REASON));
}

#[test]
// Spec 12 B19 and B21: treats an empty, blank or absent reason as None without damaging paths.
fn spec12_b19_b21_empty_and_blank_reason_are_absent() {
    let cases = [
        json!({
            "sessionId": SESSION_ID,
            "toolCall": {"toolCallId": TOOL_CALL_ID, "kind": "execute", "title": "Run"},
            "options": permission_options(),
        }),
        json!({
            "sessionId": SESSION_ID,
            "reason": "",
            "toolCall": {"toolCallId": TOOL_CALL_ID, "kind": "execute", "title": "Run"},
            "options": permission_options(),
        }),
        json!({
            "sessionId": SESSION_ID,
            "reason": "   \t\n  ",
            "toolCall": {
                "toolCallId": TOOL_CALL_ID,
                "kind": "execute",
                "reason": "   ",
                "rawInput": {"command": "cargo test", "reason": ""},
            },
            "options": permission_options(),
        }),
        json!({
            "sessionId": SESSION_ID,
            "reason": 42,
            "toolCall": {"toolCallId": TOOL_CALL_ID, "kind": "edit", "locations": [{"path": "a.rs"}]},
            "options": permission_options(),
        }),
    ];
    for params in cases {
        let request = run_permission_turn(vec![raw_permission_message(params)]);
        assert_eq!(request.reason, None);
        assert!(!request.paths_unknown);
    }
}

#[test]
// Spec 05 B112, spec 12 B19 and B21: keeps a long reason right up to the 16 MiB line bound.
fn spec05_b112_spec12_b19_b21_long_reason_at_line_bound_stays_whole() {
    let empty_line = raw_permission_message(json!({
        "sessionId": SESSION_ID,
        "reason": "",
        "toolCall": {
            "toolCallId": TOOL_CALL_ID,
            "kind": "execute",
            "rawInput": {"command": "cargo test"},
        },
        "options": permission_options(),
    }));
    let reason_len = MAX_AGENT_LINE_BYTES - empty_line.len();
    let long_reason = "r".repeat(reason_len);
    let line = raw_permission_message(json!({
        "sessionId": SESSION_ID,
        "reason": long_reason,
        "toolCall": {
            "toolCallId": TOOL_CALL_ID,
            "kind": "execute",
            "rawInput": {"command": "cargo test"},
        },
        "options": permission_options(),
    }));
    assert_eq!(line.len(), MAX_AGENT_LINE_BYTES);
    let request = run_permission_turn(vec![line]);
    let got = request.reason.expect("long reason must be kept");
    assert_eq!(got.len(), reason_len);
    assert!(got.bytes().all(|byte| byte == b'r'));
}
