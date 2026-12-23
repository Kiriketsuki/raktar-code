use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use futures::io::AsyncRead;
use raktar_host::{HostEvent, OutputStream, ProcessId};
use tokio::sync::mpsc;
use tracing_subscriber::fmt::MakeWriter;

use super::HostOutputReader;
use super::routes::{
    EVENT_HOST_EVENT_DROPPED, PENDING_EVENT_LIMIT, RETIRED_ROUTE_LIMIT, Routes, lock_routes,
    register_route, remove_route, route_event,
};

#[derive(Clone)]
struct CaptureWriter {
    buffer: Arc<Mutex<Vec<u8>>>,
}

impl<'a> MakeWriter<'a> for CaptureWriter {
    type Writer = CaptureWriter;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

impl io::Write for CaptureWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self.buffer.lock() {
            Ok(mut buffer) => buffer.extend_from_slice(bytes),
            Err(poisoned) => poisoned.into_inner().extend_from_slice(bytes),
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn capture_logs(f: impl FnOnce()) -> String {
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let subscriber = tracing_subscriber::fmt()
        .json()
        .flatten_event(true)
        .with_current_span(false)
        .with_span_list(false)
        .with_target(false)
        .with_ansi(false)
        .with_writer(CaptureWriter {
            buffer: Arc::clone(&buffer),
        })
        .finish();
    tracing::subscriber::with_default(subscriber, f);
    let bytes = match buffer.lock() {
        Ok(buffer) => buffer.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    };
    String::from_utf8_lossy(&bytes).into_owned()
}

fn output_event(process_id: ProcessId, bytes: Vec<u8>) -> HostEvent {
    HostEvent::Output {
        process_id,
        stream: OutputStream::StandardOutput,
        bytes,
    }
}

fn send_exited_then_three_outputs(sender: &mpsc::UnboundedSender<HostEvent>) {
    let process_id = ProcessId(1);
    for event in [
        HostEvent::Exited {
            process_id,
            exit_code: Some(0),
        },
        output_event(process_id, b"first\n".to_vec()),
        output_event(process_id, b"second\n".to_vec()),
        output_event(process_id, b"third\n".to_vec()),
    ] {
        if sender.send(event).is_err() {
            panic!("send event");
        }
    }
}

fn read_ordered_bytes(reader: HostOutputReader) -> Vec<u8> {
    let mut reader = reader;
    let mut buf = [0u8; 4];
    let mut cx = Context::from_waker(Waker::noop());
    let mut collected = Vec::new();
    loop {
        match Pin::new(&mut reader).poll_read(&mut cx, &mut buf) {
            Poll::Ready(Ok(0)) => break,
            Poll::Ready(Ok(count)) => collected.extend_from_slice(&buf[..count]),
            other => panic!("unexpected poll: {other:?}"),
        }
    }
    collected
}

#[test]
fn output_after_exited_is_not_lost() {
    let (sender, receiver) = mpsc::unbounded_channel();
    send_exited_then_three_outputs(&sender);
    let collected = read_ordered_bytes(HostOutputReader::new(receiver));
    assert_eq!(collected, b"first\nsecond\nthird\n");
}

#[test]
fn ready_check_read_keeps_three_output_events_after_exited_in_order() {
    let (sender, receiver) = mpsc::unbounded_channel();
    send_exited_then_three_outputs(&sender);
    let collected = read_ordered_bytes(HostOutputReader::new(receiver));
    assert_eq!(collected, b"first\nsecond\nthird\n");
}

#[test]
fn pending_event_overflow_drops_events_with_a_warning_and_no_value() {
    let routes = Routes::default();
    let process_id = ProcessId(7);
    {
        let mut inner = lock_routes(&routes);
        let buffered = inner.pending.entry(process_id).or_default();
        for _ in 0..PENDING_EVENT_LIMIT {
            buffered.push(output_event(process_id, b"kept".to_vec()));
        }
    }
    let secret = "SECRET_PENDING_VALUE";
    let logs = capture_logs(|| {
        route_event(
            &routes,
            output_event(process_id, secret.as_bytes().to_vec()),
        );
        route_event(
            &routes,
            output_event(process_id, secret.as_bytes().to_vec()),
        );
    });
    assert_eq!(logs.matches(EVENT_HOST_EVENT_DROPPED).count(), 2);
    assert!(logs.contains("pending-event-limit"));
    assert!(!logs.contains(secret));
    let inner = lock_routes(&routes);
    assert_eq!(
        inner.pending.get(&process_id).map(Vec::len),
        Some(PENDING_EVENT_LIMIT)
    );
}

#[test]
fn event_after_remove_route_is_dropped() {
    let routes = Routes::default();
    let process_id = ProcessId(1);
    let (sender, _receiver) = mpsc::unbounded_channel();
    register_route(&mut lock_routes(&routes), process_id, sender);
    remove_route(&routes, process_id);
    route_event(&routes, output_event(process_id, b"late\n".to_vec()));
    let inner = lock_routes(&routes);
    assert!(inner.active.is_empty());
    assert!(inner.pending.is_empty());
}

#[test]
fn retired_routes_are_bounded_and_a_late_event_for_the_oldest_leaves_no_pending_entry() {
    let routes = Routes::default();
    let limit = u64::try_from(RETIRED_ROUTE_LIMIT).expect("limit fits");
    for raw in 1..=limit + 1 {
        remove_route(&routes, ProcessId(raw));
    }
    {
        let inner = lock_routes(&routes);
        assert_eq!(inner.retired.len(), RETIRED_ROUTE_LIMIT);
        assert_eq!(inner.retired_order.len(), RETIRED_ROUTE_LIMIT);
        assert!(!inner.retired.contains(&ProcessId(1)));
    }
    let oldest = ProcessId(1);
    let logs = capture_logs(|| {
        route_event(&routes, output_event(oldest, b"late\n".to_vec()));
    });
    assert_eq!(logs.matches(EVENT_HOST_EVENT_DROPPED).count(), 1);
    let inner = lock_routes(&routes);
    assert_eq!(inner.retired.len(), RETIRED_ROUTE_LIMIT);
    assert!(!inner.pending.contains_key(&oldest));
}
