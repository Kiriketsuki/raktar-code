//! Minimal `ConnectionClient` + `StreamController` bridge for Case (e): same identity at a new address.

use std::pin::pin;
use std::sync::mpsc::Receiver;
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::Instant;

use raktar_app::local_connection::LocalConnectionView;
use raktar_app::shell_runner::{ShellEvent, ShellSnapshot};
use raktar_app::startup_secret::StartupSecret;
use raktar_app::stream_controller::{StreamAction, StreamController};
use raktar_client::{
    CatalogPhase, CatalogStreamEvent, ConnectionClient, ConnectionState, ConnectionUpdate,
    Subscription, ThreadStreamEvent,
};

use super::identity_relay::{POLL_STEP, THREAD_ID, WAIT_LIMIT, start_raw_client};

fn drain_sub<E>(slot: &mut Option<Subscription<E>>, is_term: fn(&E) -> bool, closed: E) -> Vec<E> {
    let (mut out, mut done) = (Vec::new(), false);
    if let Some(sub) = slot.as_mut() {
        let mut cx = Context::from_waker(Waker::noop());
        while let Poll::Ready(item) = pin!(sub.next()).as_mut().poll(&mut cx) {
            let Some(event) = item else {
                out.push(closed);
                done = true;
                break;
            };
            done = is_term(&event);
            out.push(event);
            if done {
                break;
            }
        }
    }
    if done {
        *slot = None;
    }
    out
}

fn close_sub<E>(slot: &mut Option<Subscription<E>>) {
    if let Some(sub) = slot.take() {
        let _ = sub.unsubscribe();
    }
}

pub struct StreamBridge {
    client: Option<ConnectionClient>,
    updates: Receiver<ConnectionUpdate>,
    pub view: LocalConnectionView,
    last_conn: ConnectionState,
    pub streams: StreamController,
    cat_sub: Option<Subscription<CatalogStreamEvent>>,
    thr_sub: Option<Subscription<ThreadStreamEvent>>,
    cat_rev: Option<u64>,
    thr_rev: Option<u64>,
    seen_updates: Vec<ConnectionUpdate>,
}

impl StreamBridge {
    pub fn start(base_url: &str, secret: StartupSecret) -> Self {
        let (client, updates) = start_raw_client(base_url, secret);
        let mut bridge = Self {
            client: Some(client),
            updates,
            view: LocalConnectionView::initial(),
            last_conn: ConnectionState::Connecting,
            streams: StreamController::new(),
            cat_sub: None,
            thr_sub: None,
            cat_rev: None,
            thr_rev: None,
            seen_updates: Vec::new(),
        };
        let actions = bridge.streams.start(Instant::now());
        bridge.run_actions(actions);
        bridge
    }

    pub fn snapshot(&self) -> ShellSnapshot {
        ShellSnapshot {
            view: self.view.clone(),
            server_ready: true,
            readiness_seen: true,
        }
    }

    pub fn poll(&mut self, now: Instant) -> Vec<ShellEvent> {
        let mut events = Vec::new();
        while let Ok(update) = self.updates.try_recv() {
            self.seen_updates.push(update.clone());
            self.view = self.view.clone().apply_update(update);
            self.streams.set_identity(self.view.identity.as_deref());
            if let Some(client) = self.client.as_ref() {
                self.streams
                    .set_profile(client.profile_stamp_with_generation().1);
            }
            self.apply_conn(self.view.state, now);
            events.push(ShellEvent::Snapshot(self.snapshot()));
        }
        self.pump_streams(now);
        let actions = self.streams.tick(now);
        self.run_actions(actions);
        self.collect_events(events)
    }

    fn pump_streams(&mut self, now: Instant) {
        let cat_events = drain_sub(
            &mut self.cat_sub,
            |e| {
                matches!(
                    e,
                    CatalogStreamEvent::Error(_)
                        | CatalogStreamEvent::Closed
                        | CatalogStreamEvent::Failed(_)
                )
            },
            CatalogStreamEvent::Closed,
        );
        for event in cat_events {
            let actions = self.streams.catalog_event(event, now);
            self.run_actions(actions);
        }
        let thr_events = drain_sub(
            &mut self.thr_sub,
            |e| {
                matches!(
                    e,
                    ThreadStreamEvent::Error(_)
                        | ThreadStreamEvent::Closed
                        | ThreadStreamEvent::Failed(_)
                )
            },
            ThreadStreamEvent::Closed,
        );
        for event in thr_events {
            let actions = self.streams.thread_event(event, now);
            self.run_actions(actions);
        }
    }

    fn apply_conn(&mut self, state: ConnectionState, now: Instant) {
        let previous = self.last_conn;
        if previous == state {
            return;
        }
        self.last_conn = state;
        let actions =
            if previous == ConnectionState::Connected && state != ConnectionState::Connected {
                close_sub(&mut self.cat_sub);
                close_sub(&mut self.thr_sub);
                self.streams.connection_lost(now)
            } else if state == ConnectionState::Connected {
                self.streams.connection_ready(now)
            } else {
                Vec::new()
            };
        self.run_actions(actions);
    }

    fn run_actions(&mut self, actions: Vec<StreamAction>) {
        for action in actions {
            match action {
                StreamAction::SubscribeCatalog(cursor) => self.open_catalog(cursor),
                StreamAction::ReloadCatalog => self.open_catalog(None),
                StreamAction::CloseCatalog => close_sub(&mut self.cat_sub),
                StreamAction::SubscribeThread {
                    thread_id,
                    cursor,
                    stream_text,
                } => self.open_thread(&thread_id, cursor, stream_text),
                StreamAction::UnsubscribeThread => close_sub(&mut self.thr_sub),
            }
        }
    }

    fn open_catalog(&mut self, cursor: Option<u64>) {
        close_sub(&mut self.cat_sub);
        if let Some(client) = self.client.as_ref() {
            match client.subscribe_catalog(cursor) {
                Ok(sub) => self.cat_sub = Some(sub),
                Err(_) => {
                    let actions = self
                        .streams
                        .catalog_event(CatalogStreamEvent::Closed, Instant::now());
                    self.run_actions(actions);
                }
            }
        }
    }

    fn open_thread(&mut self, thread_id: &str, cursor: Option<u64>, stream_text: bool) {
        close_sub(&mut self.thr_sub);
        if let Some(client) = self.client.as_ref() {
            match client.subscribe_thread(thread_id, cursor, stream_text) {
                Ok(sub) => self.thr_sub = Some(sub),
                Err(_) => {
                    let actions = self
                        .streams
                        .thread_event(ThreadStreamEvent::Closed, Instant::now());
                    self.run_actions(actions);
                }
            }
        }
    }

    fn collect_events(&mut self, mut events: Vec<ShellEvent>) -> Vec<ShellEvent> {
        let (cat, thr) = (
            self.streams.catalog_revision(),
            self.streams.thread_revision(),
        );
        if self.cat_rev.replace(cat) != Some(cat) {
            events.push(ShellEvent::Catalog {
                environment_id: self.streams.identity().map(str::to_string),
                data: self.streams.catalog_data(),
            });
        }
        if self.thr_rev.replace(thr) != Some(thr) {
            events.push(ShellEvent::Thread(self.streams.thread_data()));
        }
        events
    }

    pub fn resync_events(&self) -> Vec<ShellEvent> {
        let mut events = vec![
            ShellEvent::Snapshot(self.snapshot()),
            ShellEvent::Catalog {
                environment_id: self.streams.identity().map(str::to_string),
                data: self.streams.catalog_data(),
            },
        ];
        if let Some(thread) = self.streams.thread_data() {
            events.push(ShellEvent::Thread(Some(thread)));
        }
        events
    }

    pub fn open_stream_thread(&mut self, thread_id: &str) -> Vec<ShellEvent> {
        let actions = self
            .streams
            .route_changed(Some(thread_id.to_string()), Instant::now());
        self.run_actions(actions);
        self.collect_events(Vec::new())
    }

    pub fn wait_connected_live(&mut self, expected_identity: &str) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while !(self.view.state == ConnectionState::Connected
            && self.view.identity.as_deref() == Some(expected_identity)
            && self.streams.catalog_data().phase == CatalogPhase::Live)
        {
            let _ = self.poll(Instant::now());
            assert!(Instant::now() < deadline, "bridge did not reach live state");
            thread::sleep(POLL_STEP);
        }
    }

    pub fn switch_to(&mut self, base_url: &str, expected_identity: &str) -> Vec<ShellEvent> {
        self.seen_updates.clear();
        self.client
            .as_ref()
            .expect("client running")
            .set_server_address(base_url)
            .expect("set server address");
        let deadline = Instant::now() + WAIT_LIMIT;
        let mut all = Vec::new();
        loop {
            all.extend(self.poll(Instant::now()));
            let saw_connected = self.seen_updates.iter().any(|update| {
                update.state == ConnectionState::Connected
                    && update.identity.as_deref() == Some(expected_identity)
            });
            let live_catalog = self.streams.catalog_data().phase == CatalogPhase::Live
                && self.streams.catalog_data().thread(THREAD_ID).is_some();
            if saw_connected && live_catalog {
                return all;
            }
            assert!(Instant::now() < deadline, "did not connect to new server");
            thread::sleep(POLL_STEP);
        }
    }

    pub fn shutdown(mut self) {
        close_sub(&mut self.cat_sub);
        close_sub(&mut self.thr_sub);
        if let Some(client) = self.client.take() {
            client.shutdown().expect("shutdown bridge client");
        }
    }
}

impl Drop for StreamBridge {
    fn drop(&mut self) {
        close_sub(&mut self.cat_sub);
        close_sub(&mut self.thr_sub);
        if let Some(client) = self.client.take() {
            let _ = client.shutdown();
        }
    }
}
