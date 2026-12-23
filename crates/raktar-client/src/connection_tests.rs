use super::ConnectionLoop;
use crate::commands::ConnectionSignal;
use crate::http::HttpClient;
use crate::socket::Socket;
use crate::streams::SubscriptionEntry;
use crate::supervisor::{ConnectionState, ConnectionUpdate, KeepAliveTiming, Supervisor};
use raktar_wire::{ConnectionPass, StartupToken};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::unbounded_channel;
use tokio::sync::watch;

const TEST_PING_AFTER: Duration = Duration::from_millis(10);
const TEST_IDLE_CLOSE: Duration = Duration::from_secs(5);
const TEST_PING_GUARD: Duration = Duration::from_millis(100);
const TEST_DEADLINE_MARGIN: Duration = Duration::from_millis(500);

async fn blocked_connection(
    subscriptions: Vec<SubscriptionEntry>,
) -> (
    ConnectionLoop,
    Receiver<ConnectionUpdate>,
    tokio::task::JoinHandle<()>,
) {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind listener");
    let port = listener.local_addr().expect("local addr").port();
    let server = tokio::spawn(async move {
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        let ws = tokio_tungstenite::accept_async(stream)
            .await
            .expect("accept websocket");
        let _hold = ws;
        std::future::pending::<()>().await;
    });
    let base_url = format!("http://127.0.0.1:{port}");
    let pass = ConnectionPass::new("pass");
    let mut socket = Socket::open(&base_url, &pass).await.expect("open socket");
    socket.fill_send_buffer().await;
    let timing = KeepAliveTiming {
        ping_after: TEST_PING_AFTER,
        idle_close: TEST_IDLE_CLOSE,
        ping_guard: TEST_PING_GUARD,
    };
    let (_control_tx, control_rx) = unbounded_channel();
    let (update_tx, update_rx) = std::sync::mpsc::channel();
    let (signal_tx, _signal_rx) = watch::channel(ConnectionSignal::initial());
    let http = HttpClient::new(&base_url).expect("http client");
    let connection = ConnectionLoop {
        base_url,
        startup_token_source: Arc::new(|| Ok(StartupToken::new("token"))),
        kept_identity: Arc::new(Mutex::new(None)),
        http,
        updates: update_tx,
        controls: control_rx,
        supervisor: Supervisor::start_with_timing(timing).on_connected(Instant::now()),
        last_update: None,
        session: None,
        socket: Some(socket),
        attempt: None,
        timing,
        subscriptions,
        signal: signal_tx,
        alive: true,
        server_ready: true,
    };
    (connection, update_rx, server)
}

#[test]
fn blocked_subscribe_write_drops_the_socket_within_the_ping_guard() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime");
    runtime.block_on(async {
        let (sender, _events) = unbounded_channel();
        let entry = SubscriptionEntry::catalog("sub".to_string(), None, sender);
        let (mut connection, updates, server) = blocked_connection(Vec::new()).await;
        let started = Instant::now();
        let finished = tokio::time::timeout(
            TEST_PING_GUARD + TEST_DEADLINE_MARGIN,
            connection.on_subscribe(entry),
        )
        .await;
        let update = connection.supervisor.update();
        let report = format!(
            "blocked subscribe: elapsed={:?} finished={} state={:?} failure={:?} socket_gone={}",
            started.elapsed(),
            finished.is_ok(),
            update.state,
            update.failure,
            connection.socket.is_none()
        );
        println!("{report}");
        assert!(
            finished.is_ok(),
            "subscribe write did not end within the limit"
        );
        assert!(started.elapsed() >= TEST_PING_GUARD.saturating_sub(Duration::from_millis(20)));
        assert_eq!(connection.supervisor.state(), ConnectionState::Reconnecting);
        assert!(connection.socket.is_none());
        let update = updates
            .recv_timeout(Duration::from_millis(100))
            .expect("state update");
        assert_eq!(update.state, ConnectionState::Reconnecting);
        server.abort();
        panic!("diagnostic run: {report}");
    });
}

#[test]
fn blocked_unsubscribe_write_drops_the_socket_within_the_ping_guard() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime");
    runtime.block_on(async {
        let (sender, _events) = unbounded_channel();
        let entry = SubscriptionEntry::catalog("sub".to_string(), None, sender);
        let (mut connection, updates, server) = blocked_connection(vec![entry]).await;
        let started = Instant::now();
        let finished = tokio::time::timeout(
            TEST_PING_GUARD + TEST_DEADLINE_MARGIN,
            connection.on_unsubscribe("sub"),
        )
        .await;
        let update = connection.supervisor.update();
        let report = format!(
            "blocked unsubscribe: elapsed={:?} finished={} state={:?} failure={:?} socket_gone={}",
            started.elapsed(),
            finished.is_ok(),
            update.state,
            update.failure,
            connection.socket.is_none()
        );
        println!("{report}");
        assert!(
            finished.is_ok(),
            "unsubscribe write did not end within the limit"
        );
        assert!(started.elapsed() >= TEST_PING_GUARD.saturating_sub(Duration::from_millis(20)));
        assert_eq!(connection.supervisor.state(), ConnectionState::Reconnecting);
        assert!(connection.socket.is_none());
        let update = updates
            .recv_timeout(Duration::from_millis(100))
            .expect("state update");
        assert_eq!(update.state, ConnectionState::Reconnecting);
        server.abort();
        panic!("diagnostic run: {report}");
    });
}

#[test]
fn n2_a_blocked_ping_write_drops_the_socket_within_the_ping_guard() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime");
    runtime.block_on(async {
        let (mut connection, update_rx, server) = blocked_connection(Vec::new()).await;
        tokio::time::sleep(TEST_PING_AFTER + Duration::from_millis(20)).await;
        let started = Instant::now();
        let finished = tokio::time::timeout(
            TEST_PING_GUARD + TEST_DEADLINE_MARGIN,
            connection.on_deadline(),
        )
        .await;
        let elapsed = started.elapsed();
        assert!(
            finished.is_ok(),
            "blocked ping write did not end within the limit"
        );
        assert!(
            elapsed >= TEST_PING_GUARD.saturating_sub(Duration::from_millis(20)),
            "ping write ended before the guard: {elapsed:?}"
        );
        assert_eq!(connection.supervisor.state(), ConnectionState::Reconnecting);
        assert!(connection.socket.is_none());
        let update = update_rx
            .recv_timeout(Duration::from_millis(100))
            .expect("state update");
        assert_eq!(update.state, ConnectionState::Reconnecting);
        assert!(update.failure.is_some());
        server.abort();
    });
}
