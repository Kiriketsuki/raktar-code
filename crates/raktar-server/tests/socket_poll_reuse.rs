mod common;
mod conversation_support;
mod engine_support;

use std::io;
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use common::WAIT_TIMEOUT;
use common::catalog::{PROJECT_ID, create_thread_with_cursor, seed_ready_project, test_clock};
use common::rig::Rig;
use conversation_support::{THREAD_ID, poll_thread_projection};
use engine_support::rig_session;

const ACCEPT_POLL: Duration = Duration::from_millis(5);
const POLL_ROUNDS: usize = 6;
// One connection for the pass request and one connection for the reused socket.
const EXPECTED_POLL_CONNECTIONS: usize = 2;

struct ProxyShared {
    upstream_port: u16,
    stop: AtomicBool,
    accepted: AtomicUsize,
}

struct CountingProxy {
    port: u16,
    shared: Arc<ProxyShared>,
    accept_thread: Option<JoinHandle<()>>,
}

impl CountingProxy {
    fn start(upstream_port: u16) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind counting proxy");
        listener.set_nonblocking(true).expect("nonblocking proxy");
        let port = listener.local_addr().expect("proxy local addr").port();
        let shared = Arc::new(ProxyShared {
            upstream_port,
            stop: AtomicBool::new(false),
            accepted: AtomicUsize::new(0),
        });
        let worker = Arc::clone(&shared);
        let accept_thread = thread::spawn(move || accept_loop(listener, worker));
        Self {
            port,
            shared,
            accept_thread: Some(accept_thread),
        }
    }

    fn port(&self) -> u16 {
        self.port
    }

    fn accepted_count(&self) -> usize {
        self.shared.accepted.load(Ordering::SeqCst)
    }
}

impl Drop for CountingProxy {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
    }
}

fn accept_loop(listener: TcpListener, shared: Arc<ProxyShared>) {
    while !shared.stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                if shared.stop.load(Ordering::SeqCst) {
                    break;
                }
                if stream.set_nonblocking(false).is_err() {
                    continue;
                }
                shared.accepted.fetch_add(1, Ordering::SeqCst);
                let upstream_port = shared.upstream_port;
                thread::spawn(move || forward_stream(stream, upstream_port));
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(ACCEPT_POLL);
            }
            Err(_) => break,
        }
    }
}

fn forward_stream(mut client: TcpStream, upstream_port: u16) {
    let Ok(mut upstream) = TcpStream::connect((Ipv4Addr::LOCALHOST, upstream_port)) else {
        return;
    };
    let reverse = match (client.try_clone(), upstream.try_clone()) {
        (Ok(mut c_write), Ok(mut u_read)) => Some(thread::spawn(move || {
            let _ = io::copy(&mut u_read, &mut c_write);
            let _ = c_write.shutdown(Shutdown::Both);
        })),
        _ => None,
    };
    let _ = io::copy(&mut client, &mut upstream);
    let _ = upstream.shutdown(Shutdown::Both);
    if let Some(handle) = reverse {
        let _ = handle.join();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn poll_thread_projection_reuses_one_socket_across_rounds() {
    let rig = Rig::spawn("socket-poll-reuse", test_clock())
        .await
        .ready()
        .await;
    let _ = seed_ready_project(&rig, PROJECT_ID, "Poll reuse").await;
    let _ = create_thread_with_cursor(
        &rig.system.handle(),
        "cmd-thread",
        THREAD_ID,
        PROJECT_ID,
        "Poll reuse thread",
    )
    .await;
    let rig_port = rig.port;
    let session = tokio::task::spawn_blocking(move || rig_session(rig_port))
        .await
        .expect("join session start");
    let proxy = CountingProxy::start(rig_port);
    let proxy_port = proxy.port();
    let rounds = Arc::new(AtomicUsize::new(0));
    let seen_rounds = Arc::clone(&rounds);
    let projection = tokio::task::spawn_blocking(move || {
        poll_thread_projection(
            proxy_port,
            &session,
            THREAD_ID,
            WAIT_TIMEOUT,
            "multiple poll rounds",
            move |proj| {
                assert_eq!(proj["thread"]["thread_id"], THREAD_ID);
                let count = seen_rounds.fetch_add(1, Ordering::SeqCst) + 1;
                count >= POLL_ROUNDS
            },
        )
    })
    .await
    .expect("join poll");
    assert_eq!(projection["thread"]["thread_id"], THREAD_ID);
    assert_eq!(rounds.load(Ordering::SeqCst), POLL_ROUNDS);
    assert_eq!(proxy.accepted_count(), EXPECTED_POLL_CONNECTIONS);
    drop(proxy);
    rig.shutdown().await;
}
