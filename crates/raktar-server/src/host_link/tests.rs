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
    DROP_NO_ROUTE, EVENT_HOST_EVENT_DROPPED, PENDING_EVENT_LIMIT, Routes, StartGuard, lock_routes,
    remove_route, route_event,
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
    let _start = StartGuard::begin(&routes);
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
fn event_with_no_route_and_no_start_in_flight_clears_waiting_map_and_logs_no_value() {
    let routes = Routes::default();
    let process_id = ProcessId(1);
    let other = ProcessId(2);
    {
        let mut inner = lock_routes(&routes);
        inner
            .pending
            .insert(other, vec![output_event(other, b"stale\n".to_vec())]);
    }
    remove_route(&routes, process_id);
    let secret = "SECRET_LATE_VALUE";
    let logs = capture_logs(|| {
        route_event(
            &routes,
            output_event(process_id, secret.as_bytes().to_vec()),
        );
    });
    assert_eq!(logs.matches(EVENT_HOST_EVENT_DROPPED).count(), 1);
    assert!(logs.contains(DROP_NO_ROUTE));
    assert!(!logs.contains(secret));
    let inner = lock_routes(&routes);
    assert!(inner.active.is_empty());
    assert!(inner.pending.is_empty());
}

#[test]
fn second_agent_start_and_end_while_first_registers_keeps_first_output() {
    let routes = Routes::default();
    let first_id = ProcessId(1);
    let second_id = ProcessId(2);
    let first_start = StartGuard::begin(&routes);
    route_event(&routes, output_event(first_id, b"first\n".to_vec()));
    let second_start = StartGuard::begin(&routes);
    let (second_sender, mut second_receiver) = mpsc::unbounded_channel();
    second_start.register(second_id, second_sender);
    route_event(&routes, output_event(second_id, b"second\n".to_vec()));
    assert_eq!(
        second_receiver.try_recv().ok(),
        Some(output_event(second_id, b"second\n".to_vec()))
    );
    remove_route(&routes, second_id);
    let (first_sender, mut first_receiver) = mpsc::unbounded_channel();
    first_start.register(first_id, first_sender);
    assert_eq!(
        first_receiver.try_recv().ok(),
        Some(output_event(first_id, b"first\n".to_vec()))
    );
}
