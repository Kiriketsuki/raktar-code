//! X11 keymap probe boundary and Linux XCB client for issue #624.

#[cfg(any(target_os = "linux", test))]
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError};
#[cfg(any(target_os = "linux", test))]
use std::thread::JoinHandle;
use std::time::Duration;

use crate::x11_held_key_rule::{ServerKeyState, TrackedKey};
#[cfg(target_os = "linux")]
use crate::x11_held_key_rule::{
    TrackedKeycodes, extract_tracked_keycodes, server_state_from_keymap,
};

/// Upper bound for one X11 keymap query before returning no answer.
pub const X11_QUERY_TIMEOUT: Duration = Duration::from_millis(50);

#[cfg(any(target_os = "linux", test))]
const PROBE_CHANNEL_CAPACITY: usize = 1;

#[cfg(target_os = "linux")]
const PROBE_THREAD_NAME: &str = "x11-keymap-probe";

/// Platform boundary that asks the display server if a key is physically down.
pub trait KeymapProbe: 'static {
    fn query_key_state(&mut self, key: TrackedKey) -> ServerKeyState;

    fn close(&mut self) {}
}

/// Returns the default platform keymap probe when supported on this OS.
pub fn default_platform_probe() -> Option<Box<dyn KeymapProbe>> {
    #[cfg(target_os = "linux")]
    {
        Some(Box::new(XcbKeymapProbe::new()))
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

#[cfg(any(target_os = "linux", test))]
struct ProbeRequest {
    key: TrackedKey,
    reply_tx: SyncSender<ServerKeyState>,
}

#[cfg(any(target_os = "linux", test))]
enum PendingStatus {
    Ready,
    StillPending,
    Disconnected,
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClientQueryOutcome {
    Answer(ServerKeyState),
    Disconnected,
}

#[cfg(any(target_os = "linux", test))]
struct ProbeClient {
    tx: SyncSender<ProbeRequest>,
    handle: Option<JoinHandle<()>>,
    pending_reply: Option<Receiver<ServerKeyState>>,
}

#[cfg(any(target_os = "linux", test))]
impl ProbeClient {
    fn query(&mut self, key: TrackedKey, timeout: Duration) -> ClientQueryOutcome {
        match self.clear_pending_reply() {
            PendingStatus::StillPending => {
                return ClientQueryOutcome::Answer(ServerKeyState::NoAnswer);
            }
            PendingStatus::Disconnected => return ClientQueryOutcome::Disconnected,
            PendingStatus::Ready => {}
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel(PROBE_CHANNEL_CAPACITY);
        match self.tx.try_send(ProbeRequest { key, reply_tx }) {
            Ok(()) => {}
            Err(TrySendError::Disconnected(_)) => return ClientQueryOutcome::Disconnected,
            Err(TrySendError::Full(_)) => {
                return ClientQueryOutcome::Answer(ServerKeyState::NoAnswer);
            }
        }
        match reply_rx.recv_timeout(timeout) {
            Ok(state) => ClientQueryOutcome::Answer(state),
            Err(RecvTimeoutError::Timeout) => {
                // Keep the receiver so later calls skip blocking until the stuck reply lands.
                self.pending_reply = Some(reply_rx);
                ClientQueryOutcome::Answer(ServerKeyState::NoAnswer)
            }
            Err(RecvTimeoutError::Disconnected) => ClientQueryOutcome::Disconnected,
        }
    }

    fn clear_pending_reply(&mut self) -> PendingStatus {
        let Some(pending) = self.pending_reply.take() else {
            return PendingStatus::Ready;
        };
        match pending.try_recv() {
            Err(TryRecvError::Empty) => {
                self.pending_reply = Some(pending);
                PendingStatus::StillPending
            }
            Ok(_stale) => PendingStatus::Ready,
            Err(TryRecvError::Disconnected) => PendingStatus::Disconnected,
        }
    }

    fn close(self) {
        let Self {
            tx,
            handle,
            pending_reply,
        } = self;
        drop(tx);
        // Skip joining when a request timed out so shutdown never hangs on a stalled server.
        if pending_reply.is_none()
            && let Some(thread) = handle
        {
            let _ = thread.join();
        }
    }
}

#[cfg(target_os = "linux")]
enum ProbeState {
    Idle,
    Running(ProbeClient),
    Closed,
}

/// Safe XCB keymap probe backed by one lazy worker thread and connection.
#[cfg(target_os = "linux")]
pub struct XcbKeymapProbe {
    state: ProbeState,
}

#[cfg(target_os = "linux")]
impl Default for XcbKeymapProbe {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_os = "linux")]
impl XcbKeymapProbe {
    /// Creates an idle probe that opens the X11 connection on first query.
    pub fn new() -> Self {
        Self {
            state: ProbeState::Idle,
        }
    }

    fn ensure_running(&mut self) -> Option<&mut ProbeClient> {
        if matches!(self.state, ProbeState::Idle) {
            let (tx, rx) = mpsc::sync_channel(PROBE_CHANNEL_CAPACITY);
            let spawned = std::thread::Builder::new()
                .name(PROBE_THREAD_NAME.to_string())
                .spawn(move || run_xcb_probe_worker(rx));
            match spawned {
                Ok(handle) => {
                    self.state = ProbeState::Running(ProbeClient {
                        tx,
                        handle: Some(handle),
                        pending_reply: None,
                    });
                }
                Err(_) => {
                    self.state = ProbeState::Closed;
                    return None;
                }
            }
        }
        match &mut self.state {
            ProbeState::Running(client) => Some(client),
            ProbeState::Idle | ProbeState::Closed => None,
        }
    }
}

#[cfg(target_os = "linux")]
impl KeymapProbe for XcbKeymapProbe {
    fn query_key_state(&mut self, key: TrackedKey) -> ServerKeyState {
        let Some(client) = self.ensure_running() else {
            return ServerKeyState::NoAnswer;
        };
        match client.query(key, X11_QUERY_TIMEOUT) {
            ClientQueryOutcome::Answer(answer) => answer,
            ClientQueryOutcome::Disconnected => {
                self.state = ProbeState::Closed;
                ServerKeyState::NoAnswer
            }
        }
    }

    fn close(&mut self) {
        let previous = std::mem::replace(&mut self.state, ProbeState::Closed);
        if let ProbeState::Running(client) = previous {
            client.close();
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for XcbKeymapProbe {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(target_os = "linux")]
fn run_xcb_probe_worker(rx: Receiver<ProbeRequest>) {
    let Ok(first) = rx.recv() else {
        return;
    };
    let Ok((conn, _screen)) = xcb::Connection::connect(None) else {
        let _ = first.reply_tx.send(ServerKeyState::NoAnswer);
        return;
    };
    let Some(mut keycodes) = fetch_keyboard_mapping(&conn) else {
        let _ = first.reply_tx.send(ServerKeyState::NoAnswer);
        return;
    };
    if !handle_probe_request(&conn, &mut keycodes, first) {
        return;
    }
    while let Ok(req) = rx.recv() {
        if !handle_probe_request(&conn, &mut keycodes, req) {
            return;
        }
    }
}

#[cfg(target_os = "linux")]
fn handle_probe_request(
    conn: &xcb::Connection,
    keycodes: &mut TrackedKeycodes,
    req: ProbeRequest,
) -> bool {
    let Ok(keyboard_changed) = drain_mapping_notify(conn) else {
        let _ = req.reply_tx.send(ServerKeyState::NoAnswer);
        return false;
    };
    if keyboard_changed {
        let Some(updated) = fetch_keyboard_mapping(conn) else {
            let _ = req.reply_tx.send(ServerKeyState::NoAnswer);
            return false;
        };
        *keycodes = updated;
    }
    if keycodes.is_empty_for(req.key) {
        let _ = req.reply_tx.send(ServerKeyState::NoAnswer);
        return true;
    }
    let cookie = conn.send_request(&xcb::x::QueryKeymap {});
    match conn.wait_for_reply(cookie) {
        Ok(reply) => {
            let keys: &[u8] = reply.keys();
            let answer = server_state_from_keymap(keys, keycodes.for_key(req.key));
            let _ = req.reply_tx.send(answer);
            true
        }
        Err(_) => {
            let _ = req.reply_tx.send(ServerKeyState::NoAnswer);
            false
        }
    }
}

#[cfg(target_os = "linux")]
fn drain_mapping_notify(conn: &xcb::Connection) -> Result<bool, ()> {
    let mut keyboard_changed = false;
    loop {
        match conn.poll_for_event() {
            Ok(Some(event)) => {
                if let xcb::Event::X(xcb::x::Event::MappingNotify(notify)) = event
                    && notify.request() == xcb::x::Mapping::Keyboard
                {
                    keyboard_changed = true;
                }
            }
            Ok(None) => return Ok(keyboard_changed),
            Err(_) => return Err(()),
        }
    }
}

#[cfg(target_os = "linux")]
fn fetch_keyboard_mapping(conn: &xcb::Connection) -> Option<TrackedKeycodes> {
    let setup = conn.get_setup();
    let min_keycode = setup.min_keycode();
    let max_keycode = setup.max_keycode();
    if max_keycode < min_keycode {
        return None;
    }
    let span = u16::from(max_keycode) - u16::from(min_keycode) + 1;
    let count = u8::try_from(span).unwrap_or(u8::MAX);
    let cookie = conn.send_request(&xcb::x::GetKeyboardMapping {
        first_keycode: min_keycode,
        count,
    });
    let reply = conn.wait_for_reply(cookie).ok()?;
    Some(extract_tracked_keycodes(
        min_keycode,
        reply.keysyms_per_keycode(),
        reply.keysyms(),
    ))
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::{
        ClientQueryOutcome, PROBE_CHANNEL_CAPACITY, ProbeClient, ServerKeyState, TrackedKey,
        default_platform_probe,
    };

    #[cfg(target_os = "linux")]
    use super::{KeymapProbe, XcbKeymapProbe};

    #[test]
    fn default_platform_probe_matches_target_os() {
        assert_eq!(
            default_platform_probe().is_some(),
            cfg!(target_os = "linux")
        );
    }

    #[test]
    fn probe_client_times_out_skips_while_pending_and_recovers() {
        let (tx, rx) = mpsc::sync_channel(PROBE_CHANNEL_CAPACITY);
        let (gate_tx, gate_rx) = mpsc::sync_channel::<()>(1);
        let (answered_tx, answered_rx) = mpsc::sync_channel::<()>(1);
        let handle = thread::spawn(move || {
            let Ok(first) = rx.recv() else {
                return;
            };
            let _ = gate_rx.recv();
            let _ = first.reply_tx.send(ServerKeyState::Down);
            let _ = answered_tx.send(());
            while let Ok(req) = rx.recv() {
                let _ = req.reply_tx.send(ServerKeyState::Up);
            }
        });
        let mut client = ProbeClient {
            tx,
            handle: Some(handle),
            pending_reply: None,
        };
        let timeout = Duration::from_millis(120);
        let first = client.query(TrackedKey::Enter, timeout);
        assert_eq!(first, ClientQueryOutcome::Answer(ServerKeyState::NoAnswer));
        assert!(client.pending_reply.is_some());

        let started = Instant::now();
        let second = client.query(TrackedKey::Space, timeout);
        assert_eq!(second, ClientQueryOutcome::Answer(ServerKeyState::NoAnswer));
        assert!(started.elapsed() < Duration::from_millis(60));

        gate_tx.send(()).expect("release worker");
        answered_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("worker answered first request");
        // Yield briefly so the reply channel becomes observable to try_recv.
        thread::yield_now();
        let recovered = client.query(TrackedKey::Enter, Duration::from_millis(200));
        assert_eq!(recovered, ClientQueryOutcome::Answer(ServerKeyState::Up));
        client.close();
    }

    #[test]
    fn probe_client_reports_disconnected_when_worker_exits() {
        let (tx, rx) = mpsc::sync_channel(PROBE_CHANNEL_CAPACITY);
        drop(rx);
        let mut client = ProbeClient {
            tx,
            handle: None,
            pending_reply: None,
        };
        let outcome = client.query(TrackedKey::Enter, Duration::from_millis(20));
        assert_eq!(outcome, ClientQueryOutcome::Disconnected);
        client.close();
    }

    #[test]
    fn probe_client_close_joins_when_no_pending_reply() {
        let (tx, rx) = mpsc::sync_channel(PROBE_CHANNEL_CAPACITY);
        let (exited_tx, exited_rx) = mpsc::sync_channel::<()>(1);
        let handle = thread::spawn(move || {
            while rx.recv().is_ok() {}
            let _ = exited_tx.send(());
        });
        let client = ProbeClient {
            tx,
            handle: Some(handle),
            pending_reply: None,
        };
        client.close();
        assert!(exited_rx.try_recv().is_ok());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn x11_real_query_keymap_runs_against_x_server() {
        let has_display = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
        if !has_display {
            eprintln!("SKIPPED x11_real_query_keymap_runs_against_x_server: DISPLAY is not set");
            return;
        }
        let mut probe = XcbKeymapProbe::new();
        let enter = probe.query_key_state(TrackedKey::Enter);
        let space = probe.query_key_state(TrackedKey::Space);
        assert!(
            matches!(enter, ServerKeyState::Up | ServerKeyState::Down),
            "expected X11 keymap state for Enter, got {enter:?}"
        );
        assert!(
            matches!(space, ServerKeyState::Up | ServerKeyState::Down),
            "expected X11 keymap state for Space, got {space:?}"
        );
        probe.close();
    }
}
