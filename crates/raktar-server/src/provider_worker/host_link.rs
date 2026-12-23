use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};

use futures::io::{AsyncRead, AsyncWrite};
use raktar_host::{
    EnvironmentVariable, HostCall, HostConfig, HostEvent, HostHandle, HostReply, HostTask,
    OutputStream, ProcessId, StartProcess,
};
use raktar_messages::LocalAgentEnvironmentVariable;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const PENDING_EVENT_LIMIT: usize = 256;
const RETIRED_ROUTE_LIMIT: usize = 256;
const EVENT_HOST_EVENT_DROPPED: &str = "provider_worker_host_event_dropped";
const DROP_PENDING_LIMIT: &str = "pending-event-limit";
const DROP_ROUTE_CLOSED: &str = "route-closed";
const DROP_ROUTE_RETIRED: &str = "route-retired";

#[derive(Default)]
struct RoutesInner {
    active: HashMap<ProcessId, mpsc::UnboundedSender<HostEvent>>,
    pending: HashMap<ProcessId, Vec<HostEvent>>,
    retired: HashSet<ProcessId>,
    retired_order: VecDeque<ProcessId>,
}

type Routes = Arc<Mutex<RoutesInner>>;

#[derive(Clone)]
pub(crate) struct HostLink {
    handle: HostHandle,
    routes: Routes,
}

pub(crate) struct HostLinkTasks {
    pub(crate) links: HostLink,
    pub(crate) router_join: JoinHandle<()>,
    pub(crate) host_join: JoinHandle<()>,
}

pub(crate) fn spawn_host_link() -> HostLinkTasks {
    let HostTask {
        handle,
        events,
        join: host_join,
    } = raktar_host::spawn_host(HostConfig::default());
    let routes: Routes = Arc::new(Mutex::new(RoutesInner::default()));
    let router_routes = Arc::clone(&routes);
    let router_join = tokio::spawn(async move {
        let mut events = events;
        while let Some(event) = events.recv().await {
            route_event(&router_routes, event);
        }
    });
    HostLinkTasks {
        links: HostLink { handle, routes },
        router_join,
        host_join,
    }
}

fn route_event(routes: &Routes, event: HostEvent) {
    let process_id = event_process_id(&event);
    let mut inner = lock_routes(routes);
    if let Some(sender) = inner.active.get(&process_id).cloned() {
        drop(inner);
        if sender.send(event).is_err() {
            log_dropped_event(DROP_ROUTE_CLOSED);
        }
        return;
    }
    if inner.retired.contains(&process_id)
        || inner
            .retired_order
            .back()
            .is_some_and(|newest| process_id.0 <= newest.0)
    {
        drop(inner);
        log_dropped_event(DROP_ROUTE_RETIRED);
        return;
    }
    let at_limit = inner
        .pending
        .get(&process_id)
        .is_some_and(|buffered| buffered.len() >= PENDING_EVENT_LIMIT);
    if at_limit {
        drop(inner);
        log_dropped_event(DROP_PENDING_LIMIT);
        return;
    }
    inner.pending.entry(process_id).or_default().push(event);
}

fn log_dropped_event(reason: &'static str) {
    tracing::warn!(
        component = crate::logging::COMPONENT,
        event = EVENT_HOST_EVENT_DROPPED,
        reason = reason,
        message = "a host event was dropped"
    );
}

fn event_process_id(event: &HostEvent) -> ProcessId {
    match event {
        HostEvent::Output { process_id, .. } | HostEvent::Exited { process_id, .. } => *process_id,
    }
}

fn lock_routes(routes: &Routes) -> MutexGuard<'_, RoutesInner> {
    match routes.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub(crate) struct HostProcess {
    host: HostHandle,
    routes: Routes,
    process_id: ProcessId,
    grace_ms: u64,
    input: Option<HostInputWriter>,
    output: Option<HostOutputReader>,
    stopped: bool,
}

impl HostProcess {
    /// Start one process and register its event route before an event can be lost.
    pub(crate) async fn start(
        links: &HostLink,
        request: StartProcess,
        grace_ms: u64,
    ) -> Result<Self, String> {
        match links.handle.call(HostCall::StartProcess(request)).await {
            HostReply::ProcessStarted { process_id } => {
                let (sender, receiver) = mpsc::unbounded_channel();
                {
                    let mut inner = lock_routes(&links.routes);
                    unretire(&mut inner, process_id);
                    let buffered = inner.pending.remove(&process_id).unwrap_or_default();
                    for event in buffered {
                        if sender.send(event).is_err() {
                            break;
                        }
                    }
                    inner.active.insert(process_id, sender);
                }
                let (input_tx, input_rx) = mpsc::unbounded_channel();
                let writer_host = links.handle.clone();
                tokio::spawn(run_writer(writer_host, process_id, input_rx));
                Ok(Self {
                    host: links.handle.clone(),
                    routes: Arc::clone(&links.routes),
                    process_id,
                    grace_ms,
                    input: Some(HostInputWriter {
                        sender: Some(input_tx),
                    }),
                    output: Some(HostOutputReader::new(receiver)),
                    stopped: false,
                })
            }
            HostReply::Error { error } => Err(error.message().to_string()),
            _ => Err("process start failed".to_string()),
        }
    }

    pub(crate) fn take_io(&mut self) -> Option<(HostInputWriter, HostOutputReader)> {
        let input = self.input.take()?;
        let output = self.output.take()?;
        Some((input, output))
    }

    pub(crate) async fn stop(mut self) {
        self.stop_inner().await;
    }

    async fn stop_inner(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        self.input = None;
        self.output = None;
        // The process may already be gone, so this stop needs no reply.
        let _ = self
            .host
            .call(HostCall::StopProcess {
                process_id: self.process_id,
                grace_ms: self.grace_ms,
            })
            .await;
        remove_route(&self.routes, self.process_id);
    }
}

impl Drop for HostProcess {
    fn drop(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        self.input = None;
        self.output = None;
        let host = self.host.clone();
        let routes = Arc::clone(&self.routes);
        let process_id = self.process_id;
        let grace_ms = self.grace_ms;
        tokio::spawn(async move {
            // The dropped process may already be gone. Cleanup is best effort.
            let _ = host
                .call(HostCall::StopProcess {
                    process_id,
                    grace_ms,
                })
                .await;
            remove_route(&routes, process_id);
        });
    }
}

fn remove_route(routes: &Routes, process_id: ProcessId) {
    let mut inner = lock_routes(routes);
    inner.active.remove(&process_id);
    inner.pending.remove(&process_id);
    mark_retired(&mut inner, process_id);
}

fn unretire(inner: &mut RoutesInner, process_id: ProcessId) {
    if inner.retired.remove(&process_id) {
        inner.retired_order.retain(|id| *id != process_id);
    }
}

fn mark_retired(inner: &mut RoutesInner, process_id: ProcessId) {
    if !inner.retired.insert(process_id) {
        return;
    }
    inner.retired_order.push_back(process_id);
    while inner.retired.len() > RETIRED_ROUTE_LIMIT {
        let Some(oldest) = inner.retired_order.pop_front() else {
            break;
        };
        inner.retired.remove(&oldest);
    }
}

async fn run_writer(
    host: HostHandle,
    process_id: ProcessId,
    mut receiver: mpsc::UnboundedReceiver<Vec<u8>>,
) {
    while let Some(bytes) = receiver.recv().await {
        let reply = host.call(HostCall::WriteInput { process_id, bytes }).await;
        if !matches!(reply, HostReply::InputWritten) {
            break;
        }
    }
    // The process may have ended already. Close is best effort.
    let _ = host.call(HostCall::CloseInput { process_id }).await;
}

pub(crate) struct HostInputWriter {
    sender: Option<mpsc::UnboundedSender<Vec<u8>>>,
}

impl AsyncWrite for HostInputWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let Some(sender) = self.sender.as_ref() else {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        };
        if sender.send(buf.to_vec()).is_err() {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        }
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_close(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.sender = None;
        Poll::Ready(Ok(()))
    }
}

pub(crate) struct HostOutputReader {
    receiver: mpsc::UnboundedReceiver<HostEvent>,
    current: Vec<u8>,
    offset: usize,
    closed: bool,
}

impl HostOutputReader {
    fn new(receiver: mpsc::UnboundedReceiver<HostEvent>) -> Self {
        Self {
            receiver,
            current: Vec::new(),
            offset: 0,
            closed: false,
        }
    }
}

impl AsyncRead for HostOutputReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        loop {
            if self.offset < self.current.len() {
                let remaining = self.current.len().saturating_sub(self.offset);
                let count = remaining.min(buf.len());
                if count == 0 {
                    return Poll::Ready(Ok(0));
                }
                let source = self.current.get(self.offset..self.offset + count);
                let target = buf.get_mut(..count);
                let (Some(source), Some(target)) = (source, target) else {
                    return Poll::Ready(Err(io::ErrorKind::Other.into()));
                };
                target.copy_from_slice(source);
                self.offset += count;
                return Poll::Ready(Ok(count));
            }
            if self.closed {
                return Poll::Ready(Ok(0));
            }
            match self.receiver.poll_recv(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => {
                    self.closed = true;
                    return Poll::Ready(Ok(0));
                }
                Poll::Ready(Some(HostEvent::Output { stream, bytes, .. })) => {
                    if stream == OutputStream::StandardOutput {
                        self.current.extend_from_slice(&bytes);
                    }
                }
                Poll::Ready(Some(HostEvent::Exited { .. })) => {
                    // Spec 05 B151 note: an Output event can arrive after Exited.
                    // Accept it when it already arrived before closing the read side.
                    self.closed = true;
                    self.drain_exited_events();
                    if self.offset >= self.current.len() {
                        return Poll::Ready(Ok(0));
                    }
                }
            }
        }
    }
}

impl HostOutputReader {
    fn drain_exited_events(&mut self) {
        while let Ok(event) = self.receiver.try_recv() {
            self.accept_event(event);
        }
    }

    fn accept_event(&mut self, event: HostEvent) {
        if let HostEvent::Output {
            stream: OutputStream::StandardOutput,
            bytes,
            ..
        } = event
        {
            self.current.extend_from_slice(&bytes);
        }
    }
}

pub(crate) fn environment_variables(
    settings: &[LocalAgentEnvironmentVariable],
) -> Vec<EnvironmentVariable> {
    settings
        .iter()
        .map(|variable| EnvironmentVariable {
            name: variable.name.clone(),
            value: variable.value.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    use futures::io::AsyncRead;
    use raktar_host::{HostEvent, OutputStream, ProcessId};
    use tokio::sync::mpsc;
    use tracing_subscriber::fmt::MakeWriter;

    use super::{
        EVENT_HOST_EVENT_DROPPED, HostOutputReader, PENDING_EVENT_LIMIT, RETIRED_ROUTE_LIMIT,
        Routes, lock_routes, remove_route, route_event,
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

    #[test]
    fn output_after_exited_is_not_lost() {
        let (sender, receiver) = mpsc::unbounded_channel();
        for event in [
            HostEvent::Exited {
                process_id: ProcessId(1),
                exit_code: Some(0),
            },
            HostEvent::Output {
                process_id: ProcessId(1),
                stream: OutputStream::StandardOutput,
                bytes: b"first\n".to_vec(),
            },
            HostEvent::Output {
                process_id: ProcessId(1),
                stream: OutputStream::StandardOutput,
                bytes: b"second\n".to_vec(),
            },
            HostEvent::Output {
                process_id: ProcessId(1),
                stream: OutputStream::StandardOutput,
                bytes: b"third\n".to_vec(),
            },
        ] {
            if sender.send(event).is_err() {
                panic!("send event");
            }
        }
        let mut reader = HostOutputReader::new(receiver);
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
        {
            let mut inner = lock_routes(&routes);
            inner.active.insert(process_id, sender);
        }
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
}
