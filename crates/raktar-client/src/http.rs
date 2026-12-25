//! HTTP calls of the wire protocol under `/v1/`.

use std::net::IpAddr;
use std::time::Duration;

use raktar_wire::{
    CONNECTION_PASS, ENVIRONMENT_CARD_REQUEST, Envelope, EnvelopeKind, ErrorPayload, PassReply,
    SESSION_START, SessionStartReply, SessionStartRequest, SessionToken, StartupToken,
    decode_http_reply, encode_http,
};
use reqwest::Url;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::error::ClientError;
use crate::failure::FailureReason;

const CARD_PATH: &str = "/v1/environment/card";
/// Time limit of one public environment card read. Spec 14 B156.
pub const ENVIRONMENT_CARD_TIME_LIMIT: Duration = Duration::from_secs(3);
const CARD_TIME_LIMIT_MESSAGE: &str = "the environment card request reached its time limit";
const SESSION_START_PATH: &str = "/v1/session/start";
const SESSION_PASS_PATH: &str = "/v1/session/pass";
const COMMANDS_PATH: &str = "/v1/commands";
const SESSION_START_ID: &str = "session-start";
const SESSION_PASS_ID: &str = "session-pass";
const CONTENT_TYPE_JSON: &str = "application/json";
const BEARER_PREFIX: &str = "Bearer ";
const ALLOWED_SCHEME: &str = "http";
const LOCALHOST_NAME: &str = "localhost";
const HTTP_OK: u16 = 200;

/// HTTP calls of the wire protocol.
#[derive(Clone)]
pub struct HttpClient {
    client: reqwest::Client,
    base: Url,
}

impl HttpClient {
    pub fn new(base_url: &str) -> Result<Self, ClientError> {
        let base = parse_base_url(base_url)?;
        let client = reqwest::Client::builder()
            .no_proxy()
            .http1_only()
            .build()
            .map_err(|_| ClientError::runtime("the HTTP client could not be created"))?;
        Ok(Self { client, base })
    }

    pub async fn environment_card(&self) -> Result<Value, ClientError> {
        let url = self.url(CARD_PATH)?;
        let read = async {
            let response = self.client.get(url).send().await.map_err(map_reqwest)?;
            read_response(response).await
        };
        let written = match tokio::time::timeout(ENVIRONMENT_CARD_TIME_LIMIT, read).await {
            Ok(result) => result?,
            Err(_) => {
                return Err(ClientError::transport(
                    FailureReason::TimeLimit,
                    CARD_TIME_LIMIT_MESSAGE,
                ));
            }
        };
        Ok(decode_response(written, None, ENVIRONMENT_CARD_REQUEST)?.payload)
    }

    pub async fn start_session(
        &self,
        startup_token: &StartupToken,
    ) -> Result<SessionStartReply, ClientError> {
        let payload = serde_json::to_value(SessionStartRequest {
            startup_token: startup_token.clone(),
        })
        .map_err(|_| ClientError::protocol("the request envelope could not be encoded"))?;
        let reply = self
            .call(
                SESSION_START_PATH,
                SESSION_START_ID,
                SESSION_START,
                payload,
                None,
            )
            .await?;
        parse_payload(reply)
    }

    pub async fn request_pass(
        &self,
        session_token: &SessionToken,
    ) -> Result<PassReply, ClientError> {
        let reply = self
            .call(
                SESSION_PASS_PATH,
                SESSION_PASS_ID,
                CONNECTION_PASS,
                Value::Object(Map::new()),
                Some(session_token),
            )
            .await?;
        parse_payload(reply)
    }

    pub async fn send_command(
        &self,
        session_token: &SessionToken,
        command_id: &str,
        name: &str,
        payload: Value,
    ) -> Result<Value, ClientError> {
        if command_id.is_empty() || name.is_empty() || !payload.is_object() {
            return Err(ClientError::input(
                "the command id, name and payload must be valid",
            ));
        }
        self.call(
            COMMANDS_PATH,
            command_id,
            name,
            payload,
            Some(session_token),
        )
        .await
    }

    pub(crate) fn base_url(&self) -> &Url {
        &self.base
    }

    pub(crate) async fn get_json(
        &self,
        url: Url,
        name: &str,
        bearer: Option<&SessionToken>,
    ) -> Result<Value, ClientError> {
        let mut request = self.client.get(url);
        if let Some(token) = bearer {
            request = request.header(AUTHORIZATION, bearer_header(token)?);
        }
        let response = request.send().await.map_err(map_reqwest)?;
        let written = read_response(response).await?;
        Ok(decode_response(written, None, name)?.payload)
    }

    pub(crate) async fn call(
        &self,
        path: &str,
        id: &str,
        name: &str,
        payload: Value,
        bearer: Option<&SessionToken>,
    ) -> Result<Value, ClientError> {
        let envelope = Envelope::new(EnvelopeKind::Command, Some(id.to_string()), name, payload)?;
        let body = encode_http(&envelope)?;
        let mut request = self
            .client
            .post(self.url(path)?)
            .header(CONTENT_TYPE, CONTENT_TYPE_JSON)
            .body(body);
        if let Some(token) = bearer {
            request = request.header(AUTHORIZATION, bearer_header(token)?);
        }
        let response = request.send().await.map_err(map_reqwest)?;
        let written = read_response(response).await?;
        Ok(decode_response(written, Some(id), name)?.payload)
    }

    fn url(&self, path: &str) -> Result<Url, ClientError> {
        self.base
            .join(path)
            .map_err(|_| ClientError::input("the base URL is not valid"))
    }
}

pub(crate) fn parse_base_url(base_url: &str) -> Result<Url, ClientError> {
    let invalid = || ClientError::input("the base URL must be an HTTP loopback URL");
    let url = Url::parse(base_url).map_err(|_| invalid())?;
    if url.scheme() != ALLOWED_SCHEME || !url.username().is_empty() || url.password().is_some() {
        return Err(invalid());
    }
    let host = url.host_str().ok_or_else(invalid)?;
    let loopback = host.eq_ignore_ascii_case(LOCALHOST_NAME)
        || host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback());
    if !loopback {
        return Err(invalid());
    }
    Ok(url)
}

fn bearer_header(token: &SessionToken) -> Result<HeaderValue, ClientError> {
    let text = format!("{BEARER_PREFIX}{}", token.expose());
    let mut value = HeaderValue::from_bytes(text.as_bytes())
        .map_err(|_| ClientError::input("the session token is not valid in an HTTP header"))?;
    value.set_sensitive(true);
    Ok(value)
}

async fn read_response(mut response: reqwest::Response) -> Result<(u16, Vec<u8>), ClientError> {
    let status = response.status().as_u16();
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| {
        ClientError::transport(
            FailureReason::ConnectionBreak,
            "the response body could not be read",
        )
    })? {
        bytes.extend_from_slice(&chunk);
    }
    Ok((status, bytes))
}

fn decode_response(
    written: (u16, Vec<u8>),
    expected_id: Option<&str>,
    expected_name: &str,
) -> Result<Envelope, ClientError> {
    let (status, bytes) = written;
    let envelope = decode_http_reply(&bytes)?;
    if envelope.kind == EnvelopeKind::Error {
        let payload: ErrorPayload = serde_json::from_value(envelope.payload)
            .map_err(|_| ClientError::protocol("the server error envelope is not valid"))?;
        return Err(ClientError::server(payload));
    }
    if envelope.kind != EnvelopeKind::Reply
        || status != HTTP_OK
        || envelope.name != expected_name
        || envelope.id.as_deref() != expected_id
    {
        return Err(ClientError::protocol(
            "the server reply does not match the request",
        ));
    }
    Ok(envelope)
}

fn parse_payload<T: DeserializeOwned>(payload: Value) -> Result<T, ClientError> {
    serde_json::from_value(payload)
        .map_err(|_| ClientError::protocol("the server reply payload is not valid"))
}

fn map_reqwest(error: reqwest::Error) -> ClientError {
    if error.is_timeout() {
        ClientError::transport(FailureReason::TimeLimit, "the request timed out")
    } else if error.is_connect() {
        ClientError::transport(FailureReason::NoAnswer, "could not connect to the server")
    } else {
        ClientError::transport(
            FailureReason::NetworkFailure,
            "the request could not be completed",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use raktar_wire::{MAX_HTTP_BODY_BYTES, encode_http_reply};
    use serde_json::json;

    const READ_WAIT: Duration = Duration::from_secs(2);
    const LOOPBACK_HOST: &str = "127.0.0.1";

    #[test]
    fn http_reply_above_the_request_body_limit_is_read() {
        let listener = TcpListener::bind((LOOPBACK_HOST, 0)).expect("bind");
        let address = listener.local_addr().expect("local addr");
        let text = "e".repeat(MAX_HTTP_BODY_BYTES + 1);
        let reply = Envelope::new(
            EnvelopeKind::Reply,
            None,
            ENVIRONMENT_CARD_REQUEST,
            json!({"environment_identity": text}),
        )
        .expect("reply envelope");
        let body = encode_http_reply(&reply).expect("encode reply");
        assert!(body.len() > MAX_HTTP_BODY_BYTES);
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut request = [0_u8; 2048];
            let _ = stream.read(&mut request);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
        });
        let (result_tx, result_rx) = mpsc::channel();
        let base_url = format!("http://{address}");
        thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("test runtime");
            let client = HttpClient::new(&base_url).expect("client");
            let result = runtime.block_on(client.environment_card());
            let _ = result_tx.send(result);
        });
        let outcome = result_rx
            .recv_timeout(READ_WAIT)
            .expect("the client must read the reply");
        let value = outcome.expect("the reply above one mebibyte must be read");
        let length = value["environment_identity"].as_str().map(str::len);
        assert_eq!(length, Some(MAX_HTTP_BODY_BYTES + 1));
    }

    #[test]
    fn bearer_header_marks_the_authorization_value_sensitive() {
        let value = bearer_header(&SessionToken::new("session-secret")).expect("header");
        assert!(value.is_sensitive());
        assert_eq!(
            value.to_str().expect("header text"),
            "Bearer session-secret"
        );
    }
}
