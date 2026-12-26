//! Send an ICCCM WM_DELETE_WINDOW ClientMessage over the local X11 Unix socket.

#[cfg(any(unix, test))]
use std::io::{Read, Write};
#[cfg(any(unix, test))]
use std::path::PathBuf;
#[cfg(unix)]
use std::time::Duration;

use crate::backend_proc::parse_x11_window_id;

#[cfg(any(unix, test))]
const X11_LSB_BYTE_ORDER: u8 = b'l';
#[cfg(any(unix, test))]
const X11_PROTOCOL_MAJOR: u16 = 11;
#[cfg(any(unix, test))]
const X11_PROTOCOL_MINOR: u16 = 0;
#[cfg(any(unix, test))]
const X11_SETUP_SUCCESS: u8 = 1;
#[cfg(any(unix, test))]
const X11_REPLY_KIND_ERROR: u8 = 0;
#[cfg(any(unix, test))]
const X11_REPLY_KIND_REPLY: u8 = 1;
#[cfg(any(unix, test))]
const X11_OPCODE_INTERN_ATOM: u8 = 16;
#[cfg(any(unix, test))]
const X11_OPCODE_SEND_EVENT: u8 = 25;
#[cfg(any(unix, test))]
const X11_OPCODE_GET_INPUT_FOCUS: u8 = 43;
#[cfg(any(unix, test))]
const X11_CLIENT_MESSAGE_EVENT: u8 = 33;
#[cfg(any(unix, test))]
const X11_CLIENT_MESSAGE_FORMAT_32: u8 = 32;
#[cfg(any(unix, test))]
const X11_SEND_EVENT_WORDS: u16 = 11;
#[cfg(any(unix, test))]
const X11_REPLY_LEN: usize = 32;
#[cfg(any(unix, test))]
const X11_MAX_SKIPPED_EVENTS: usize = 16;
#[cfg(any(unix, test))]
const X11_SOCKET_PREFIX: &str = "/tmp/.X11-unix/X";
#[cfg(any(unix, test))]
const ATOM_WM_PROTOCOLS: &str = "WM_PROTOCOLS";
#[cfg(any(unix, test))]
const ATOM_WM_DELETE_WINDOW: &str = "WM_DELETE_WINDOW";
#[cfg(unix)]
const X11_IO_TIMEOUT: Duration = Duration::from_secs(5);

/// Send a WM_DELETE_WINDOW close request directly to one X11 window.
pub fn send_wm_delete_window(display: &str, wid_text: &str) -> Result<(), String> {
    let raw_id = parse_x11_window_id(wid_text)
        .ok_or_else(|| format!("invalid X11 window id '{wid_text}'"))?;
    let window_id =
        u32::try_from(raw_id).map_err(|_| format!("X11 window id out of range '{wid_text}'"))?;
    send_wm_delete_window_impl(display, window_id)
}

#[cfg(unix)]
fn send_wm_delete_window_impl(display: &str, window_id: u32) -> Result<(), String> {
    use std::os::unix::net::UnixStream;

    let path = x11_socket_path(display)?;
    let mut stream =
        UnixStream::connect(&path).map_err(|e| format!("connect {}: {e}", path.display()))?;
    stream
        .set_read_timeout(Some(X11_IO_TIMEOUT))
        .map_err(|e| format!("set X11 read timeout: {e}"))?;
    stream
        .set_write_timeout(Some(X11_IO_TIMEOUT))
        .map_err(|e| format!("set X11 write timeout: {e}"))?;
    send_wm_delete_over_stream(&mut stream, window_id)
}

#[cfg(not(unix))]
fn send_wm_delete_window_impl(_display: &str, _window_id: u32) -> Result<(), String> {
    Err("X11 WM_DELETE_WINDOW requires unix".to_string())
}

#[cfg(any(unix, test))]
pub fn parse_x11_display_number(display: &str) -> Result<u32, String> {
    let trimmed = display.trim();
    let after_colon = trimmed
        .strip_prefix("unix:")
        .or_else(|| trimmed.strip_prefix(':'))
        .ok_or_else(|| format!("unsupported X11 display '{display}'"))?;
    let num_part = after_colon.split('.').next().unwrap_or_default();
    if num_part.is_empty() {
        return Err(format!("missing X11 display number in '{display}'"));
    }
    num_part
        .parse::<u32>()
        .map_err(|_| format!("invalid X11 display number in '{display}'"))
}

#[cfg(any(unix, test))]
pub fn x11_socket_path(display: &str) -> Result<PathBuf, String> {
    let num = parse_x11_display_number(display)?;
    Ok(PathBuf::from(format!("{X11_SOCKET_PREFIX}{num}")))
}

#[cfg(any(unix, test))]
pub fn build_setup_request() -> [u8; 12] {
    let [maj_lo, maj_hi] = X11_PROTOCOL_MAJOR.to_le_bytes();
    let [min_lo, min_hi] = X11_PROTOCOL_MINOR.to_le_bytes();
    [
        X11_LSB_BYTE_ORDER,
        0,
        maj_lo,
        maj_hi,
        min_lo,
        min_hi,
        0,
        0,
        0,
        0,
        0,
        0,
    ]
}

#[cfg(any(unix, test))]
pub fn build_intern_atom_request(name: &str) -> Result<Vec<u8>, String> {
    let name_bytes = name.as_bytes();
    let name_len =
        u16::try_from(name_bytes.len()).map_err(|_| "X11 atom name too long".to_string())?;
    let pad = (4 - (name_bytes.len() % 4)) % 4;
    let total_bytes = 8 + name_bytes.len() + pad;
    let words =
        u16::try_from(total_bytes / 4).map_err(|_| "X11 InternAtom too long".to_string())?;
    let mut out = Vec::with_capacity(total_bytes);
    out.push(X11_OPCODE_INTERN_ATOM);
    out.push(0);
    out.extend_from_slice(&words.to_le_bytes());
    out.extend_from_slice(&name_len.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(name_bytes);
    out.resize(total_bytes, 0);
    Ok(out)
}

#[cfg(any(unix, test))]
pub fn build_wm_delete_send_event(
    window_id: u32,
    wm_protocols: u32,
    wm_delete_window: u32,
) -> [u8; 44] {
    let mut pkt = [0u8; 44];
    let [w0, w1] = X11_SEND_EVENT_WORDS.to_le_bytes();
    let [d0, d1, d2, d3] = window_id.to_le_bytes();
    let [p0, p1, p2, p3] = wm_protocols.to_le_bytes();
    let [m0, m1, m2, m3] = wm_delete_window.to_le_bytes();
    let header = [X11_OPCODE_SEND_EVENT, 0, w0, w1, d0, d1, d2, d3, 0, 0, 0, 0];
    let event_head = [
        X11_CLIENT_MESSAGE_EVENT,
        X11_CLIENT_MESSAGE_FORMAT_32,
        0,
        0,
        d0,
        d1,
        d2,
        d3,
        p0,
        p1,
        p2,
        p3,
        m0,
        m1,
        m2,
        m3,
    ];
    if let Some(dst) = pkt.get_mut(..12) {
        dst.copy_from_slice(&header);
    }
    if let Some(dst) = pkt.get_mut(12..28) {
        dst.copy_from_slice(&event_head);
    }
    pkt
}

#[cfg(any(unix, test))]
pub fn build_get_input_focus_request() -> [u8; 4] {
    [X11_OPCODE_GET_INPUT_FOCUS, 0, 1, 0]
}

#[cfg(any(unix, test))]
pub fn send_wm_delete_over_stream<S: Read + Write>(
    stream: &mut S,
    window_id: u32,
) -> Result<(), String> {
    let setup = build_setup_request();
    stream
        .write_all(&setup)
        .map_err(|e| format!("write X11 setup: {e}"))?;
    read_setup_reply(stream)?;
    let wm_protocols = intern_atom(stream, ATOM_WM_PROTOCOLS)?;
    let wm_delete = intern_atom(stream, ATOM_WM_DELETE_WINDOW)?;
    let send_ev = build_wm_delete_send_event(window_id, wm_protocols, wm_delete);
    stream
        .write_all(&send_ev)
        .map_err(|e| format!("write X11 SendEvent: {e}"))?;
    let sync_req = build_get_input_focus_request();
    stream
        .write_all(&sync_req)
        .map_err(|e| format!("write X11 sync: {e}"))?;
    stream
        .flush()
        .map_err(|e| format!("flush X11 stream: {e}"))?;
    // A synchronous GetInputFocus reply flushes SendEvent and surfaces X11 errors like BadWindow.
    let _ = read_x11_reply(stream, "SendEvent sync")?;
    Ok(())
}

#[cfg(any(unix, test))]
fn read_setup_reply<R: Read>(reader: &mut R) -> Result<(), String> {
    let mut head = [0u8; 8];
    reader
        .read_exact(&mut head)
        .map_err(|e| format!("read X11 setup header: {e}"))?;
    let [status, _, _, _, _, _, add_lo, add_hi] = head;
    let extra_bytes = usize::from(u16::from_le_bytes([add_lo, add_hi])) * 4;
    let mut body = vec![0u8; extra_bytes];
    if extra_bytes > 0 {
        reader
            .read_exact(&mut body)
            .map_err(|e| format!("read X11 setup body: {e}"))?;
    }
    if status != X11_SETUP_SUCCESS {
        return Err(format!("X11 setup rejected with status {status}"));
    }
    Ok(())
}

#[cfg(any(unix, test))]
fn intern_atom<S: Read + Write>(stream: &mut S, name: &str) -> Result<u32, String> {
    let req = build_intern_atom_request(name)?;
    stream
        .write_all(&req)
        .map_err(|e| format!("write InternAtom {name}: {e}"))?;
    let reply = read_x11_reply(stream, name)?;
    let [_, _, _, _, _, _, _, _, a0, a1, a2, a3, ..] = reply;
    let atom = u32::from_le_bytes([a0, a1, a2, a3]);
    if atom == 0 {
        return Err(format!("X11 atom '{name}' returned 0"));
    }
    Ok(atom)
}

#[cfg(any(unix, test))]
fn read_x11_reply<R: Read>(reader: &mut R, label: &str) -> Result<[u8; X11_REPLY_LEN], String> {
    for _ in 0..=X11_MAX_SKIPPED_EVENTS {
        let mut pkt = [0u8; X11_REPLY_LEN];
        reader
            .read_exact(&mut pkt)
            .map_err(|e| format!("read X11 reply ({label}): {e}"))?;
        let [kind, code, _, _, len0, len1, len2, len3, _, _, opcode, ..] = pkt;
        if kind == X11_REPLY_KIND_ERROR {
            return Err(format!(
                "X11 error during {label}: code={code} opcode={opcode}"
            ));
        }
        if kind == X11_REPLY_KIND_REPLY {
            let extra_words = u32::from_le_bytes([len0, len1, len2, len3]) as usize;
            if extra_words > 0 {
                let mut discard = vec![0u8; extra_words * 4];
                reader
                    .read_exact(&mut discard)
                    .map_err(|e| format!("read X11 extra bytes ({label}): {e}"))?;
            }
            return Ok(pkt);
        }
    }
    Err(format!("X11 reply missing after skipped events ({label})"))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    struct MockX11Stream {
        sent: Vec<u8>,
        replies: Cursor<Vec<u8>>,
    }

    impl MockX11Stream {
        fn new(replies: Vec<u8>) -> Self {
            Self {
                sent: Vec::new(),
                replies: Cursor::new(replies),
            }
        }
    }

    impl Read for MockX11Stream {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.replies.read(buf)
        }
    }

    impl Write for MockX11Stream {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.sent.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn atom_reply(atom: u32) -> [u8; 32] {
        let mut pkt = [0u8; 32];
        pkt[0] = X11_REPLY_KIND_REPLY;
        pkt[8..12].copy_from_slice(&atom.to_le_bytes());
        pkt
    }

    fn setup_ok_reply() -> Vec<u8> {
        let mut out = vec![X11_SETUP_SUCCESS, 0, 11, 0, 0, 0, 1, 0];
        out.extend_from_slice(&[0u8; 4]);
        out
    }

    #[test]
    fn parse_x11_display_number_accepts_local_and_rejects_remote() {
        assert_eq!(parse_x11_display_number(":95").expect("display"), 95);
        assert_eq!(parse_x11_display_number(":95.0").expect("screen"), 95);
        assert_eq!(parse_x11_display_number("unix:96.1").expect("unix"), 96);
        assert_eq!(
            x11_socket_path(":95").expect("path"),
            PathBuf::from("/tmp/.X11-unix/X95")
        );
        assert!(parse_x11_display_number("").is_err());
        assert!(parse_x11_display_number("host:0").is_err());
        assert!(parse_x11_display_number(":abc").is_err());
    }

    #[test]
    fn intern_atom_and_send_event_packets_match_x11_wire_format() {
        let req = build_intern_atom_request("WM_PROTOCOLS").expect("req");
        assert_eq!(req.len(), 20);
        assert_eq!(req[0], X11_OPCODE_INTERN_ATOM);
        assert_eq!(u16::from_le_bytes([req[2], req[3]]), 5);
        assert_eq!(u16::from_le_bytes([req[4], req[5]]), 12);

        let padded = build_intern_atom_request("ABCDE").expect("padded");
        assert_eq!(padded.len(), 16);
        assert_eq!(padded[13..16], [0, 0, 0]);

        let ev = build_wm_delete_send_event(0x0040_0001, 240, 241);
        assert_eq!(ev[0], X11_OPCODE_SEND_EVENT);
        assert_eq!(u16::from_le_bytes([ev[2], ev[3]]), 11);
        assert_eq!(
            u32::from_le_bytes([ev[4], ev[5], ev[6], ev[7]]),
            0x0040_0001
        );
        assert_eq!(u32::from_le_bytes([ev[8], ev[9], ev[10], ev[11]]), 0);
        assert_eq!(ev[12], X11_CLIENT_MESSAGE_EVENT);
        assert_eq!(ev[13], X11_CLIENT_MESSAGE_FORMAT_32);
        assert_eq!(
            u32::from_le_bytes([ev[16], ev[17], ev[18], ev[19]]),
            0x0040_0001
        );
        assert_eq!(u32::from_le_bytes([ev[20], ev[21], ev[22], ev[23]]), 240);
        assert_eq!(u32::from_le_bytes([ev[24], ev[25], ev[26], ev[27]]), 241);
    }

    #[test]
    fn send_wm_delete_over_stream_completes_handshake_and_surfaces_bad_window() {
        let mut replies = setup_ok_reply();
        replies.extend_from_slice(&atom_reply(301));
        replies.extend_from_slice(&atom_reply(302));
        replies.extend_from_slice(&atom_reply(1));
        let mut stream = MockX11Stream::new(replies);
        send_wm_delete_over_stream(&mut stream, 0x0040_0001).expect("wm delete ok");
        assert_eq!(stream.sent.len(), 12 + 20 + 24 + 44 + 4);

        let mut err_replies = setup_ok_reply();
        err_replies.extend_from_slice(&atom_reply(301));
        err_replies.extend_from_slice(&atom_reply(302));
        let mut bad_window = [0u8; 32];
        bad_window[0] = X11_REPLY_KIND_ERROR;
        bad_window[1] = 3;
        bad_window[10] = X11_OPCODE_SEND_EVENT;
        err_replies.extend_from_slice(&bad_window);
        let mut bad_stream = MockX11Stream::new(err_replies);
        let err = send_wm_delete_over_stream(&mut bad_stream, 0x0040_0001)
            .expect_err("BadWindow must fail");
        assert!(err.contains("code=3"), "unexpected err: {err}");
    }
}
