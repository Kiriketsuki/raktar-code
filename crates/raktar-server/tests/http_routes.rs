mod common;

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use common::http::{request, request_with_declared_length, send_command, start_session};
use common::{TempHome, derive_token, free_loopback_port, spawn_ready_with_token, unique_secret};
use raktar_server::profile::build_environment_profile_with_display_name;
use raktar_wire::{
    COMMANDS_LABEL, CONNECTION_PASS, ENVIRONMENT_CARD_REQUEST, HISTORY_PAGE, MAX_HTTP_BODY_BYTES,
    SERVER_SETTINGS_SAVE, SESSION_START, UNKNOWN_LABEL,
};
use serde_json::{Value, json};

const HOST: &str = "127.0.0.1";
const CARD_PATH: &str = "/v1/environment/card";
const OVERSIZE_REPEAT_COUNT: usize = 3;
const CHUNK_FRAME_BYTES: usize = 64 * 1024;
const HEADER_END: &[u8] = b"\r\n\r\n";
const RAW_READ_BUFFER_BYTES: usize = 8 * 1024;
const SLOW_CLIENT_PREFIX: &[u8] = b"{\"version\":1,\"a\"";
const SLOW_CLIENT_DRAIN_BOUND: Duration = Duration::from_secs(3);

fn spawn_test_server(home: &TempHome) -> (common::ServerProcess, u16, String) {
    let port = free_loopback_port(HOST);
    let secret = unique_secret("http-secret");
    let token = derive_token(&secret);
    let process = spawn_ready_with_token(&home.path, HOST, port, &secret, &token);
    let port = process.port();
    (process, port, token)
}

fn assert_error_envelope(response: &common::http::Response, tag: &str) -> Value {
    let envelope = response.json();
    assert_eq!(envelope["version"], 1);
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["payload"]["tag"], tag);
    assert_eq!(envelope["payload"]["retryable"], tag == "unavailable");
    assert!(
        envelope["payload"]["message"]
            .as_str()
            .is_some_and(|message| !message.is_empty())
    );
    envelope
}

fn json_request(port: u16, method: &str, path: &str, body: &Value) -> common::http::Response {
    let bytes = serde_json::to_vec(body).expect("request JSON");
    request(
        port,
        method,
        path,
        &[("Content-Type", "application/json")],
        Some(&bytes),
    )
}

#[test]
fn a1_card_ready_returns_reply_envelope_and_unknown_path_suffix_is_not_found() {
    let home = TempHome::new("http-card");
    let (process, port, _token) = spawn_test_server(&home);
    let response = request(port, "GET", CARD_PATH, &[], None);
    assert_eq!(response.status, 200);
    assert_eq!(response.header("content-type"), Some("application/json"));
    let envelope = response.json();
    assert_eq!(envelope["version"], 1);
    assert_eq!(envelope["kind"], "reply");
    assert_eq!(envelope["id"], Value::Null);
    assert_eq!(envelope["name"], ENVIRONMENT_CARD_REQUEST);
    let profile = build_environment_profile_with_display_name(&home.path, None).expect("profile");
    assert_eq!(
        envelope["payload"],
        serde_json::to_value(&profile).expect("profile JSON")
    );
    for path in ["/environment/card", "/v2/environment/card"] {
        let missing = request(port, "GET", path, &[], None);
        assert_eq!(missing.status, 404, "path {path}");
        let envelope = assert_error_envelope(&missing, "not-found");
        assert_eq!(envelope["name"], UNKNOWN_LABEL);
    }
    let _ = process.finish();
}

#[test]
fn a1_malformed_json_gets_400_invalid_request() {
    let home = TempHome::new("http-version");
    let (process, port, _token) = spawn_test_server(&home);
    let malformed = request(
        port,
        "POST",
        "/v1/commands",
        &[("Content-Type", "application/json")],
        Some(b"{not json"),
    );
    assert_eq!(malformed.status, 400);
    let envelope = assert_error_envelope(&malformed, "invalid-request");
    assert_eq!(envelope["name"], COMMANDS_LABEL);
    let _ = process.finish();
}

#[test]
fn e9_wrong_version_gets_426_version_unsupported() {
    let home = TempHome::new("http-e9");
    let (process, port, _token) = spawn_test_server(&home);
    let wrong_version = json!({
        "version": 2,
        "kind": "command",
        "id": "session-1",
        "name": SESSION_START,
        "payload": {"startup_token": "token"},
    });
    let response = json_request(port, "POST", "/v1/session/start", &wrong_version);
    assert_eq!(response.status, 426);
    let envelope = assert_error_envelope(&response, "version-unsupported");
    assert_eq!(envelope["name"], SESSION_START);
    assert_eq!(envelope["payload"]["retryable"], false);
    let _ = process.finish();
}

#[test]
fn e8_body_over_limit_gets_413_payload_too_large_before_reading_it() {
    let home = TempHome::new("http-limit");
    let (process, port, _token) = spawn_test_server(&home);
    for path in ["/v1/commands", "/v1/session/start"] {
        let response = request_with_declared_length(
            port,
            "POST",
            path,
            &[("Content-Type", "application/json")],
            MAX_HTTP_BODY_BYTES + 1,
            b"{\"version\":1",
        );
        assert_eq!(response.status, 413, "path {path}");
        assert_error_envelope(&response, "payload-too-large");
    }
    let _ = process.finish();
}

#[test]
fn e8_full_body_over_limit_gets_413_payload_too_large() {
    let home = TempHome::new("http-limit-full");
    let (process, port, _token) = spawn_test_server(&home);
    let body = vec![b'a'; MAX_HTTP_BODY_BYTES + 1];
    for attempt in 0..OVERSIZE_REPEAT_COUNT {
        for path in ["/v1/commands", "/v1/session/start"] {
            let response = request(
                port,
                "POST",
                path,
                &[("Content-Type", "application/json")],
                Some(&body),
            );
            assert_eq!(response.status, 413, "attempt {attempt}, path {path}");
            assert_error_envelope(&response, "payload-too-large");
        }
    }
    let _ = process.finish();
}

#[test]
fn e2_bad_or_missing_session_token_gets_401() {
    let home = TempHome::new("http-auth");
    let (process, port, _token) = spawn_test_server(&home);
    let pass_body = serde_json::to_vec(&json!({
        "version": 1, "kind": "command", "id": "pass-1", "name": CONNECTION_PASS, "payload": {}
    }))
    .expect("pass JSON");
    for headers in [
        vec![("Content-Type", "application/json")],
        vec![
            ("Content-Type", "application/json"),
            ("Authorization", "Bearer bad-token"),
        ],
    ] {
        let response = request(port, "POST", "/v1/session/pass", &headers, Some(&pass_body));
        assert_eq!(response.status, 401);
        let envelope = assert_error_envelope(&response, "unauthenticated");
        assert_eq!(envelope["name"], CONNECTION_PASS);
    }
    let response = send_command(
        port,
        "bad-token",
        "cmd-1",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": "Desk"}),
    );
    assert_eq!(response.status, 401);
    let envelope = assert_error_envelope(&response, "unauthenticated");
    assert_eq!(envelope["id"], "cmd-1");
    assert_eq!(envelope["name"], SERVER_SETTINGS_SAVE);

    let good = start_session(port, "").json();
    assert_eq!(good["payload"]["tag"], "unauthenticated");
    let _ = process.finish();
}

#[test]
fn fixed_routes_use_operation_envelope_names() {
    let home = TempHome::new("http-fixed-names");
    let (process, port, startup_token) = spawn_test_server(&home);
    let card = request(port, "GET", CARD_PATH, &[], None).json();
    assert_eq!(card["name"], ENVIRONMENT_CARD_REQUEST);
    let started = start_session(port, &startup_token).json();
    assert_eq!(started["name"], SESSION_START);
    let bad_start = start_session(port, "").json();
    assert_eq!(bad_start["name"], SESSION_START);
    let pass = request(port, "POST", "/v1/session/pass", &[], None).json();
    assert_eq!(pass["name"], CONNECTION_PASS);
    let history = request(port, "GET", "/v1/threads/thread-1/history", &[], None).json();
    assert_eq!(history["name"], HISTORY_PAGE);
    let _ = process.finish();
}

#[test]
fn e8_chunked_body_over_limit_without_content_length_gets_413_payload_too_large() {
    let home = TempHome::new("http-limit-chunked");
    let (process, port, _token) = spawn_test_server(&home);
    let mut stream = open_http_stream(port);
    let head = format!(
        "POST /v1/commands HTTP/1.1\r\nHost: {HOST}\r\nContent-Type: application/json\r\n\
         Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(head.as_bytes())
        .expect("write chunked head");
    write_chunked_oversize_body(&mut stream, MAX_HTTP_BODY_BYTES + 1);
    let response = read_raw_response(&mut stream);
    assert_eq!(response.status, 413);
    assert_error_envelope(&response, "payload-too-large");
    let _ = process.finish();
}

#[test]
fn e8_slow_oversize_client_gets_413_within_drain_bound() {
    let home = TempHome::new("http-limit-slow");
    let (process, port, _token) = spawn_test_server(&home);
    let mut stream = open_http_stream(port);
    let declared = MAX_HTTP_BODY_BYTES + 1;
    let head = format!(
        "POST /v1/commands HTTP/1.1\r\nHost: {HOST}\r\nContent-Type: application/json\r\n\
         Content-Length: {declared}\r\nConnection: close\r\n\r\n"
    );
    let started = Instant::now();
    stream
        .write_all(head.as_bytes())
        .expect("write slow request head");
    stream
        .write_all(SLOW_CLIENT_PREFIX)
        .expect("write slow request prefix");
    let response = read_raw_response(&mut stream);
    let elapsed = started.elapsed();
    assert_eq!(response.status, 413);
    assert_error_envelope(&response, "payload-too-large");
    assert!(
        elapsed < SLOW_CLIENT_DRAIN_BOUND,
        "slow oversize client took {elapsed:?}, expected under {SLOW_CLIENT_DRAIN_BOUND:?}"
    );
    let _ = process.finish();
}

fn open_http_stream(port: u16) -> TcpStream {
    let stream = TcpStream::connect((HOST, port)).expect("connect to server");
    stream
        .set_read_timeout(Some(common::WAIT_TIMEOUT))
        .expect("read timeout");
    stream
        .set_write_timeout(Some(common::WAIT_TIMEOUT))
        .expect("write timeout");
    stream
}

fn write_is_early_close(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe
    )
}

fn write_chunked_oversize_body(stream: &mut TcpStream, total_bytes: usize) {
    let chunk_data = vec![b'a'; CHUNK_FRAME_BYTES];
    let mut remaining = total_bytes;
    while remaining > 0 {
        let len = remaining.min(CHUNK_FRAME_BYTES);
        let frame_head = format!("{len:x}\r\n");
        if let Err(error) = stream
            .write_all(frame_head.as_bytes())
            .and_then(|()| stream.write_all(&chunk_data[..len]))
            .and_then(|()| stream.write_all(b"\r\n"))
        {
            assert!(write_is_early_close(&error), "write chunk frame: {error}");
            return;
        }
        remaining -= len;
    }
    if let Err(error) = stream.write_all(b"0\r\n\r\n") {
        assert!(write_is_early_close(&error), "write chunk end: {error}");
    }
}

fn read_raw_response(stream: &mut TcpStream) -> common::http::Response {
    let mut raw = Vec::new();
    let mut buffer = [0_u8; RAW_READ_BUFFER_BYTES];
    loop {
        if raw_reply_complete(&raw) {
            return parse_raw_response(&raw);
        }
        match stream.read(&mut buffer) {
            Ok(0) => return parse_raw_response(&raw),
            Ok(count) => raw.extend_from_slice(&buffer[..count]),
            Err(error) => panic!("read response cleanly: {error}"),
        }
    }
}

fn raw_reply_complete(raw: &[u8]) -> bool {
    let Some(split) = raw
        .windows(HEADER_END.len())
        .position(|window| window == HEADER_END)
    else {
        return false;
    };
    let Ok(head) = std::str::from_utf8(&raw[..split]) else {
        return false;
    };
    let Some(length) = head.split("\r\n").find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if !name.eq_ignore_ascii_case("content-length") {
            return None;
        }
        value.trim().parse::<usize>().ok()
    }) else {
        return false;
    };
    raw.len() >= split + HEADER_END.len() + length
}

fn parse_raw_response(raw: &[u8]) -> common::http::Response {
    let split = raw
        .windows(HEADER_END.len())
        .position(|window| window == HEADER_END)
        .expect("response header terminator");
    let head = std::str::from_utf8(&raw[..split]).expect("response head UTF-8");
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
    common::http::Response {
        status,
        headers,
        body: raw[split + HEADER_END.len()..].to_vec(),
    }
}
