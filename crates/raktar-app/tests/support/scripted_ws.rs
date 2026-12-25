//! Minimal RFC 6455 server socket helper for integration tests.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};

use raktar_wire::{Envelope, decode_socket, encode_socket};

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const BASE64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const FIN_TEXT: u8 = 0x81;
const FIN_CLOSE: u8 = 0x88;
const FIN_PONG: u8 = 0x8a;
const OPCODE_MASK: u8 = 0x0f;
const OPCODE_TEXT: u8 = 0x01;
const OPCODE_CLOSE: u8 = 0x08;
const OPCODE_PING: u8 = 0x09;
const MASK_BIT: u8 = 0x80;
const LEN_MASK: u8 = 0x7f;
const LEN_16: u8 = 126;
const LEN_64: u8 = 127;

pub struct TestSocket {
    stream: TcpStream,
}

impl TestSocket {
    pub fn accept(mut stream: TcpStream) -> Self {
        let head = read_http_head(&mut stream);
        let key = head
            .split("\r\n")
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.trim().eq_ignore_ascii_case("sec-websocket-key"))
            .map(|(_, value)| value.trim())
            .expect("sec-websocket-key header");
        let accept = websocket_accept(key);
        let response = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        stream
            .write_all(response.as_bytes())
            .expect("write ws upgrade");
        stream.flush().expect("flush ws upgrade");
        Self { stream }
    }

    pub fn read_envelope(&mut self) -> Option<Envelope> {
        loop {
            let (opcode, payload) = self.read_frame()?;
            match opcode {
                OPCODE_TEXT => {
                    return Some(decode_socket(&payload).expect("decode socket envelope"));
                }
                OPCODE_CLOSE => return None,
                OPCODE_PING => self.write_frame(FIN_PONG, &payload),
                _ => {}
            }
        }
    }

    pub fn send_envelope(&mut self, envelope: &Envelope) {
        let bytes = encode_socket(envelope).expect("encode socket envelope");
        self.write_frame(FIN_TEXT, &bytes);
    }

    pub fn close(mut self) {
        let _ = self.stream.write_all(&[FIN_CLOSE, 0]);
        let _ = self.stream.flush();
        let _ = self.stream.shutdown(Shutdown::Both);
    }

    fn read_frame(&mut self) -> Option<(u8, Vec<u8>)> {
        let mut head = [0_u8; 2];
        self.stream.read_exact(&mut head).ok()?;
        let opcode = head[0] & OPCODE_MASK;
        let masked = (head[1] & MASK_BIT) != 0;
        let len = match head[1] & LEN_MASK {
            LEN_16 => {
                let mut buf = [0_u8; 2];
                self.stream.read_exact(&mut buf).ok()?;
                usize::from(u16::from_be_bytes(buf))
            }
            LEN_64 => {
                let mut buf = [0_u8; 8];
                self.stream.read_exact(&mut buf).ok()?;
                usize::try_from(u64::from_be_bytes(buf)).ok()?
            }
            small => usize::from(small),
        };
        let mut mask = [0_u8; 4];
        if masked {
            self.stream.read_exact(&mut mask).ok()?;
        }
        let mut payload = vec![0_u8; len];
        self.stream.read_exact(&mut payload).ok()?;
        if masked {
            for (index, byte) in payload.iter_mut().enumerate() {
                *byte ^= mask[index % 4];
            }
        }
        Some((opcode, payload))
    }

    fn write_frame(&mut self, first_byte: u8, payload: &[u8]) {
        let mut header = Vec::with_capacity(10);
        header.push(first_byte);
        let len = payload.len();
        if len <= 125 {
            header.push(u8::try_from(len).expect("small len"));
        } else if len <= usize::from(u16::MAX) {
            header.push(LEN_16);
            header.extend_from_slice(&u16::try_from(len).expect("u16 len").to_be_bytes());
        } else {
            header.push(LEN_64);
            header.extend_from_slice(&(len as u64).to_be_bytes());
        }
        self.stream.write_all(&header).expect("write frame header");
        self.stream.write_all(payload).expect("write frame payload");
        self.stream.flush().expect("flush frame");
    }
}

fn read_http_head(stream: &mut TcpStream) -> String {
    let mut raw = Vec::new();
    let mut buffer = [0_u8; 1024];
    loop {
        let length = stream.read(&mut buffer).expect("read ws request");
        assert!(length > 0, "ws request ended early");
        raw.extend_from_slice(&buffer[..length]);
        if raw.windows(4).any(|window| window == b"\r\n\r\n") {
            return String::from_utf8(raw).expect("ws head utf8");
        }
    }
}

fn websocket_accept(key: &str) -> String {
    let mut input = key.as_bytes().to_vec();
    input.extend_from_slice(WS_GUID.as_bytes());
    base64_encode(&sha1_digest(&input))
}

fn sha1_digest(input: &[u8]) -> [u8; 20] {
    let mut data = input.to_vec();
    let bit_len = (data.len() as u64) * 8;
    data.push(0x80);
    while (data.len() % 64) != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bit_len.to_be_bytes());

    let mut state: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    for chunk in data.as_chunks::<64>().0 {
        sha1_block(&mut state, chunk);
    }
    let mut out = [0_u8; 20];
    for (index, word) in state.iter().enumerate() {
        out[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn sha1_block(state: &mut [u32; 5], chunk: &[u8; 64]) {
    let mut w = [0_u32; 80];
    for i in 0..16 {
        let bytes = [
            chunk[i * 4],
            chunk[i * 4 + 1],
            chunk[i * 4 + 2],
            chunk[i * 4 + 3],
        ];
        w[i] = u32::from_be_bytes(bytes);
    }
    for i in 16..80 {
        w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
    }
    let [mut a, mut b, mut c, mut d, mut e] = *state;
    for (i, &word) in w.iter().enumerate() {
        let (f, k) = match i {
            0..=19 => ((b & c) | ((!b) & d), 0x5A827999_u32),
            20..=39 => (b ^ c ^ d, 0x6ED9EBA1_u32),
            40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC_u32),
            _ => (b ^ c ^ d, 0xCA62C1D6_u32),
        };
        let temp = a
            .rotate_left(5)
            .wrapping_add(f)
            .wrapping_add(e)
            .wrapping_add(k)
            .wrapping_add(word);
        e = d;
        d = c;
        c = b.rotate_left(30);
        b = a;
        a = temp;
    }
    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
}

fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(BASE64_TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(BASE64_TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(BASE64_TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(BASE64_TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}
