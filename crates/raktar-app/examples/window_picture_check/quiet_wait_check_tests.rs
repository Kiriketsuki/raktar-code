//! Unit tests for the quiet-wait connection check.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use raktar_app::environment_data::{SNAPSHOT_INVALID_LOG_EVENT, UPDATE_INVALID_LOG_EVENT};

use crate::quiet_wait_check::{
    LoopbackSocket, QuietWaitTracker, StableSocketWindow, check_kept_socket_present,
    evaluate_server_logs, parse_linux_proc_net_tcp, parse_quiet_wait_args, parse_socket_inode_link,
    parse_windows_netstat,
};

fn sock(client_port: u16, server_port: u16, client_inode: Option<u64>) -> LoopbackSocket {
    LoopbackSocket {
        client_port,
        server_port,
        client_inode,
    }
}

#[test]
fn windows_netstat_parser_matches_only_loopback_app_and_server_pair() {
    let sample = "\
Active Connections

  Proto  Local Address          Foreign Address        State           PID
  TCP    127.0.0.1:49100        0.0.0.0:0              LISTENING       2000
  TCP    192.168.1.5:49100      0.0.0.0:0              LISTENING       2000
  TCP    127.0.0.1:50123        127.0.0.1:49100        ESTABLISHED     1000
  TCP    127.0.0.1:49100        127.0.0.1:50123        ESTABLISHED     2000
  TCP    192.168.1.5:50200      192.168.1.5:49100      ESTABLISHED     1000
  TCP    192.168.1.5:49100      192.168.1.5:50200      ESTABLISHED     2000
  TCP    127.0.0.1:50124        127.0.0.1:49100        TIME_WAIT       0
  TCP    127.0.0.1:50125        127.0.0.1:49100        ESTABLISHED     9999
  TCP    127.0.0.1:49100        127.0.0.1:50125        ESTABLISHED     2000
";
    let parsed = parse_windows_netstat(sample, 1000, 2000);
    assert_eq!(parsed, BTreeSet::from([sock(50123, 49100, None)]));
}

#[test]
fn linux_proc_net_tcp_parser_ignores_non_loopback_and_matches_inodes() {
    // 0xBFCE = 49102 (server), 0xC3CA = 50122 (app), 0A000001 = 1.0.0.10 (non-loopback)
    let sample = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:BFCE 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 9001 1 0
   1: 0100007F:C3CA 0100007F:BFCE 01 00000000:00000000 00:00000000 00000000  1000        0 8001 1 0
   2: 0100007F:BFCE 0100007F:C3CA 01 00000000:00000000 00:00000000 00000000  1000        0 9002 1 0
   3: 0A000001:C3CC 0A000001:BFCE 01 00000000:00000000 00:00000000 00000000  1000        0 8003 1 0
   4: 0A000001:BFCE 0A000001:C3CC 01 00000000:00000000 00:00000000 00000000  1000        0 9003 1 0
   5: 0100007F:C3CB 0100007F:BFCE 06 00000000:00000000 00:00000000 00000000  1000        0 8002 1 0
";
    let app_inodes = BTreeSet::from([8001_u64, 8002_u64, 8003_u64]);
    let server_inodes = BTreeSet::from([9001_u64, 9002_u64, 9003_u64]);
    let parsed = parse_linux_proc_net_tcp(sample, &app_inodes, &server_inodes);
    assert_eq!(parsed, BTreeSet::from([sock(50122, 49102, Some(8001))]));
    assert_eq!(parse_socket_inode_link("socket:[8001]"), Some(8001));
    assert_eq!(parse_socket_inode_link("pipe:[8001]"), None);
}

#[test]
fn tracker_rejects_zero_initial_sockets_and_short_waits() {
    assert!(QuietWaitTracker::start(BTreeSet::new()).is_err());

    let ws = sock(50100, 49100, Some(100));
    let tracker = QuietWaitTracker::start(BTreeSet::from([ws])).expect("start");
    let short = tracker.finish(120, 305);
    assert!(!short.ok);
    assert!(
        short
            .reason
            .as_deref()
            .is_some_and(|r| r.contains("below 305s"))
    );
}

#[test]
fn tracker_passes_when_single_websocket_survives_and_idle_http_closes() {
    let ws = sock(50100, 49100, Some(100));
    let http_pool = sock(50101, 49100, Some(101));
    let mut tracker =
        QuietWaitTracker::start(BTreeSet::from([ws.clone(), http_pool])).expect("start");
    tracker.record_sample(&BTreeSet::from([ws.clone()]));
    tracker.record_sample(&BTreeSet::from([ws.clone()]));
    let verdict = tracker.finish(305, 305);
    assert!(verdict.ok);
    assert_eq!(verdict.initial_count, 2);
    assert_eq!(verdict.surviving_count, 1);
    assert_eq!(verdict.new_count, 0);
    assert_eq!(verdict.kept_socket, Some(ws));
}

#[test]
fn tracker_fails_on_new_port_or_same_port_with_different_linux_inode() {
    let old_ws = sock(50100, 49100, Some(100));
    let new_port = sock(50109, 49100, Some(200));
    let mut tracker = QuietWaitTracker::start(BTreeSet::from([old_ws.clone()])).expect("start");
    tracker.record_sample(&BTreeSet::from([new_port]));
    let verdict = tracker.finish(305, 305);
    assert!(!verdict.ok);
    assert_eq!(verdict.surviving_count, 0);
    assert_eq!(verdict.new_count, 1);

    // Same local and remote ports on Linux with a new socket inode is a reconnect.
    let same_port_new_inode = sock(50100, 49100, Some(999));
    let mut inode_tracker = QuietWaitTracker::start(BTreeSet::from([old_ws])).expect("start");
    inode_tracker.record_sample(&BTreeSet::from([same_port_new_inode]));
    let inode_verdict = inode_tracker.finish(305, 305);
    assert!(!inode_verdict.ok);
    assert_eq!(inode_verdict.surviving_count, 0);
    assert_eq!(inode_verdict.new_count, 1);
}

#[test]
fn tracker_fails_when_new_socket_opens_even_if_initial_stays() {
    let ws = sock(50100, 49100, None);
    let extra = sock(50105, 49100, None);
    let mut tracker = QuietWaitTracker::start(BTreeSet::from([ws.clone()])).expect("start");
    tracker.record_sample(&BTreeSet::from([ws, extra]));
    let verdict = tracker.finish(305, 305);
    assert!(!verdict.ok);
    assert_eq!(verdict.new_count, 1);
}

#[test]
fn stable_socket_window_resets_on_change_and_passes_after_duration() {
    let mut window = StableSocketWindow::new(Duration::from_secs(10));
    let t0 = Instant::now();
    let http_only = BTreeSet::from([sock(50100, 49100, None)]);
    let both = BTreeSet::from([sock(50100, 49100, None), sock(50101, 49100, None)]);

    assert!(window.observe(BTreeSet::new(), t0).is_none());
    assert!(window.observe(http_only, t0).is_none());
    assert!(
        window
            .observe(both.clone(), t0 + Duration::from_secs(5))
            .is_none()
    );
    assert!(
        window
            .observe(both.clone(), t0 + Duration::from_secs(14))
            .is_none()
    );
    let stable = window
        .observe(both.clone(), t0 + Duration::from_secs(15))
        .expect("stable after 10 seconds unchanged");
    assert_eq!(stable, both);
}

#[test]
fn loopback_socket_parse_and_kept_check_round_trip() {
    let win = sock(54400, 28173, None);
    let parsed_win = LoopbackSocket::parse(&win.to_string()).expect("parse windows socket");
    assert_eq!(parsed_win, win);

    let linux = sock(53984, 28173, Some(55407));
    let parsed_linux = LoopbackSocket::parse(&linux.to_string()).expect("parse linux socket");
    assert_eq!(parsed_linux, linux);

    assert!(check_kept_socket_present(
        &linux,
        &BTreeSet::from([linux.clone(), sock(53990, 28173, Some(60000))])
    ));
    assert!(!check_kept_socket_present(
        &linux,
        &BTreeSet::from([sock(53984, 28173, Some(99999))])
    ));
}

#[test]
fn cli_rejects_zero_wait_seconds() {
    let args: Vec<String> = [
        "--app-pid",
        "10",
        "--server-pid",
        "20",
        "--log-dir",
        "logs",
        "--wait-seconds",
        "0",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert!(parse_quiet_wait_args(&args).is_err());
}

#[test]
fn server_log_verdict_checks_missing_markers_and_raktar_app_events() {
    let good =
        vec!["{\"event\":\"server_ready\"}\n{\"event\":\"access_session_opened\"}\n".to_string()];
    assert!(evaluate_server_logs(&good).ok);

    let missing_ready = vec!["{\"event\":\"access_session_opened\"}\n".to_string()];
    assert!(!evaluate_server_logs(&missing_ready).ok);

    let missing_session = vec!["{\"event\":\"server_ready\"}\n".to_string()];
    assert!(!evaluate_server_logs(&missing_session).ok);

    let bad_snapshot = vec![format!(
        "{{\"event\":\"server_ready\"}}\n{{\"event\":\"access_session_opened\"}}\nevent={SNAPSHOT_INVALID_LOG_EVENT}\n"
    )];
    let snap_verdict = evaluate_server_logs(&bad_snapshot);
    assert!(!snap_verdict.ok);
    assert_eq!(
        snap_verdict.bad_marker.as_deref(),
        Some(SNAPSHOT_INVALID_LOG_EVENT)
    );

    let bad_update = vec![format!(
        "{{\"event\":\"server_ready\"}}\n{{\"event\":\"access_session_opened\"}}\nevent={UPDATE_INVALID_LOG_EVENT}\n"
    )];
    assert!(!evaluate_server_logs(&bad_update).ok);
}
