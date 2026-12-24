use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use raktar_wire::{CONNECTION_PASS, SESSION_START};
use serde_json::{Value, json};

use super::WAIT_TIMEOUT;

const HTTP_TIMEOUT: Duration = WAIT_TIMEOUT;
const HEADER_END: &[u8] = b"\r\n\r\n";
const READ_CHUNK_BYTES: usize = 8 * 1024;

#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("response body is JSON")
    }
}

pub fn request(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Response {
    let body = body.unwrap_or(&[]);
    let mut head = request_head(port, method, path, headers);
    if method != "GET" {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    send_raw(port, &head, body)
}

pub fn request_with_declared_length(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    declared_length: usize,
    partial_body: &[u8],
) -> Response {
    let mut head = request_head(port, method, path, headers);
    head.push_str(&format!("Content-Length: {declared_length}\r\n\r\n"));
    send_raw(port, &head, partial_body)
}

fn request_head(port: u16, method: &str, path: &str, headers: &[(&str, &str)]) -> String {
    let mut head =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head
}

fn send_raw(port: u16, head: &str, body: &[u8]) -> Response {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect to server");
    stream
        .set_read_timeout(Some(HTTP_TIMEOUT))
        .expect("read timeout");
    stream
        .set_write_timeout(Some(HTTP_TIMEOUT))
        .expect("write timeout");
    stream
        .write_all(head.as_bytes())
        .expect("write request head");
    if !body.is_empty() {
        stream.write_all(body).expect("write request body");
    }
    let raw = read_reply(&mut stream);
    parse_response(&raw)
}

fn read_reply(stream: &mut TcpStream) -> Vec<u8> {
    let mut raw = Vec::new();
    let mut chunk = [0_u8; READ_CHUNK_BYTES];
    loop {
        if reply_complete(&raw) {
            return raw;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return raw,
            Ok(count) => raw.extend_from_slice(&chunk[..count]),
            Err(error) if error.kind() == ErrorKind::ConnectionReset => return raw,
            Err(error) => panic!("read response: {error}"),
        }
    }
}

fn reply_complete(raw: &[u8]) -> bool {
    let Some(split) = raw
        .windows(HEADER_END.len())
        .position(|window| window == HEADER_END)
    else {
        return false;
    };
    let Ok(head) = std::str::from_utf8(&raw[..split]) else {
        return false;
    };
    let Some(length) = content_length(head) else {
        return false;
    };
    raw.len() >= split + HEADER_END.len() + length
}

fn content_length(head: &str) -> Option<usize> {
    head.split("\r\n").find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if !name.eq_ignore_ascii_case("content-length") {
            return None;
        }
        value.trim().parse().ok()
    })
}

fn parse_response(raw: &[u8]) -> Response {
    let split = raw
        .windows(HEADER_END.len())
        .position(|window| window == HEADER_END)
        .expect("response header terminator");
    let head = std::str::from_utf8(&raw[..split]).expect("response head is UTF-8");
    let mut lines = head.split("\r\n");
    let status_line = lines.next().expect("response status line");
    let mut parts = status_line.split_whitespace();
    assert_eq!(parts.next(), Some("HTTP/1.1"));
    let status: u16 = parts
        .next()
        .expect("response status code")
        .parse()
        .expect("numeric status code");
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
        .collect();
    Response {
        status,
        headers,
        body: raw[split + HEADER_END.len()..].to_vec(),
    }
}

pub fn envelope(kind: &str, id: Option<&str>, name: &str, payload: Value) -> Vec<u8> {
    let value = json!({
        "version": 1,
        "kind": kind,
        "id": id,
        "name": name,
        "payload": payload,
    });
    serde_json::to_vec(&value).expect("envelope JSON")
}

pub fn start_session(port: u16, startup_token: &str) -> Response {
    let body = envelope(
        "command",
        Some("session-1"),
        SESSION_START,
        json!({"startup_token": startup_token}),
    );
    request(
        port,
        "POST",
        "/v1/session/start",
        &[("Content-Type", "application/json")],
        Some(&body),
    )
}

pub fn issue_pass(port: u16, session_token: &str) -> Response {
    let body = envelope("command", Some("pass-1"), CONNECTION_PASS, json!({}));
    let authorization = format!("Bearer {session_token}");
    request(
        port,
        "POST",
        "/v1/session/pass",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", authorization.as_str()),
        ],
        Some(&body),
    )
}

pub fn send_command(
    port: u16,
    session_token: &str,
    command_id: &str,
    name: &str,
    payload: Value,
) -> Response {
    let body = envelope("command", Some(command_id), name, payload);
    let authorization = format!("Bearer {session_token}");
    request(
        port,
        "POST",
        "/v1/commands",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", authorization.as_str()),
        ],
        Some(&body),
    )
}
