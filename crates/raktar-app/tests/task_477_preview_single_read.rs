//! Integration test for file preview loading and single read request count.
//! Covers Group A gap A5 (spec 16 A3, B17) for task 477.

#[allow(dead_code)]
#[path = "support/identity_relay.rs"]
mod identity_relay;
mod support;

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use identity_relay::{POLL_STEP, RealServer, THREAD_ID as SRV_THREAD, WAIT_LIMIT};
use raktar_app::file_preview_texts;
use raktar_app::file_preview_view::{FILE_PREVIEW_LINES_ID, FILE_PREVIEW_LOADING_ID};
use raktar_app::main_window::{AppRuntime, install_quit_observer, open_main_window};
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::ShellHandle;
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::Value;
use support::composer::{TempDir, with_main_view};

const READ_PATH: &str = "src/single_read.rs";
const READ_LINE: &str = "fn single_read() -> i32 { 1 }";
const FILE_READ_PREFIX: &[u8] = b"POST /v1/files/content ";
const BIND_WAIT: Duration = Duration::from_secs(5);
const ACCEPT_STEP: Duration = Duration::from_millis(10);

fn visible(v: &mut VisualTestContext, sel: &'static str) {
    let b = v
        .debug_bounds(sel)
        .unwrap_or_else(|| panic!("missing {sel}"));
    assert!(b.size.width.as_f32() > 0.0 && b.size.height.as_f32() > 0.0);
}

fn open_app(
    cx: &mut TestAppContext,
    sh: ShellHandle,
    dir: &Path,
    t0: Instant,
) -> (AnyWindowHandle, VisualTestContext) {
    let p = initial_placement(None, None, None, &[]);
    cx.update(|a| {
        a.set_global(DevicePreferences::defaults());
        a.set_global(Theme::light());
        let rt = AppRuntime::new(
            Some(sh),
            PlacementTracker::new(p),
            Some(FileStateStore::new(dir)),
            t0,
        );
        a.set_global(rt);
        install_quit_observer(a);
        open_main_window(a);
    });
    cx.run_until_parked();
    let w = cx.windows()[0];
    let mut v = VisualTestContext::from_window(w, cx);
    support::activate(&mut v);
    (w, v)
}

#[derive(Default)]
struct ReadGate {
    reads: AtomicUsize,
    open: Mutex<bool>,
    cv: Condvar,
}

impl ReadGate {
    fn hit(&self) {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let mut g = self.open.lock().expect("gate lock");
        while !*g {
            g = self.cv.wait(g).expect("gate wait");
        }
    }

    fn open(&self) {
        *self.open.lock().expect("gate lock") = true;
        self.cv.notify_all();
    }
}

struct CountingRelay {
    sig: PathBuf,
    stop: Arc<AtomicBool>,
    socks: Arc<Mutex<Vec<TcpStream>>>,
    gate: Arc<ReadGate>,
}

impl CountingRelay {
    fn bind(sig: &Path, target: u16, gate: Arc<ReadGate>) -> Self {
        let port = wait_port(&sig.join("launch1.json"));
        let end = Instant::now() + BIND_WAIT;
        let lst = loop {
            match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
                Ok(l) => break l,
                Err(_) if Instant::now() < end => thread::sleep(ACCEPT_STEP),
                Err(e) => panic!("bind {port} failed: {e}"),
            }
        };
        lst.set_nonblocking(true).expect("relay nonblocking");
        let (stop, socks) = (Arc::new(AtomicBool::new(false)), Arc::default());
        let (st, sk, gt) = (Arc::clone(&stop), Arc::clone(&socks), Arc::clone(&gate));
        thread::spawn(move || {
            while !st.load(Ordering::SeqCst) {
                match lst.accept() {
                    Ok((c, _)) => spawn_pair(c, target, Arc::clone(&sk), Arc::clone(&gt)),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(ACCEPT_STEP),
                    Err(_) => break,
                }
            }
        });
        fs::write(sig.join("ready1"), b"1").expect("write ready1");
        Self {
            sig: sig.to_path_buf(),
            stop,
            socks,
            gate,
        }
    }
}

impl Drop for CountingRelay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.gate.open();
        let list = self
            .socks
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_else(|p| std::mem::take(&mut *p.into_inner()));
        // Best-effort relay teardown during test exit must not mask a failure.
        for s in list {
            if let Err(err) = s.shutdown(Shutdown::Both)
                && err.kind() != io::ErrorKind::NotConnected
            {
                eprintln!("relay shutdown warning: {err}");
            }
        }
        for f in ["ready1", "exit1", "ready2"] {
            if let Err(err) = fs::write(self.sig.join(f), b"1")
                && err.kind() != io::ErrorKind::NotFound
            {
                eprintln!("relay signal cleanup warning: {err}");
            }
        }
    }
}

fn wait_port(path: &Path) -> u16 {
    let end = Instant::now() + WAIT_LIMIT;
    while Instant::now() < end {
        if let Ok(t) = fs::read_to_string(path)
            && let Ok(v) = serde_json::from_str::<Value>(t.trim())
            && let Some(p) = v["port"].as_u64().and_then(|n| u16::try_from(n).ok())
        {
            return p;
        }
        thread::sleep(POLL_STEP);
    }
    panic!("timed out waiting for launch1")
}

fn spawn_pair(c: TcpStream, target: u16, socks: Arc<Mutex<Vec<TcpStream>>>, gate: Arc<ReadGate>) {
    if c.set_nonblocking(false).is_err() {
        return;
    }
    let Ok(s) = TcpStream::connect((Ipv4Addr::LOCALHOST, target)) else {
        // Relay peer unavailable during teardown.
        drop(c.shutdown(Shutdown::Both));
        return;
    };
    if let Ok(mut g) = socks.lock() {
        g.extend([c.try_clone(), s.try_clone()].into_iter().flatten());
    }
    if let (Ok(ci), Ok(so)) = (c.try_clone(), s.try_clone()) {
        // Stream ends cleanly when either peer closes.
        thread::spawn(move || drop(forward_client(ci, so, gate)));
    }
    let (mut si, mut co) = (s, c);
    thread::spawn(move || {
        // Stream ends cleanly when either peer closes.
        drop(io::copy(&mut si, &mut co));
        drop(co.shutdown(Shutdown::Both));
    });
}

fn forward_client(c: TcpStream, mut s: TcpStream, gate: Arc<ReadGate>) -> io::Result<()> {
    let (mut r, mut line) = (BufReader::new(c), Vec::new());
    loop {
        let mut head = Vec::new();
        while r.read_until(b'\n', &mut line)? > 0 {
            let blank = line == b"\r\n" || line == b"\n";
            head.extend_from_slice(&line);
            line.clear();
            if blank {
                break;
            }
        }
        if head.is_empty() {
            // Peer closed cleanly before another request.
            drop(s.shutdown(Shutdown::Both));
            return Ok(());
        }
        if head.starts_with(FILE_READ_PREFIX) {
            gate.hit();
        }
        s.write_all(&head)?;
        let text = String::from_utf8_lossy(&head);
        if text.to_ascii_lowercase().contains("upgrade: websocket") {
            s.flush()?;
            io::copy(&mut r, &mut s)?;
            return Ok(());
        }
        let len = parse_content_length(&text)?;
        if len > 0 {
            io::copy(&mut r.by_ref().take(len), &mut s)?;
        }
        s.flush()?;
    }
}

fn parse_content_length(head: &str) -> io::Result<u64> {
    let mut len = 0u64;
    for (k, v) in head.lines().skip(1).filter_map(|l| l.split_once(':')) {
        if k.trim().eq_ignore_ascii_case("transfer-encoding")
            && v.to_ascii_lowercase().contains("chunked")
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "chunked request",
            ));
        }
        if k.trim().eq_ignore_ascii_case("content-length") {
            len = v
                .trim()
                .parse()
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        }
    }
    Ok(len)
}

fn wait_until(
    v: &mut VisualTestContext,
    w: AnyWindowHandle,
    t0: Instant,
    lbl: &str,
    mut ok: impl FnMut(&mut VisualTestContext, AnyWindowHandle) -> bool,
) {
    let end = Instant::now() + WAIT_LIMIT;
    loop {
        with_main_view(v, w, |m, _, cx| m.poll_at(t0.elapsed(), cx));
        support::draw(v);
        if ok(v, w) {
            return;
        }
        assert!(Instant::now() < end, "timed out waiting for {lbl}");
        thread::sleep(POLL_STEP);
    }
}

fn wait_live_thread(v: &mut VisualTestContext, w: AnyWindowHandle, t0: Instant, env_id: &str) {
    let route = Route::Thread {
        environment_id: env_id.to_string(),
        thread_id: SRV_THREAD.to_string(),
    };
    wait_until(v, w, t0, "catalog", |v, w| {
        with_main_view(v, w, |m, _, _| {
            m.connection_identity() == Some(env_id)
                && m.route_view().catalog().phase == CatalogPhase::Live
        })
    });
    with_main_view(v, w, |m, win, cx| {
        m.welcome_start_without_agent(cx);
        m.open_route(route, win, cx);
    });
    wait_until(v, w, t0, "thread", |v, w| {
        with_main_view(v, w, |m, _, _| {
            m.route_view()
                .thread()
                .is_some_and(|t| t.thread_id == SRV_THREAD && t.phase == ThreadPhase::Live)
        })
    });
}

// Open a file preview. Show loading and send exactly one read request. 16 A3, B17.
#[gpui::test]
fn spec16_a3_b17_open_preview_shows_loading_and_sends_exactly_one_read(cx: &mut TestAppContext) {
    let (sh, app, ws, sig) = (
        TempDir::new("a3-s"),
        TempDir::new("a3-a"),
        TempDir::new("a3-w"),
        TempDir::new("a3-g"),
    );
    let file = ws.path().join("src").join("single_read.rs");
    fs::create_dir_all(file.parent().expect("parent")).expect("create src");
    fs::write(&file, format!("{READ_LINE}\n")).expect("write file");
    let launcher = identity_relay::create_switch_launcher(sig.path());
    let secret = launcher.startup_secret();
    let srv = RealServer::start(sh.path(), identity_relay::free_port(), &secret);
    let env_id = identity_relay::seed_server_thread(
        &srv.base_url(),
        secret,
        ws.path(),
        "p-a3",
        "t-a3",
        "Single read",
        None,
    );
    let shell = identity_relay::spawn_shell_from_launcher(launcher);
    let relay = CountingRelay::bind(sig.path(), srv.port(), Arc::new(ReadGate::default()));
    let (gate, t0) = (Arc::clone(&relay.gate), Instant::now());
    let (w, mut v) = open_app(cx, shell, app.path(), t0);
    wait_live_thread(&mut v, w, t0, &env_id);
    with_main_view(&mut v, w, |m, win, cx| {
        m.open_work_panel_preview(READ_PATH, None, win, cx)
    });
    let reads = || gate.reads.load(Ordering::SeqCst);
    wait_until(&mut v, w, t0, "first read", |_, _| reads() >= 1);
    visible(&mut v, FILE_PREVIEW_LOADING_ID);
    assert!(v.debug_bounds(FILE_PREVIEW_LINES_ID).is_none());
    assert!(support::a11y_tree(&mut v).contains(file_preview_texts::LOADING_TEXT));
    assert_eq!(reads(), 1);
    gate.open();
    wait_until(&mut v, w, t0, "loaded", |v, _| {
        v.debug_bounds(FILE_PREVIEW_LINES_ID).is_some()
    });
    assert!(v.debug_bounds(FILE_PREVIEW_LOADING_ID).is_none());
    assert!(support::a11y_tree(&mut v).contains(READ_LINE));
    assert_eq!(reads(), 1);
    cx.update(|a| a.shutdown());
    cx.run_until_parked();
    drop((relay, srv));
}
