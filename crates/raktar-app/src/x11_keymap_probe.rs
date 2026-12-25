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

/// First query also opens the X11 connection and reads the keyboard mapping.
pub const X11_FIRST_QUERY_TIMEOUT: Duration = Duration::from_millis(250);

/// Upper bound for later X11 keymap queries before returning no answer.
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
    first_query_pending: bool,
}

#[cfg(any(target_os = "linux", test))]
impl ProbeClient {
    fn new(tx: SyncSender<ProbeRequest>, handle: Option<JoinHandle<()>>) -> Self {
        Self {
            tx,
            handle,
            pending_reply: None,
            first_query_pending: true,
        }
    }

    fn query(
        &mut self,
        key: TrackedKey,
        first_timeout: Duration,
        later_timeout: Duration,
    ) -> ClientQueryOutcome {
        match self.clear_pending_reply() {
            PendingStatus::StillPending => {
                return ClientQueryOutcome::Answer(ServerKeyState::NoAnswer);
            }
            PendingStatus::Disconnected => return ClientQueryOutcome::Disconnected,
            PendingStatus::Ready => {}
        }
        let timeout = if self.first_query_pending {
            first_timeout
        } else {
            later_timeout
        };
        let (reply_tx, reply_rx) = mpsc::sync_channel(PROBE_CHANNEL_CAPACITY);
        match self.tx.try_send(ProbeRequest { key, reply_tx }) {
            Ok(()) => {}
            Err(TrySendError::Disconnected(_)) => return ClientQueryOutcome::Disconnected,
            Err(TrySendError::Full(_)) => {
                return ClientQueryOutcome::Answer(ServerKeyState::NoAnswer);
            }
        }
        match reply_rx.recv_timeout(timeout) {
            Ok(state) => {
                self.first_query_pending = false;
                ClientQueryOutcome::Answer(state)
            }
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
            Ok(_stale) => {
                self.first_query_pending = false;
                PendingStatus::Ready
            }
            Err(TryRecvError::Disconnected) => PendingStatus::Disconnected,
        }
    }

    fn close(self) {
        let Self {
            tx,
            handle,
            pending_reply,
            first_query_pending: _,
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
                    self.state = ProbeState::Running(ProbeClient::new(tx, Some(handle)));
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
        match client.query(key, X11_FIRST_QUERY_TIMEOUT, X11_QUERY_TIMEOUT) {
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
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::{
        ClientQueryOutcome, PROBE_CHANNEL_CAPACITY, ProbeClient, ProbeRequest, ServerKeyState,
        TrackedKey, default_platform_probe,
    };

    #[cfg(target_os = "linux")]
    use super::{KeymapProbe, XcbKeymapProbe, fetch_keyboard_mapping};

    const RECOVERY_WAIT_LIMIT: Duration = Duration::from_secs(2);
    const POLL_STEP: Duration = Duration::from_millis(5);
    const FIRST_TIMEOUT_TEST_BUDGET: Duration = Duration::from_secs(2);
    const LATER_TIMEOUT_TEST_BUDGET: Duration = Duration::from_millis(30);
    const SLOW_START_STEP: Duration = Duration::from_millis(80);

    #[cfg(target_os = "linux")]
    const REQUIRE_X11_ENV: &str = "RAKTAR_REQUIRE_X11";
    #[cfg(target_os = "linux")]
    const X11_KEY_PRESS_TYPE: u8 = 2;
    #[cfg(target_os = "linux")]
    const X11_KEY_RELEASE_TYPE: u8 = 3;
    #[cfg(target_os = "linux")]
    const X11_EVENT_WAIT_LIMIT: Duration = Duration::from_secs(2);
    #[cfg(target_os = "linux")]
    const X11_REPEAT_WAIT_LIMIT: Duration = Duration::from_millis(1500);
    #[cfg(target_os = "linux")]
    const X11_TARGET_REPEAT_RELEASES: usize = 2;
    #[cfg(target_os = "linux")]
    const X11_TEST_WINDOW_SIZE: u16 = 10;

    #[test]
    fn default_platform_probe_matches_target_os() {
        assert_eq!(
            default_platform_probe().is_some(),
            cfg!(target_os = "linux")
        );
    }

    #[test]
    fn probe_client_uses_longer_timeout_for_first_query_then_shorter_timeout() {
        let (tx, rx) = mpsc::sync_channel::<ProbeRequest>(PROBE_CHANNEL_CAPACITY);
        let (gate_tx, gate_rx) = mpsc::sync_channel::<()>(1);
        let handle = thread::spawn(move || {
            let Ok(first) = rx.recv() else {
                return;
            };
            thread::sleep(SLOW_START_STEP);
            let answer = match first.key {
                TrackedKey::Enter => ServerKeyState::Down,
                TrackedKey::Space => ServerKeyState::Up,
            };
            let _ = first.reply_tx.send(answer);
            if let Ok(second) = rx.recv() {
                let _ = gate_rx.recv();
                let _ = second.reply_tx.send(ServerKeyState::Up);
            }
        });
        let mut client = ProbeClient::new(tx, Some(handle));
        let first = client.query(
            TrackedKey::Enter,
            FIRST_TIMEOUT_TEST_BUDGET,
            LATER_TIMEOUT_TEST_BUDGET,
        );
        assert_eq!(first, ClientQueryOutcome::Answer(ServerKeyState::Down));

        let second = client.query(
            TrackedKey::Space,
            FIRST_TIMEOUT_TEST_BUDGET,
            LATER_TIMEOUT_TEST_BUDGET,
        );
        assert_eq!(second, ClientQueryOutcome::Answer(ServerKeyState::NoAnswer));
        assert!(client.pending_reply.is_some());

        let _ = gate_tx.send(());
        client.close();
    }

    #[test]
    fn probe_client_times_out_skips_while_pending_and_recovers() {
        let (tx, rx) = mpsc::sync_channel::<ProbeRequest>(PROBE_CHANNEL_CAPACITY);
        let (gate_tx, gate_rx) = mpsc::sync_channel::<()>(1);
        let (answered_tx, answered_rx) = mpsc::sync_channel::<()>(1);
        let received = Arc::new(AtomicUsize::new(0));
        let received_worker = Arc::clone(&received);
        let handle = thread::spawn(move || {
            let Ok(first) = rx.recv() else {
                return;
            };
            received_worker.fetch_add(1, Ordering::SeqCst);
            let _ = gate_rx.recv();
            let _ = first.reply_tx.send(ServerKeyState::Down);
            let _ = answered_tx.send(());
            while let Ok(req) = rx.recv() {
                received_worker.fetch_add(1, Ordering::SeqCst);
                let _ = req.reply_tx.send(ServerKeyState::Up);
            }
        });
        let mut client = ProbeClient::new(tx, Some(handle));
        let first = client.query(
            TrackedKey::Enter,
            LATER_TIMEOUT_TEST_BUDGET,
            LATER_TIMEOUT_TEST_BUDGET,
        );
        assert_eq!(first, ClientQueryOutcome::Answer(ServerKeyState::NoAnswer));
        assert!(client.pending_reply.is_some());

        let second = client.query(
            TrackedKey::Space,
            LATER_TIMEOUT_TEST_BUDGET,
            LATER_TIMEOUT_TEST_BUDGET,
        );
        assert_eq!(second, ClientQueryOutcome::Answer(ServerKeyState::NoAnswer));
        assert!(client.pending_reply.is_some());
        assert_eq!(received.load(Ordering::SeqCst), 1);

        gate_tx.send(()).expect("release worker");
        answered_rx
            .recv_timeout(RECOVERY_WAIT_LIMIT)
            .expect("worker answered first request");

        let deadline = Instant::now() + RECOVERY_WAIT_LIMIT;
        let mut recovered = ClientQueryOutcome::Answer(ServerKeyState::NoAnswer);
        while Instant::now() < deadline {
            recovered = client.query(TrackedKey::Enter, RECOVERY_WAIT_LIMIT, RECOVERY_WAIT_LIMIT);
            if recovered == ClientQueryOutcome::Answer(ServerKeyState::Up) {
                break;
            }
            thread::sleep(POLL_STEP);
        }
        assert_eq!(recovered, ClientQueryOutcome::Answer(ServerKeyState::Up));
        assert_eq!(received.load(Ordering::SeqCst), 2);
        client.close();
    }

    #[test]
    fn probe_client_reports_disconnected_when_worker_exits() {
        let (tx, rx) = mpsc::sync_channel::<ProbeRequest>(PROBE_CHANNEL_CAPACITY);
        drop(rx);
        let mut client = ProbeClient::new(tx, None);
        let outcome = client.query(
            TrackedKey::Enter,
            LATER_TIMEOUT_TEST_BUDGET,
            LATER_TIMEOUT_TEST_BUDGET,
        );
        assert_eq!(outcome, ClientQueryOutcome::Disconnected);
        client.close();
    }

    #[test]
    fn probe_client_close_joins_when_no_pending_reply() {
        let (tx, rx) = mpsc::sync_channel::<ProbeRequest>(PROBE_CHANNEL_CAPACITY);
        let (exited_tx, exited_rx) = mpsc::sync_channel::<()>(1);
        let handle = thread::spawn(move || {
            while rx.recv().is_ok() {}
            let _ = exited_tx.send(());
        });
        let client = ProbeClient::new(tx, Some(handle));
        client.close();
        assert!(exited_rx.try_recv().is_ok());
    }

    #[cfg(target_os = "linux")]
    fn require_or_skip_x11_display(test_name: &str) -> bool {
        if std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty()) {
            return true;
        }
        if std::env::var_os(REQUIRE_X11_ENV).is_some_and(|v| !v.is_empty()) {
            panic!("{test_name}: {REQUIRE_X11_ENV} is set but DISPLAY is missing");
        }
        eprintln!("SKIPPED {test_name}: DISPLAY is not set");
        false
    }

    #[cfg(target_os = "linux")]
    struct FakeKeyReleaseGuard<'a> {
        conn: &'a xcb::Connection,
        root: xcb::x::Window,
        keycode: u8,
        pressed: bool,
    }

    #[cfg(target_os = "linux")]
    impl Drop for FakeKeyReleaseGuard<'_> {
        fn drop(&mut self) {
            if self.pressed {
                let _ = self.conn.send_and_check_request(&xcb::xtest::FakeInput {
                    r#type: X11_KEY_RELEASE_TYPE,
                    detail: self.keycode,
                    time: xcb::x::CURRENT_TIME,
                    root: self.root,
                    root_x: 0,
                    root_y: 0,
                    deviceid: 0,
                });
                let _ = self.conn.flush();
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn create_and_map_x11_window(
        conn: &xcb::Connection,
        screen_num: i32,
    ) -> (xcb::x::Window, xcb::x::Window) {
        let setup = conn.get_setup();
        let screen_index = usize::try_from(screen_num).unwrap_or(0);
        let screen = setup.roots().nth(screen_index).expect("X11 screen");
        let root = screen.root();
        let window: xcb::x::Window = conn.generate_id();
        let mask = xcb::x::EventMask::KEY_PRESS
            | xcb::x::EventMask::KEY_RELEASE
            | xcb::x::EventMask::STRUCTURE_NOTIFY;
        conn.send_and_check_request(&xcb::x::CreateWindow {
            depth: xcb::x::COPY_FROM_PARENT as u8,
            wid: window,
            parent: root,
            x: 0,
            y: 0,
            width: X11_TEST_WINDOW_SIZE,
            height: X11_TEST_WINDOW_SIZE,
            border_width: 0,
            class: xcb::x::WindowClass::InputOutput,
            visual: screen.root_visual(),
            value_list: &[
                xcb::x::Cw::OverrideRedirect(true),
                xcb::x::Cw::EventMask(mask),
            ],
        })
        .expect("create X11 test window");
        conn.send_and_check_request(&xcb::x::MapWindow { window })
            .expect("map X11 test window");
        (root, window)
    }

    #[cfg(target_os = "linux")]
    fn focus_and_enable_repeat(conn: &xcb::Connection, window: xcb::x::Window) {
        let deadline = Instant::now() + X11_EVENT_WAIT_LIMIT;
        while Instant::now() < deadline {
            if let Some(xcb::Event::X(xcb::x::Event::MapNotify(_))) =
                conn.poll_for_event().expect("poll MapNotify")
            {
                break;
            }
            thread::sleep(POLL_STEP);
        }
        conn.send_and_check_request(&xcb::x::SetInputFocus {
            revert_to: xcb::x::InputFocus::PointerRoot,
            focus: window,
            time: xcb::x::CURRENT_TIME,
        })
        .expect("focus X11 test window");
        let _ = conn.send_and_check_request(&xcb::x::ChangeKeyboardControl {
            value_list: &[xcb::x::Kb::AutoRepeatMode(xcb::x::AutoRepeatMode::On)],
        });
    }

    #[cfg(target_os = "linux")]
    fn send_fake_key(conn: &xcb::Connection, root: xcb::x::Window, event_type: u8, keycode: u8) {
        conn.send_and_check_request(&xcb::xtest::FakeInput {
            r#type: event_type,
            detail: keycode,
            time: xcb::x::CURRENT_TIME,
            root,
            root_x: 0,
            root_y: 0,
            deviceid: 0,
        })
        .expect("send XTEST FakeInput");
    }

    #[cfg(target_os = "linux")]
    fn wait_for_key_event(
        conn: &xcb::Connection,
        keycode: u8,
        want_press: bool,
        limit: Duration,
    ) -> bool {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            match conn.poll_for_event().expect("poll X11 key event") {
                Some(xcb::Event::X(xcb::x::Event::KeyPress(ev)))
                    if want_press && ev.detail() == keycode =>
                {
                    return true;
                }
                Some(xcb::Event::X(xcb::x::Event::KeyRelease(ev)))
                    if !want_press && ev.detail() == keycode =>
                {
                    return true;
                }
                Some(_) => {}
                None => thread::sleep(POLL_STEP),
            }
        }
        false
    }

    #[cfg(target_os = "linux")]
    fn count_repeat_releases_while_held(
        conn: &xcb::Connection,
        probe: &mut XcbKeymapProbe,
        keycode: u8,
    ) -> usize {
        let deadline = Instant::now() + X11_REPEAT_WAIT_LIMIT;
        let mut repeat_releases = 0;
        while Instant::now() < deadline && repeat_releases < X11_TARGET_REPEAT_RELEASES {
            match conn.poll_for_event().expect("poll X11 repeat event") {
                Some(xcb::Event::X(xcb::x::Event::KeyRelease(ev))) if ev.detail() == keycode => {
                    let state = probe.query_key_state(TrackedKey::Space);
                    assert_eq!(
                        state,
                        ServerKeyState::Down,
                        "X11 repeat release #{repeat_releases} reported {state:?} instead of Down"
                    );
                    repeat_releases += 1;
                }
                Some(_) => {}
                None => thread::sleep(POLL_STEP),
            }
        }
        repeat_releases
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn x11_real_query_keymap_runs_against_x_server() {
        if !require_or_skip_x11_display("x11_real_query_keymap_runs_against_x_server") {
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

    #[cfg(target_os = "linux")]
    #[test]
    fn x11_real_query_keymap_proves_held_space_under_xvfb() {
        if !require_or_skip_x11_display("x11_real_query_keymap_proves_held_space_under_xvfb") {
            return;
        }
        let (conn, screen_num) =
            xcb::Connection::connect_with_extensions(None, &[xcb::Extension::Test], &[])
                .expect("connect X11 test client with XTEST");
        let space_keycode = fetch_keyboard_mapping(&conn)
            .expect("read keyboard mapping")
            .space
            .first()
            .copied()
            .expect("mapped Space keycode");
        let (root, window) = create_and_map_x11_window(&conn, screen_num);
        focus_and_enable_repeat(&conn, window);
        let mut probe = XcbKeymapProbe::new();
        assert_eq!(probe.query_key_state(TrackedKey::Space), ServerKeyState::Up);

        let mut guard = FakeKeyReleaseGuard {
            conn: &conn,
            root,
            keycode: space_keycode,
            pressed: true,
        };
        send_fake_key(&conn, root, X11_KEY_PRESS_TYPE, space_keycode);
        assert!(wait_for_key_event(
            &conn,
            space_keycode,
            true,
            X11_EVENT_WAIT_LIMIT
        ));
        assert_eq!(
            probe.query_key_state(TrackedKey::Space),
            ServerKeyState::Down,
            "X11 must report Space Down after fake press"
        );
        let repeat_releases = count_repeat_releases_while_held(&conn, &mut probe, space_keycode);

        send_fake_key(&conn, root, X11_KEY_RELEASE_TYPE, space_keycode);
        guard.pressed = false;
        assert!(wait_for_key_event(
            &conn,
            space_keycode,
            false,
            X11_EVENT_WAIT_LIMIT
        ));
        assert_eq!(
            probe.query_key_state(TrackedKey::Space),
            ServerKeyState::Up,
            "X11 must report Space Up after fake release"
        );
        eprintln!(
            "x11_real_query_keymap_proves_held_space_under_xvfb: space_keycode={space_keycode} repeat_releases={repeat_releases} after_press=Down after_release=Up"
        );
        probe.close();
    }
}
