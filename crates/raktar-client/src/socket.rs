//! WebSocket socket channel of the wire protocol.

use futures::{SinkExt, StreamExt};
use raktar_wire::{
    ConnectionPass, Envelope, EnvelopeKind, EnvironmentSnapshot, ErrorPayload, ErrorTag, Marker,
    SnapshotJoin, SnapshotJoiner, SubscribeRequest, decode_http_reply, decode_socket,
    encode_socket, snapshot_part_from_payload,
};
use reqwest::Url;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Error as WsError;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::error::ClientError;
use crate::failure::FailureReason;
use crate::http::parse_base_url;
use crate::streams::BAD_SNAPSHOT_MESSAGE;

const SOCKET_PATH: &str = "/v1/socket";
const BAD_ENVIRONMENT_SNAPSHOT_MESSAGE: &str = "the environment snapshot record is not valid";
const SOCKET_SCHEME: &str = "ws";
const PASS_QUERY_KEY: &str = "pass";
const HTTP_BAD_REQUEST: u16 = 400;
const HTTP_UNAUTHORIZED: u16 = 401;
const HTTP_FORBIDDEN: u16 = 403;
const HTTP_NOT_FOUND: u16 = 404;
const HTTP_CONFLICT: u16 = 409;
const HTTP_PAYLOAD_TOO_LARGE: u16 = 413;
const HTTP_UPGRADE_REQUIRED: u16 = 426;
const HTTP_INTERNAL_SERVER_ERROR: u16 = 500;
const HTTP_SERVICE_UNAVAILABLE: u16 = 503;

/// One message read from the socket channel.
#[derive(Debug, Clone, PartialEq)]
pub enum SocketMessage {
    Envelope(Envelope),
    Ping,
    Pong,
    Close,
}

/// Frames received before a subscription marker, with the marker record.
#[derive(Debug, Clone, PartialEq)]
pub struct CatchUp {
    pub frames: Vec<Envelope>,
    pub marker: Marker,
}

/// Open WebSocket channel with typed wire frames.
pub struct Socket {
    stream: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

impl Socket {
    /// Open the socket channel with one connection pass.
    pub async fn open(base_url: &str, pass: &ConnectionPass) -> Result<Self, ClientError> {
        let url = socket_url(base_url, pass)?;
        let (stream, _response) = tokio_tungstenite::connect_async(url.as_str())
            .await
            .map_err(map_connect_error)?;
        Ok(Self { stream })
    }

    /// Send one envelope as one text frame.
    pub async fn send(&mut self, envelope: &Envelope) -> Result<(), ClientError> {
        let bytes = encode_socket(envelope)?;
        let text = String::from_utf8(bytes)
            .map_err(|_| ClientError::protocol("the socket frame is not a text envelope"))?;
        self.stream
            .send(Message::Text(text.into()))
            .await
            .map_err(|_| {
                ClientError::transport(
                    FailureReason::ConnectionBreak,
                    "the socket frame could not be sent",
                )
            })
    }

    /// Send one WebSocket ping frame.
    pub async fn send_ping(&mut self) -> Result<(), ClientError> {
        self.stream
            .send(Message::Ping(Vec::new().into()))
            .await
            .map_err(|_| {
                ClientError::transport(
                    FailureReason::ConnectionBreak,
                    "the socket ping could not be sent",
                )
            })
    }

    /// Read the next raw message from the socket.
    pub async fn next_message(&mut self) -> Result<SocketMessage, ClientError> {
        match self.stream.next().await {
            None => Ok(SocketMessage::Close),
            Some(Err(_)) => Err(ClientError::transport(
                FailureReason::ConnectionBreak,
                "the socket closed",
            )),
            Some(Ok(Message::Text(text))) => {
                Ok(SocketMessage::Envelope(decode_socket(text.as_bytes())?))
            }
            Some(Ok(Message::Binary(_))) | Some(Ok(Message::Frame(_))) => Err(
                ClientError::protocol("the socket frame is not a text envelope"),
            ),
            Some(Ok(Message::Ping(_))) => Ok(SocketMessage::Ping),
            Some(Ok(Message::Pong(_))) => Ok(SocketMessage::Pong),
            Some(Ok(Message::Close(_))) => Ok(SocketMessage::Close),
        }
    }

    /// Read the next envelope and skip control messages.
    pub async fn receive(&mut self) -> Result<Envelope, ClientError> {
        loop {
            match self.next_message().await? {
                SocketMessage::Envelope(envelope) => return Ok(envelope),
                SocketMessage::Ping | SocketMessage::Pong => {}
                SocketMessage::Close => {
                    return Err(ClientError::transport(
                        FailureReason::ConnectionBreak,
                        "the socket closed",
                    ));
                }
            }
        }
    }

    /// Wait for the first environment profile snapshot, ignoring other subscriptions.
    pub(crate) async fn receive_environment_snapshot(
        &mut self,
        subscription_id: &str,
    ) -> Result<EnvironmentSnapshot, ClientError> {
        let mut joiner = SnapshotJoiner::new();
        loop {
            let envelope = self.receive().await?;
            if envelope.id.as_deref() != Some(subscription_id) {
                continue;
            }
            let Some(envelope) = fold_snapshot_frame(&mut joiner, envelope)? else {
                continue;
            };
            match envelope.kind {
                EnvelopeKind::Snapshot => {
                    return serde_json::from_value(envelope.payload)
                        .map_err(|_| ClientError::protocol(BAD_ENVIRONMENT_SNAPSHOT_MESSAGE));
                }
                EnvelopeKind::Error => {
                    let payload: ErrorPayload =
                        serde_json::from_value(envelope.payload).map_err(|_| {
                            ClientError::protocol("the server error envelope is not valid")
                        })?;
                    return Err(ClientError::server(payload));
                }
                _ => {
                    return Err(ClientError::protocol(
                        "the environment stream did not send a snapshot first",
                    ));
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) async fn fill_send_buffer(&mut self) {
        use std::time::Duration;

        const CHUNK_BYTES: usize = 16 * 1024;
        const SINGLE_BYTE: [u8; 1] = [0_u8; 1];
        const FILL_SETTLE: Duration = Duration::from_millis(250);
        let MaybeTlsStream::Plain(stream) = self.stream.get_mut() else {
            panic!("the test socket is a plain loopback stream");
        };
        let chunk = [0_u8; CHUNK_BYTES];
        // The runtime clears writable readiness on each blocked write.
        // Yield to it so each freed slot is filled before the test runs.
        loop {
            let mut wrote = false;
            while stream.try_write(&chunk).is_ok() {
                wrote = true;
            }
            while stream.try_write(&SINGLE_BYTE).is_ok() {
                wrote = true;
            }
            if wrote {
                continue;
            }
            match tokio::time::timeout(FILL_SETTLE, stream.writable()).await {
                Ok(Ok(())) => continue,
                Ok(Err(_)) | Err(_) => return,
            }
        }
    }

    /// Send one subscribe frame with its optional payload fields.
    pub async fn subscribe(
        &mut self,
        subscription_id: &str,
        stream: &str,
        request: &SubscribeRequest,
    ) -> Result<(), ClientError> {
        if subscription_id.is_empty() || stream.is_empty() {
            return Err(ClientError::input(
                "the subscription id and stream are required",
            ));
        }
        let payload = serde_json::to_value(request)
            .map_err(|_| ClientError::protocol("the subscribe payload could not be encoded"))?;
        let envelope = Envelope::new(
            EnvelopeKind::Subscribe,
            Some(subscription_id.to_string()),
            stream,
            payload,
        )?;
        self.send(&envelope).await
    }

    /// Read frames until the subscription marker arrives.
    pub async fn receive_until_marker(
        &mut self,
        subscription_id: &str,
    ) -> Result<CatchUp, ClientError> {
        let mut frames = Vec::new();
        let mut joiner = SnapshotJoiner::new();
        loop {
            let envelope = self.receive().await?;
            if envelope.id.as_deref() != Some(subscription_id) {
                frames.push(envelope);
                continue;
            }
            let Some(envelope) = fold_snapshot_frame(&mut joiner, envelope)? else {
                continue;
            };
            if envelope.kind == EnvelopeKind::Marker {
                let marker: Marker = serde_json::from_value(envelope.payload)
                    .map_err(|_| ClientError::protocol("the marker record is not valid"))?;
                return Ok(CatchUp { frames, marker });
            }
            if envelope.kind == EnvelopeKind::Error {
                let payload: ErrorPayload = serde_json::from_value(envelope.payload)
                    .map_err(|_| ClientError::protocol("the server error envelope is not valid"))?;
                return Err(ClientError::server(payload));
            }
            frames.push(envelope);
        }
    }
}

fn fold_snapshot_frame(
    joiner: &mut SnapshotJoiner,
    envelope: Envelope,
) -> Result<Option<Envelope>, ClientError> {
    if envelope.kind == EnvelopeKind::Snapshot {
        return fold_snapshot_payload(joiner, envelope);
    }
    if joiner.is_joining() && envelope.kind != EnvelopeKind::Error {
        return Err(ClientError::protocol(BAD_SNAPSHOT_MESSAGE));
    }
    Ok(Some(envelope))
}

fn fold_snapshot_payload(
    joiner: &mut SnapshotJoiner,
    mut envelope: Envelope,
) -> Result<Option<Envelope>, ClientError> {
    let part = match snapshot_part_from_payload(&envelope.payload) {
        Ok(Some(part)) => part,
        Ok(None) => {
            if joiner.is_joining() {
                return Err(ClientError::protocol(BAD_SNAPSHOT_MESSAGE));
            }
            return Ok(Some(envelope));
        }
        Err(_) => return Err(ClientError::protocol(BAD_SNAPSHOT_MESSAGE)),
    };
    match joiner.accept(part) {
        Ok(SnapshotJoin::Pending) => Ok(None),
        Ok(SnapshotJoin::Complete(payload)) => {
            envelope.payload = payload;
            Ok(Some(envelope))
        }
        Err(_) => Err(ClientError::protocol(BAD_SNAPSHOT_MESSAGE)),
    }
}

fn socket_url(base_url: &str, pass: &ConnectionPass) -> Result<Url, ClientError> {
    let mut url = parse_base_url(base_url)?;
    url.set_scheme(SOCKET_SCHEME)
        .map_err(|_| ClientError::input("the base URL must be an HTTP loopback URL"))?;
    url.set_path(SOCKET_PATH);
    url.set_query(None);
    url.set_fragment(None);
    url.query_pairs_mut()
        .append_pair(PASS_QUERY_KEY, pass.expose());
    Ok(url)
}

fn map_connect_error(error: WsError) -> ClientError {
    match error {
        WsError::Http(response) => {
            map_http_rejection(response.status().as_u16(), response.body().as_deref())
        }
        WsError::Io(_) => {
            ClientError::transport(FailureReason::NoAnswer, "could not connect to the socket")
        }
        WsError::Url(_) => ClientError::input("the base URL must be an HTTP loopback URL"),
        _ => ClientError::protocol("the socket handshake failed"),
    }
}

fn map_http_rejection(status: u16, body: Option<&[u8]>) -> ClientError {
    if let Some(bytes) = body
        && let Ok(envelope) = decode_http_reply(bytes)
        && envelope.kind == EnvelopeKind::Error
        && let Ok(payload) = serde_json::from_value::<ErrorPayload>(envelope.payload)
    {
        return ClientError::server(payload);
    }
    match tag_for_status(status) {
        Some(tag) => {
            ClientError::server(ErrorPayload::new(tag, "the socket handshake was rejected"))
        }
        None => ClientError::transport(
            FailureReason::ConnectionBreak,
            "the socket handshake failed",
        ),
    }
}

fn tag_for_status(status: u16) -> Option<ErrorTag> {
    match status {
        HTTP_BAD_REQUEST => Some(ErrorTag::InvalidRequest),
        HTTP_UNAUTHORIZED => Some(ErrorTag::Unauthenticated),
        HTTP_FORBIDDEN => Some(ErrorTag::ScopeDenied),
        HTTP_NOT_FOUND => Some(ErrorTag::NotFound),
        HTTP_CONFLICT => Some(ErrorTag::Conflict),
        HTTP_PAYLOAD_TOO_LARGE => Some(ErrorTag::PayloadTooLarge),
        HTTP_UPGRADE_REQUIRED => Some(ErrorTag::VersionUnsupported),
        HTTP_INTERNAL_SERVER_ERROR => Some(ErrorTag::InternalError),
        HTTP_SERVICE_UNAVAILABLE => Some(ErrorTag::Unavailable),
        _ => None,
    }
}
