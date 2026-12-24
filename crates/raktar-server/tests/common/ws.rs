use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use raktar_wire::{Envelope, EnvelopeKind, decode_socket, encode_socket};
use serde_json::Value;

use super::WAIT_TIMEOUT;
use super::http::Response;

const HANDSHAKE_KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";
const HEADER_END: &[u8] = b"\r\n\r\n";
const MASK: [u8; 4] = [0x37, 0xfa, 0x21, 0x3d];
const CONNECT_TIMEOUT: Duration = WAIT_TIMEOUT;
const READ_CHUNK: usize = 4096;
const OPCODE_CONTINUATION: u8 = 0x0;
const OPCODE_TEXT: u8 = 0x1;
const OPCODE_BINARY: u8 = 0x2;
const OPCODE_CLOSE: u8 = 0x8;
const OPCODE_PING: u8 = 0x9;
const OPCODE_PONG: u8 = 0xA;
const FIN_BIT: u8 = 0x80;
const MASK_BIT: u8 = 0x80;
const LENGTH_EXTENDED_16: u8 = 126;
const LENGTH_EXTENDED_64: u8 = 127;
const SINGLE_BYTE_PAYLOAD_LIMIT: usize = 125;
const SIXTEEN_BIT_LIMIT: usize = 65_535;

pub enum Handshake {
    Open(WebSocketClient),
    Rejected(Response),
}

pub enum WsRead {
    Frame(Envelope),
    Closed,
    Timeout,
}

#[derive(Debug)]
pub enum WsControl {
    Ping(Vec<u8>),
    Pong(Vec<u8>),
}

#[derive(Debug)]
pub enum WsReadRaw {
    Frame(Envelope),
    Control(WsControl),
    Closed,
    Timeout,
}

pub struct WebSocketClient {
    stream: TcpStream,
    pending: Vec<u8>,
    close_frame_seen: bool,
}

pub fn connect(port: u16, path: &str) -> Handshake {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect socket");
    stream
        .set_read_timeout(Some(CONNECT_TIMEOUT))
        .expect("socket read timeout");
    stream
        .set_write_timeout(Some(CONNECT_TIMEOUT))
        .expect("socket write timeout");
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {HANDSHAKE_KEY}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .expect("write handshake");
    let (head, rest) = read_head(&mut stream);
    let (status, headers) = parse_head(&head);
    if status != 101 {
        let body = read_response_body(&mut stream, rest, &headers);
        return Handshake::Rejected(Response {
            status,
            headers,
            body,
        });
    }
    Handshake::Open(WebSocketClient {
        stream,
        pending: rest,
        close_frame_seen: false,
    })
}

fn read_head(stream: &mut TcpStream) -> (Vec<u8>, Vec<u8>) {
    let mut buffer = Vec::new();
    loop {
        if let Some(position) = find_header_end(&buffer) {
            let head = buffer[..position].to_vec();
            let rest = buffer[position + HEADER_END.len()..].to_vec();
            return (head, rest);
        }
        let mut chunk = [0_u8; READ_CHUNK];
        let count = stream.read(&mut chunk).expect("read handshake");
        assert!(count > 0, "connection closed during handshake");
        buffer.extend_from_slice(&chunk[..count]);
    }
}

fn find_header_end(bytes: &[u8]) -> Option<usize> {
    bytes
        .windows(HEADER_END.len())
        .position(|window| window == HEADER_END)
}

fn parse_head(head: &[u8]) -> (u16, Vec<(String, String)>) {
    let text = std::str::from_utf8(head).expect("handshake head UTF-8");
    let mut lines = text.split("\r\n");
    let status_line = lines.next().expect("status line");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse::<u16>()
        .expect("numeric status");
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
        .collect();
    (status, headers)
}

fn read_response_body(
    stream: &mut TcpStream,
    mut body: Vec<u8>,
    headers: &[(String, String)],
) -> Vec<u8> {
    let length = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .map(|(_, value)| value.parse::<usize>().expect("content length"));
    let Some(length) = length else {
        return body;
    };
    while body.len() < length {
        let mut chunk = [0_u8; READ_CHUNK];
        let count = stream.read(&mut chunk).expect("read response body");
        assert!(count > 0, "connection closed during response body");
        body.extend_from_slice(&chunk[..count]);
    }
    body.truncate(length);
    body
}

impl WebSocketClient {
    pub fn close_frame_seen(&self) -> bool {
        self.close_frame_seen
    }

    pub fn send_envelope(
        &mut self,
        kind: EnvelopeKind,
        id: Option<&str>,
        name: &str,
        payload: Value,
    ) {
        let envelope = Envelope::new(kind, id.map(str::to_string), name, payload)
            .expect("valid client envelope");
        let bytes = encode_socket(&envelope).expect("encode client frame");
        self.send_frame(OPCODE_TEXT, &bytes);
    }

    pub fn send_raw_text(&mut self, text: &str) {
        self.send_frame(OPCODE_TEXT, text.as_bytes());
    }

    pub fn send_ping(&mut self, payload: &[u8]) {
        self.send_frame(OPCODE_PING, payload);
    }

    pub fn send_pong(&mut self, payload: &[u8]) {
        self.send_frame(OPCODE_PONG, payload);
    }

    pub fn send_frame(&mut self, opcode: u8, payload: &[u8]) {
        let frame = build_frame(opcode, payload);
        self.stream.write_all(&frame).expect("write frame");
    }

    pub fn try_clone_stream(&self) -> TcpStream {
        self.stream.try_clone().expect("clone socket stream")
    }

    pub fn recv(&mut self, timeout: Duration) -> WsRead {
        loop {
            match self.recv_raw(timeout) {
                WsReadRaw::Frame(envelope) => return WsRead::Frame(envelope),
                WsReadRaw::Control(_) => {}
                WsReadRaw::Closed => return WsRead::Closed,
                WsReadRaw::Timeout => return WsRead::Timeout,
            }
        }
    }

    pub fn recv_raw(&mut self, timeout: Duration) -> WsReadRaw {
        self.stream
            .set_read_timeout(Some(timeout))
            .expect("socket read timeout");
        loop {
            let mut first = [0_u8; 2];
            match self.read_exact(&mut first) {
                Ok(()) => {}
                Err(ReadOutcome::Timeout) => return WsReadRaw::Timeout,
                Err(ReadOutcome::Closed) => return WsReadRaw::Closed,
            }
            let opcode = first[0] & 0x0f;
            let masked = first[1] & MASK_BIT != 0;
            let length = match self.read_length(first[1] & 0x7f) {
                Ok(length) => length,
                Err(outcome) => return raw_closed_or_timeout(outcome),
            };
            let payload = match self.read_payload(length, masked) {
                Ok(payload) => payload,
                Err(outcome) => return raw_closed_or_timeout(outcome),
            };
            match opcode {
                OPCODE_TEXT => {
                    let envelope = decode_socket(&payload).expect("server frame decodes");
                    return WsReadRaw::Frame(envelope);
                }
                OPCODE_CLOSE => {
                    self.close_frame_seen = true;
                    return WsReadRaw::Closed;
                }
                OPCODE_PING => return WsReadRaw::Control(WsControl::Ping(payload)),
                OPCODE_PONG => return WsReadRaw::Control(WsControl::Pong(payload)),
                OPCODE_CONTINUATION => {}
                OPCODE_BINARY => panic!("unexpected binary server frame"),
                _ => panic!("unexpected server frame opcode {opcode}"),
            }
        }
    }

    fn read_length(&mut self, code: u8) -> Result<usize, ReadOutcome> {
        match code {
            LENGTH_EXTENDED_16 => {
                let mut bytes = [0_u8; 2];
                self.read_exact(&mut bytes)
                    .map(|()| usize::from(u16::from_be_bytes(bytes)))
            }
            LENGTH_EXTENDED_64 => {
                let mut bytes = [0_u8; 8];
                self.read_exact(&mut bytes).map(|()| {
                    usize::try_from(u64::from_be_bytes(bytes)).expect("frame length fits usize")
                })
            }
            other => Ok(usize::from(other)),
        }
    }

    fn read_payload(&mut self, mut length: usize, masked: bool) -> Result<Vec<u8>, ReadOutcome> {
        let mut mask = [0_u8; 4];
        if masked {
            self.read_exact(&mut mask)?;
        }
        let mut payload = Vec::with_capacity(length);
        let mut chunk = [0_u8; READ_CHUNK];
        while length > 0 {
            let take = length.min(READ_CHUNK);
            match self.read_exact(&mut chunk[..take]) {
                Ok(()) => {}
                Err(outcome) => return Err(outcome),
            }
            payload.extend_from_slice(&chunk[..take]);
            length -= take;
        }
        if masked {
            for (index, byte) in payload.iter_mut().enumerate() {
                *byte ^= mask[index % mask.len()];
            }
        }
        Ok(payload)
    }

    fn read_exact(&mut self, output: &mut [u8]) -> Result<(), ReadOutcome> {
        let mut filled = 0;
        while filled < output.len() {
            if !self.pending.is_empty() {
                let take = (output.len() - filled).min(self.pending.len());
                output[filled..filled + take].copy_from_slice(&self.pending[..take]);
                self.pending.drain(..take);
                filled += take;
                continue;
            }
            let mut chunk = [0_u8; READ_CHUNK];
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(ReadOutcome::Closed),
                Ok(count) => self.pending.extend_from_slice(&chunk[..count]),
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        || error.kind() == std::io::ErrorKind::TimedOut =>
                {
                    return Err(ReadOutcome::Timeout);
                }
                Err(_) => return Err(ReadOutcome::Closed),
            }
        }
        Ok(())
    }
}

enum ReadOutcome {
    Timeout,
    Closed,
}

fn write_length(frame: &mut Vec<u8>, length: usize) {
    if length <= SINGLE_BYTE_PAYLOAD_LIMIT {
        frame.push(MASK_BIT | (length as u8));
    } else if length <= SIXTEEN_BIT_LIMIT {
        frame.push(MASK_BIT | LENGTH_EXTENDED_16);
        frame.extend_from_slice(&(length as u16).to_be_bytes());
    } else {
        frame.push(MASK_BIT | LENGTH_EXTENDED_64);
        frame.extend_from_slice(&(length as u64).to_be_bytes());
    }
}

fn build_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(payload.len() + 14);
    frame.push(FIN_BIT | (opcode & 0x0f));
    write_length(&mut frame, payload.len());
    frame.extend_from_slice(&MASK);
    for (index, byte) in payload.iter().enumerate() {
        let mask = MASK[index % MASK.len()];
        frame.push(byte ^ mask);
    }
    frame
}

pub fn write_ping_frame(stream: &mut TcpStream, payload: &[u8]) -> std::io::Result<()> {
    let frame = build_frame(OPCODE_PING, payload);
    stream.write_all(&frame)
}

fn raw_closed_or_timeout(outcome: ReadOutcome) -> WsReadRaw {
    match outcome {
        ReadOutcome::Timeout => WsReadRaw::Timeout,
        ReadOutcome::Closed => WsReadRaw::Closed,
    }
}
