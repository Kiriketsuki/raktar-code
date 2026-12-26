//! Zero-dependency TCP relay that counts client WebSocket thread subscribe frames.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use raktar_wire::{ENVIRONMENT_STREAM, Envelope, EnvelopeKind};

const ACCEPT_POLL_STEP: Duration = Duration::from_millis(10);
const READ_BUF_LEN: usize = 4096;
const HEADER_END: &[u8] = b"\r\n\r\n";
const THREAD_STREAM: &str = "thread";

#[derive(Default)]
struct SpyCounters {
    thread_subscribes: AtomicUsize,
    env_unsubscribes: AtomicUsize,
}

/// Transparent TCP relay that unmasks client WebSocket text frames after HTTP 101.
pub struct WsSpy {
    port: u16,
    stopped: Arc<AtomicBool>,
    sockets: Arc<Mutex<Vec<TcpStream>>>,
    counters: Arc<SpyCounters>,
}

impl WsSpy {
    /// Start listening on an ephemeral localhost port and forward traffic to `target_port`.
    pub fn start(target_port: u16) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ws spy");
        let port = listener.local_addr().expect("ws spy addr").port();
        listener.set_nonblocking(true).expect("ws spy nonblocking");
        let stopped = Arc::new(AtomicBool::new(false));
        let sockets = Arc::new(Mutex::new(Vec::new()));
        let counters = Arc::new(SpyCounters::default());
        let (stop_c, sock_c, count_c) = (
            Arc::clone(&stopped),
            Arc::clone(&sockets),
            Arc::clone(&counters),
        );
        thread::spawn(move || accept_loop(listener, target_port, stop_c, sock_c, count_c));
        Self {
            port,
            stopped,
            sockets,
            counters,
        }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn thread_subscribes(&self) -> usize {
        self.counters.thread_subscribes.load(Ordering::SeqCst)
    }

    pub fn env_unsubscribes(&self) -> usize {
        self.counters.env_unsubscribes.load(Ordering::SeqCst)
    }
}

impl Drop for WsSpy {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        let list = match self.sockets.lock() {
            Ok(mut guard) => std::mem::take(&mut *guard),
            Err(poison) => std::mem::take(&mut *poison.into_inner()),
        };
        for stream in list {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

fn accept_loop(
    listener: TcpListener,
    target_port: u16,
    stopped: Arc<AtomicBool>,
    sockets: Arc<Mutex<Vec<TcpStream>>>,
    counters: Arc<SpyCounters>,
) {
    while !stopped.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((client, _)) => spawn_pair(client, target_port, &sockets, Arc::clone(&counters)),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(ACCEPT_POLL_STEP);
            }
            Err(_) => break,
        }
    }
}

fn spawn_pair(
    client: TcpStream,
    target_port: u16,
    sockets: &Arc<Mutex<Vec<TcpStream>>>,
    counters: Arc<SpyCounters>,
) {
    let _ = client.set_nonblocking(false);
    let Ok(server) = TcpStream::connect((Ipv4Addr::LOCALHOST, target_port)) else {
        let _ = client.shutdown(Shutdown::Both);
        return;
    };
    record_socket(sockets, &client);
    record_socket(sockets, &server);
    if let (Ok(c_in), Ok(s_out)) = (client.try_clone(), server.try_clone()) {
        thread::spawn(move || inspect_client(c_in, s_out, counters));
    }
    let (mut s_in, mut c_out) = (server, client);
    thread::spawn(move || {
        let _ = io::copy(&mut s_in, &mut c_out);
        let _ = c_out.shutdown(Shutdown::Both);
    });
}

fn record_socket(sockets: &Mutex<Vec<TcpStream>>, stream: &TcpStream) {
    if let (Ok(copy), Ok(mut guard)) = (stream.try_clone(), sockets.lock()) {
        guard.push(copy);
    }
}

fn inspect_client(mut client: TcpStream, mut server: TcpStream, counters: Arc<SpyCounters>) {
    let mut raw = Vec::new();
    let mut ws_buf = Vec::new();
    let mut msg_buf = Vec::new();
    let mut chunk = [0u8; READ_BUF_LEN];
    let mut mode = ConnMode::HttpHeader;
    while let Ok(n) = client.read(&mut chunk) {
        if n == 0 || server.write_all(&chunk[..n]).is_err() {
            break;
        }
        let slice = &chunk[..n];
        mode = advance_mode(mode, slice, &mut raw, &mut ws_buf, &mut msg_buf, &counters);
    }
    let _ = server.shutdown(Shutdown::Both);
}

enum ConnMode {
    HttpHeader,
    PlainHttp,
    WebSocket,
}

fn advance_mode(
    mode: ConnMode,
    slice: &[u8],
    raw: &mut Vec<u8>,
    ws_buf: &mut Vec<u8>,
    msg_buf: &mut Vec<u8>,
    counters: &SpyCounters,
) -> ConnMode {
    match mode {
        ConnMode::PlainHttp => ConnMode::PlainHttp,
        ConnMode::WebSocket => {
            ws_buf.extend_from_slice(slice);
            drain_ws_frames(ws_buf, msg_buf, counters);
            ConnMode::WebSocket
        }
        ConnMode::HttpHeader => {
            raw.extend_from_slice(slice);
            let Some(pos) = find_bytes(raw, HEADER_END) else {
                return ConnMode::HttpHeader;
            };
            let split = pos + HEADER_END.len();
            let header = String::from_utf8_lossy(&raw[..split]).to_ascii_lowercase();
            if header.contains("upgrade: websocket") {
                ws_buf.extend_from_slice(&raw[split..]);
                raw.clear();
                drain_ws_frames(ws_buf, msg_buf, counters);
                ConnMode::WebSocket
            } else {
                raw.clear();
                ConnMode::PlainHttp
            }
        }
    }
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn drain_ws_frames(buf: &mut Vec<u8>, msg_buf: &mut Vec<u8>, counters: &SpyCounters) {
    while let Some((fin, opcode, payload, consumed)) = parse_ws_frame(buf) {
        buf.drain(..consumed);
        if opcode == 0x1 || opcode == 0x0 {
            msg_buf.extend_from_slice(&payload);
            if fin {
                count_frame(msg_buf, counters);
                msg_buf.clear();
            }
        }
    }
}

fn parse_ws_frame(buf: &[u8]) -> Option<(bool, u8, Vec<u8>, usize)> {
    if buf.len() < 2 {
        return None;
    }
    let fin = (buf[0] & 0x80) != 0;
    let opcode = buf[0] & 0x0f;
    let masked = (buf[1] & 0x80) != 0;
    let len7 = buf[1] & 0x7f;
    let (payload_len, mut offset) = decode_len(buf, len7)?;
    let mask = if masked {
        if buf.len() < offset + 4 {
            return None;
        }
        let key = [
            buf[offset],
            buf[offset + 1],
            buf[offset + 2],
            buf[offset + 3],
        ];
        offset += 4;
        Some(key)
    } else {
        None
    };
    let end = offset.checked_add(payload_len)?;
    if buf.len() < end {
        return None;
    }
    let mut payload = buf[offset..end].to_vec();
    if let Some(key) = mask {
        for (i, byte) in payload.iter_mut().enumerate() {
            *byte ^= key[i % 4];
        }
    }
    Some((fin, opcode, payload, end))
}

fn decode_len(buf: &[u8], len7: u8) -> Option<(usize, usize)> {
    if len7 <= 125 {
        return Some((usize::from(len7), 2));
    }
    if len7 == 126 {
        if buf.len() < 4 {
            return None;
        }
        let len = u16::from_be_bytes([buf[2], buf[3]]);
        return Some((usize::from(len), 4));
    }
    if buf.len() < 10 {
        return None;
    }
    let raw = u64::from_be_bytes([
        buf[2], buf[3], buf[4], buf[5], buf[6], buf[7], buf[8], buf[9],
    ]);
    Some((usize::try_from(raw).ok()?, 10))
}

fn count_frame(frame: &[u8], counters: &SpyCounters) {
    let Ok(env) = serde_json::from_slice::<Envelope>(frame) else {
        return;
    };
    if env.kind == EnvelopeKind::Subscribe && env.name == THREAD_STREAM {
        counters.thread_subscribes.fetch_add(1, Ordering::SeqCst);
    } else if env.kind == EnvelopeKind::Unsubscribe && env.name == ENVIRONMENT_STREAM {
        counters.env_unsubscribes.fetch_add(1, Ordering::SeqCst);
    }
}
