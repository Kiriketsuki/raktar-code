use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use super::cases::{Case, Marks, Message};
use super::pipe::{MemoryReader, PipeEnd, write_line};

#[derive(Debug, Clone)]
pub struct RequestInstruction {
    pub expect: String,
    pub card: Option<Value>,
}

pub async fn run_peer(
    mut peer: PipeEnd,
    case: Case,
    marks: Marks,
    instructions: mpsc::UnboundedSender<RequestInstruction>,
    mut turn_ended: mpsc::UnboundedReceiver<()>,
    turn_done: mpsc::UnboundedSender<()>,
    close: oneshot::Receiver<()>,
) -> Result<(), String> {
    let mut turn_index = 0_usize;
    let mut request_counter = 0_usize;
    while let Some(line) = peer.reader.next_line().await {
        let Some((method, id)) = parse_request(&line) else {
            continue;
        };
        match method.as_str() {
            "initialize" => reply_initialize(&mut peer, &id).await?,
            "session/new" => reply_session_new(&mut peer, &id, &marks).await?,
            "session/prompt" => {
                let Some(turn) = case.turns.get(turn_index).cloned() else {
                    return Err(format!("extra prompt for turn {turn_index}"));
                };
                turn_index += 1;
                handle_prompt(
                    &mut peer,
                    &id,
                    &marks,
                    turn,
                    &instructions,
                    &mut request_counter,
                    &mut turn_ended,
                )
                .await?;
                let _ = turn_done.send(());
                if turn_index == case.turns.len() {
                    let _ = close.await;
                    return Ok(());
                }
            }
            other => reply_unknown(&mut peer, &id, other).await?,
        }
    }
    Err("client closed the connection before the last turn".to_owned())
}

fn parse_request(line: &str) -> Option<(String, Value)> {
    let value = serde_json::from_str::<Value>(line).ok()?;
    let method = value.get("method").and_then(Value::as_str)?.to_owned();
    let id = value.get("id").cloned()?;
    Some((method, id))
}

async fn reply_initialize(peer: &mut PipeEnd, id: &Value) -> Result<(), String> {
    let reply = reply_result(
        id,
        json!({
            "protocolVersion": 1,
            "agentCapabilities": {},
            "agentInfo": {"name": "case-agent", "version": "1.0.0"},
        }),
    );
    write_json(peer, &reply).await
}

async fn reply_session_new(peer: &mut PipeEnd, id: &Value, marks: &Marks) -> Result<(), String> {
    let reply = reply_result(id, json!({"sessionId": marks.session()}));
    write_json(peer, &reply).await
}

async fn reply_unknown(peer: &mut PipeEnd, id: &Value, method: &str) -> Result<(), String> {
    let reply = json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": -32601, "message": format!("unknown method {method}")},
    });
    write_json(peer, &reply.to_string()).await
}

async fn handle_prompt(
    peer: &mut PipeEnd,
    id: &Value,
    marks: &Marks,
    turn: super::cases::Turn,
    instructions: &mpsc::UnboundedSender<RequestInstruction>,
    request_counter: &mut usize,
    turn_ended: &mut mpsc::UnboundedReceiver<()>,
) -> Result<(), String> {
    send_messages(peer, marks, &turn.messages, instructions, request_counter).await?;
    let reply = reply_result(id, json!({"stopReason": "end_turn"}));
    write_json(peer, &reply).await?;
    turn_ended
        .recv()
        .await
        .ok_or_else(|| "client closed before the turn handshake".to_owned())?;
    send_messages(peer, marks, &turn.after, instructions, request_counter).await?;
    send_barrier(peer, marks, request_counter).await
}

async fn send_barrier(
    peer: &mut PipeEnd,
    marks: &Marks,
    request_counter: &mut usize,
) -> Result<(), String> {
    let request_id = format!("case-barrier-{}", *request_counter);
    *request_counter += 1;
    let params = json!({
        "sessionId": marks.session(),
        "toolCall": {"toolCallId": "case-barrier", "title": "Barrier", "kind": "read"},
        "options": [
            {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
            {"optionId": "reject", "name": "Reject", "kind": "reject_once"},
        ],
    });
    let line = json!({
        "jsonrpc": "2.0",
        "id": request_id,
        "method": "session/request_permission",
        "params": params.clone(),
    });
    write_json(peer, &line.to_string()).await?;
    let response = read_response(&mut peer.reader, &request_id).await?;
    check_response(&response, "cancelled", &params)
}

async fn send_messages(
    peer: &mut PipeEnd,
    marks: &Marks,
    messages: &[Message],
    instructions: &mpsc::UnboundedSender<RequestInstruction>,
    request_counter: &mut usize,
) -> Result<(), String> {
    for message in messages {
        let copies = message.times.unwrap_or(1);
        for copy in 1..=copies {
            let mut params = message.params.clone();
            super::cases::replace_value(&mut params, marks, copy);
            match message.method.as_str() {
                "session/update" => {
                    let line = json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": params,
                    });
                    write_json(peer, &line.to_string()).await?;
                }
                "session/request_permission" => {
                    send_permission(peer, message, params, instructions, request_counter).await?;
                }
                other => return Err(format!("unknown message method {other}")),
            }
        }
    }
    Ok(())
}

async fn send_permission(
    peer: &mut PipeEnd,
    message: &Message,
    params: Value,
    instructions: &mpsc::UnboundedSender<RequestInstruction>,
    request_counter: &mut usize,
) -> Result<(), String> {
    let expect = message
        .expect
        .as_deref()
        .ok_or_else(|| "request has no expect value".to_owned())?;
    if !matches!(expect, "ask" | "pass" | "cancelled" | "error") {
        return Err(format!("unknown expect {expect}"));
    }
    if matches!(expect, "ask" | "pass") {
        instructions
            .send(RequestInstruction {
                expect: expect.to_owned(),
                card: message.card.clone(),
            })
            .map_err(|_| "client closed the instruction channel".to_owned())?;
    }
    let request_id = format!("case-request-{}", *request_counter);
    *request_counter += 1;
    let line = json!({
        "jsonrpc": "2.0",
        "id": request_id,
        "method": "session/request_permission",
        "params": params.clone(),
    });
    write_json(peer, &line.to_string()).await?;
    let response = read_response(&mut peer.reader, &request_id).await?;
    check_response(&response, expect, &params)
}

async fn read_response(reader: &mut MemoryReader, request_id: &str) -> Result<Value, String> {
    loop {
        let line = reader
            .next_line()
            .await
            .ok_or_else(|| "client closed the connection".to_owned())?;
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let matches_id = value.get("id").and_then(Value::as_str) == Some(request_id);
        if matches_id && value.get("method").is_none() {
            return Ok(value);
        }
    }
}

fn check_response(response: &Value, expect: &str, params: &Value) -> Result<(), String> {
    let has_error = response.get("error").is_some();
    if expect == "error" {
        if has_error {
            return Ok(());
        }
        return Err(format!("expected an error response, got {response}"));
    }
    if has_error {
        return Err(format!("expected {expect}, got error {response}"));
    }
    let outcome = response
        .pointer("/result/outcome")
        .ok_or_else(|| format!("response has no outcome: {response}"))?;
    let kind = outcome
        .get("outcome")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("outcome has no kind: {response}"))?;
    match expect {
        "ask" | "pass" => {
            if kind != "selected" {
                return Err(format!("expected a selected allow, got {response}"));
            }
            let option_id = outcome
                .get("optionId")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("selected outcome has no optionId: {response}"))?;
            let option_kind = option_kind(params, option_id)
                .ok_or_else(|| format!("selected option {option_id:?} is not in the request"))?;
            if !matches!(option_kind.as_str(), "allow_once" | "allow_always") {
                return Err(format!("selected option kind is {option_kind}"));
            }
        }
        "cancelled" => {
            if kind != "cancelled" {
                return Err(format!("expected a cancelled outcome, got {response}"));
            }
        }
        other => return Err(format!("unknown expect {other}")),
    }
    Ok(())
}

fn option_kind(params: &Value, option_id: &str) -> Option<String> {
    params
        .get("options")?
        .as_array()?
        .iter()
        .find(|option| option.get("optionId").and_then(Value::as_str) == Some(option_id))?
        .get("kind")?
        .as_str()
        .map(str::to_owned)
}

fn reply_result(id: &Value, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

async fn write_json(peer: &mut PipeEnd, line: &str) -> Result<(), String> {
    write_line(&mut peer.writer, line)
        .await
        .map_err(|error| format!("write agent line: {error}"))
}
