//! Bounded line framing of agent output and the initialize reply version gate.
//!
//! Rules: spec 05 B88 to B92, B112, B113 and E18.

use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};

use futures::io::AsyncRead;
use serde_json::{Map, Value};

use crate::error::AcpError;
use crate::{MAX_AGENT_LINE_BYTES, MAX_INITIALIZE_REPLY_BYTES};

const READ_CHUNK_BYTES: usize = 8 * 1024;
const RESULT_FIELD: &str = "result";
const PROTOCOL_VERSION_FIELD: &str = "protocolVersion";
const INFO_FIELD: &str = "info";
const NAME_FIELD: &str = "name";
const VERSION_FIELD: &str = "version";
const VERSION_ONE: u64 = 1;

/// First read-path failure recorded for the connection.
#[derive(Clone, Default)]
pub(crate) struct ReadFailure {
    inner: Arc<Mutex<Option<AcpError>>>,
}

impl ReadFailure {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn record(&self, error: AcpError) {
        let mut inner = self.lock();
        if inner.is_none() {
            *inner = Some(error);
        }
    }

    pub(crate) fn error(&self) -> Option<AcpError> {
        self.lock().clone()
    }

    fn lock(&self) -> MutexGuard<'_, Option<AcpError>> {
        match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

/// Agent output stream with bounded lines and the initialize version gate.
pub(crate) struct ReadPath<R> {
    inner: Pin<Box<R>>,
    failure: ReadFailure,
    line: Vec<u8>,
    carry: Vec<u8>,
    out: Vec<u8>,
    out_pos: usize,
    initialized: bool,
    eof: bool,
}

impl<R> ReadPath<R> {
    pub(crate) fn new(inner: R, failure: ReadFailure) -> Self {
        Self {
            inner: Box::pin(inner),
            failure,
            line: Vec::new(),
            carry: Vec::new(),
            out: Vec::new(),
            out_pos: 0,
            initialized: false,
            eof: false,
        }
    }
}

impl<R> Unpin for ReadPath<R> {}

impl<R: AsyncRead> AsyncRead for ReadPath<R> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        loop {
            if this.out_pos < this.out.len() {
                return Poll::Ready(Ok(this.copy_out(buf)));
            }
            if this.eof {
                if this.line.is_empty() {
                    return Poll::Ready(Ok(0));
                }
                if let Err(error) = this.finish_line(false) {
                    return this.reject(error);
                }
                continue;
            }
            if !this.carry.is_empty() {
                let carry = std::mem::take(&mut this.carry);
                if let Err(error) = this.feed(&carry) {
                    return this.reject(error);
                }
                continue;
            }
            let mut chunk = [0u8; READ_CHUNK_BYTES];
            match this.inner.as_mut().poll_read(cx, &mut chunk) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                Poll::Ready(Ok(0)) => this.eof = true,
                Poll::Ready(Ok(count)) => {
                    if let Err(error) = this.feed(&chunk[..count]) {
                        return this.reject(error);
                    }
                }
            }
        }
    }
}

impl<R> ReadPath<R> {
    fn copy_out(&mut self, buf: &mut [u8]) -> usize {
        let remaining = self.out.len() - self.out_pos;
        let count = remaining.min(buf.len());
        buf[..count].copy_from_slice(&self.out[self.out_pos..self.out_pos + count]);
        self.out_pos += count;
        if self.out_pos == self.out.len() {
            self.out.clear();
            self.out_pos = 0;
        }
        count
    }

    fn reject<T>(&mut self, error: AcpError) -> Poll<io::Result<T>> {
        let tag = error.tag();
        self.failure.record(error);
        Poll::Ready(Err(io::Error::new(io::ErrorKind::InvalidData, tag)))
    }

    fn feed(&mut self, bytes: &[u8]) -> Result<(), AcpError> {
        for (index, byte) in bytes.iter().copied().enumerate() {
            if byte == b'\n' {
                self.finish_line(true)?;
                self.carry.extend_from_slice(&bytes[index + 1..]);
                return Ok(());
            }
            self.push_byte(byte)?;
        }
        Ok(())
    }

    fn push_byte(&mut self, byte: u8) -> Result<(), AcpError> {
        self.line.push(byte);
        let len = self.line.len();
        let within_bound =
            len <= MAX_AGENT_LINE_BYTES || (len == MAX_AGENT_LINE_BYTES + 1 && byte == b'\r');
        if !within_bound {
            return Err(AcpError::TransportClosed);
        }
        Ok(())
    }

    fn finish_line(&mut self, terminated_by_newline: bool) -> Result<(), AcpError> {
        let raw = std::mem::take(&mut self.line);
        let content_len = if terminated_by_newline && raw.last() == Some(&b'\r') {
            raw.len() - 1
        } else {
            raw.len()
        };
        if content_len > MAX_AGENT_LINE_BYTES {
            return Err(AcpError::TransportClosed);
        }
        let mut out = match normalize_line(&raw, &mut self.initialized)? {
            Some(line) => line,
            None => raw,
        };
        out.push(b'\n');
        self.out = out;
        self.out_pos = 0;
        Ok(())
    }
}

fn normalize_line(line: &[u8], initialized: &mut bool) -> Result<Option<Vec<u8>>, AcpError> {
    if *initialized || line.len() > MAX_INITIALIZE_REPLY_BYTES {
        return Ok(None);
    }
    let Ok(mut value) = serde_json::from_slice::<Value>(line) else {
        return Ok(None);
    };
    let Some(result) = value.get(RESULT_FIELD).and_then(Value::as_object) else {
        return Ok(None);
    };
    let Some(version) = result.get(PROTOCOL_VERSION_FIELD) else {
        return Ok(None);
    };
    if !version.is_i64() && !version.is_u64() {
        return Err(AcpError::MalformedFrame);
    }
    if is_version_2_mark(result) {
        return Err(AcpError::ProtocolVersion2);
    }
    *initialized = true;
    if version.as_i64() == Some(VERSION_ONE as i64) || version.as_u64() == Some(VERSION_ONE) {
        return Ok(None);
    }
    let Some(result) = value.get_mut(RESULT_FIELD).and_then(Value::as_object_mut) else {
        return Err(AcpError::MalformedFrame);
    };
    result.insert(PROTOCOL_VERSION_FIELD.to_owned(), Value::from(VERSION_ONE));
    serde_json::to_vec(&value)
        .map(Some)
        .map_err(|_| AcpError::Internal)
}

fn is_version_2_mark(result: &Map<String, Value>) -> bool {
    let Some(info) = result.get(INFO_FIELD).and_then(Value::as_object) else {
        return false;
    };
    info.get(NAME_FIELD).is_some_and(Value::is_string)
        && info.get(VERSION_FIELD).is_some_and(Value::is_string)
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};

    use futures::io::AsyncRead;
    use serde_json::Value;

    use super::{ReadFailure, ReadPath, normalize_line};
    use crate::error::AcpError;
    use crate::{MAX_AGENT_LINE_BYTES, MAX_INITIALIZE_REPLY_BYTES};

    fn response(result: &str) -> Vec<u8> {
        format!(r#"{{"jsonrpc":"2.0","id":"1","result":{result}}}"#).into_bytes()
    }

    fn protocol_version(line: &[u8]) -> Value {
        let value: Value = serde_json::from_slice(line).expect("json line");
        value["result"]["protocolVersion"].clone()
    }

    #[test]
    fn b88_b90_version_1_number_2_sets_number_to_1() {
        let input = response(
            r#"{"protocolVersion":2,"agentCapabilities":{},"agentInfo":{"name":"a","version":"1"}}"#,
        );
        let mut initialized = false;
        let output = normalize_line(&input, &mut initialized)
            .expect("normalize")
            .expect("changed line");
        assert!(initialized);
        assert_eq!(protocol_version(&output), 1);
    }

    #[test]
    fn b88_b90_version_1_number_1_passes_unchanged() {
        let input = response(
            r#"{"protocolVersion":1,"agentCapabilities":{},"agentInfo":{"name":"a","version":"1"}}"#,
        );
        let mut initialized = false;
        let output = normalize_line(&input, &mut initialized).expect("normalize");
        assert!(initialized);
        assert!(output.is_none());
    }

    #[test]
    fn b89_b92_version_2_mark_is_refused() {
        let input = response(
            r#"{"protocolVersion":2,"info":{"name":"a","version":"1"},"agentInfo":{"name":"a","version":"1"}}"#,
        );
        let mut initialized = false;
        let error = normalize_line(&input, &mut initialized).expect_err("version 2 mark");
        assert_eq!(error, AcpError::ProtocolVersion2);
        assert!(!initialized);
    }

    #[test]
    fn b89_info_with_another_shape_is_not_a_mark() {
        let input = response(
            r#"{"protocolVersion":2,"info":{"name":"a","version":1},"agentInfo":{"name":"a","version":"1"}}"#,
        );
        let mut initialized = false;
        let output = normalize_line(&input, &mut initialized)
            .expect("normalize")
            .expect("changed line");
        assert!(initialized);
        assert_eq!(protocol_version(&output), 1);
    }

    #[test]
    fn b89_capabilities_is_not_a_mark() {
        let input = response(
            r#"{"protocolVersion":2,"capabilities":{},"agentInfo":{"name":"a","version":"1"}}"#,
        );
        let mut initialized = false;
        let output = normalize_line(&input, &mut initialized)
            .expect("normalize")
            .expect("changed line");
        assert!(initialized);
        assert_eq!(protocol_version(&output), 1);
    }

    #[test]
    fn b91_non_integer_protocol_version_is_a_malformed_frame() {
        let input = response(
            r#"{"protocolVersion":"1","agentCapabilities":{},"agentInfo":{"name":"a","version":"1"}}"#,
        );
        let mut initialized = false;
        let error = normalize_line(&input, &mut initialized).expect_err("non-integer version");
        assert_eq!(error, AcpError::MalformedFrame);
        assert!(!initialized);
    }

    #[test]
    fn b88_version_gate_stops_after_initialize_reply() {
        let input = response(r#"{"protocolVersion":2,"info":{"name":"a","version":"1"}}"#);
        let mut initialized = true;
        let output = normalize_line(&input, &mut initialized).expect("passthrough");
        assert!(output.is_none());
    }

    #[test]
    fn non_json_line_passes_unchanged_before_initialize_reply() {
        let mut initialized = false;
        let output = normalize_line(b"log line", &mut initialized).expect("passthrough");
        assert!(output.is_none());
        assert!(!initialized);
    }

    fn response_padded_to(result: &str, length: usize) -> Vec<u8> {
        let mut line = response(result);
        assert!(line.len() <= length);
        line.resize(length, b' ');
        line
    }

    #[test]
    fn owner_note_line_at_initialize_limit_is_parsed() {
        let input = response_padded_to(
            r#"{"protocolVersion":2,"agentCapabilities":{},"agentInfo":{"name":"a","version":"1"}}"#,
            MAX_INITIALIZE_REPLY_BYTES,
        );
        let mut initialized = false;
        let output = normalize_line(&input, &mut initialized)
            .expect("normalize")
            .expect("changed line");
        assert!(initialized);
        assert_eq!(protocol_version(&output), 1);
    }

    #[test]
    fn owner_note_line_past_initialize_limit_is_not_parsed() {
        let input = response_padded_to(
            r#"{"protocolVersion":2,"info":{"name":"a","version":"1"}}"#,
            MAX_INITIALIZE_REPLY_BYTES + 1,
        );
        let mut initialized = false;
        let output = normalize_line(&input, &mut initialized).expect("skip parse");
        assert!(output.is_none());
        assert!(!initialized);

        let next = response(
            r#"{"protocolVersion":2,"agentCapabilities":{},"agentInfo":{"name":"a","version":"1"}}"#,
        );
        let output = normalize_line(&next, &mut initialized)
            .expect("normalize")
            .expect("changed line");
        assert!(initialized);
        assert_eq!(protocol_version(&output), 1);
    }

    struct OverBoundReader {
        emitted: usize,
        total: usize,
    }

    impl AsyncRead for OverBoundReader {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            buf: &mut [u8],
        ) -> Poll<io::Result<usize>> {
            if self.emitted >= self.total {
                return Poll::Pending;
            }
            let count = (self.total - self.emitted).min(buf.len());
            buf[..count].fill(b'x');
            self.emitted += count;
            Poll::Ready(Ok(count))
        }
    }

    #[test]
    fn b113_over_bound_line_fails_before_line_end() {
        let failure = ReadFailure::new();
        let reader = OverBoundReader {
            emitted: 0,
            total: MAX_AGENT_LINE_BYTES + 1,
        };
        let mut path = Box::pin(ReadPath::new(reader, failure.clone()));
        let mut buf = [0u8; 64];
        let mut cx = Context::from_waker(Waker::noop());
        let poll = path.as_mut().poll_read(&mut cx, &mut buf);
        assert!(matches!(poll, Poll::Ready(Err(_))));
        assert_eq!(failure.error(), Some(AcpError::TransportClosed));
    }

    struct BytesReader {
        bytes: Vec<u8>,
        position: usize,
    }

    impl BytesReader {
        fn new(bytes: Vec<u8>) -> Self {
            Self { bytes, position: 0 }
        }
    }

    impl AsyncRead for BytesReader {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            buf: &mut [u8],
        ) -> Poll<io::Result<usize>> {
            let remaining = self.bytes.len() - self.position;
            if remaining == 0 {
                return Poll::Ready(Ok(0));
            }
            let count = remaining.min(buf.len());
            let start = self.position;
            buf[..count].copy_from_slice(&self.bytes[start..start + count]);
            self.position += count;
            Poll::Ready(Ok(count))
        }
    }

    fn read_all(bytes: Vec<u8>) -> Result<Vec<u8>, AcpError> {
        let failure = ReadFailure::new();
        let mut path = ReadPath::new(BytesReader::new(bytes), failure.clone());
        let mut output = Vec::new();
        let result = futures::executor::block_on(futures::io::AsyncReadExt::read_to_end(
            &mut path,
            &mut output,
        ));
        match result {
            Ok(_) => Ok(output),
            Err(_) => Err(failure.error().unwrap_or(AcpError::Internal)),
        }
    }

    #[test]
    fn b112_crlf_line_at_bound_passes() {
        let mut line = vec![b'a'; MAX_AGENT_LINE_BYTES];
        line.extend_from_slice(b"\r\n");
        let output = read_all(line).expect("line at bound with crlf");
        assert_eq!(output.len(), MAX_AGENT_LINE_BYTES + 2);
        assert!(output.ends_with(b"\r\n"));
    }

    #[test]
    fn b112_crlf_line_one_byte_over_bound_fails() {
        let mut line = vec![b'a'; MAX_AGENT_LINE_BYTES + 1];
        line.extend_from_slice(b"\r\n");
        let error = read_all(line).expect_err("line over bound with crlf");
        assert_eq!(error, AcpError::TransportClosed);
    }

    #[test]
    fn b112_only_the_trailing_crlf_carriage_return_is_excluded() {
        let mut line = vec![b'a'; MAX_AGENT_LINE_BYTES];
        line.extend_from_slice(b"\r\r\n");
        let error = read_all(line).expect_err("two carriage returns before line end");
        assert_eq!(error, AcpError::TransportClosed);
    }

    #[test]
    fn b112_carriage_returns_inside_the_line_count_toward_bound() {
        let mut line = vec![b'\r'; MAX_AGENT_LINE_BYTES + 2];
        line.push(b'\n');
        let error = read_all(line).expect_err("carriage returns over bound");
        assert_eq!(error, AcpError::TransportClosed);
    }
}
