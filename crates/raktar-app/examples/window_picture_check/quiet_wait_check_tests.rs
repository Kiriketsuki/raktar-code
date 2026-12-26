//! Unit tests for the quiet-wait connection check.

use std::collections::BTreeSet;

use crate::quiet_wait_check::{
    LoopbackSocket, QuietWaitTracker, evaluate_server_logs, parse_linux_proc_net_tcp,
    parse_socket_inode_link, parse_windows_netstat,
};

fn sock(client_port: u16, server_port: u16, client_inode: Option<u64>) -> LoopbackSocket {
    LoopbackSocket {
        client_port,
        server_port,
        client_inode,
    }
}

#[test]
fn windows_netstat_parser_matches_only_app_and_server_established_pair() {
    let sample = "\
Active Connections

  Proto  Local Address          Foreign Address        State           PID
  TCP    127.0.0.1:49100        0.0.0.0:0              LISTENING       2000
  TCP    127.0.0.1:50123        127.0.0.1:49100        ESTABLISHED     1000
  TCP    127.0.0.1:49100        127.0.0.1:50123        ESTABLISHED     2000
  TCP    127.0.0.1:50124        127.0.0.1:49100        TIME_WAIT       0
  TCP    127.0.0.1:50125        127.0.0.1:49100        ESTABLISHED     9999
  TCP    127.0.0.1:49100        127.0.0.1:50125        ESTABLISHED     2000
";
    let parsed = parse_windows_netstat(sample, 1000, 2000);
    assert_eq!(parsed, BTreeSet::from([sock(50123, 49100, None)]));
}

#[test]
fn linux_proc_net_tcp_parser_matches_loopback_inodes_and_ports() {
    // 0xBFCE = 49102 (server), 0xC3CA = 50122 (app)
    let sample = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:BFCE 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 9001 1 0
   1: 0100007F:C3CA 0100007F:BFCE 01 00000000:00000000 00:00000000 00000000  1000        0 8001 1 0
   2: 0100007F:BFCE 0100007F:C3CA 01 00000000:00000000 00:00000000 00000000  1000        0 9002 1 0
   3: 0100007F:C3CB 0100007F:BFCE 06 00000000:00000000 00:00000000 00000000  1000        0 8002 1 0
";
    let app_inodes = BTreeSet::from([8001_u64, 8002_u64]);
    let server_inodes = BTreeSet::from([9001_u64, 9002_u64]);
    let parsed = parse_linux_proc_net_tcp(sample, &app_inodes, &server_inodes);
    assert_eq!(parsed, BTreeSet::from([sock(50122, 49102, Some(8001))]));
    assert_eq!(parse_socket_inode_link("socket:[8001]"), Some(8001));
    assert_eq!(parse_socket_inode_link("pipe:[8001]"), None);
}

#[test]
fn tracker_passes_when_websocket_survives_and_idle_http_closes() {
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
fn tracker_fails_when_socket_drops_and_reconnects_on_new_port() {
    let old_ws = sock(50100, 49100, Some(100));
    let new_ws = sock(50109, 49100, Some(200));
    let mut tracker = QuietWaitTracker::start(BTreeSet::from([old_ws])).expect("start");
    tracker.record_sample(&BTreeSet::from([new_ws]));
    let verdict = tracker.finish(305, 305);
    assert!(!verdict.ok);
    assert_eq!(verdict.surviving_count, 0);
    assert_eq!(verdict.new_count, 1);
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
fn server_log_verdict_requires_single_ready_single_session_and_clean_logs() {
    let good = vec![
        "{\"event\":\"server_ready\",\"message\":\"server is ready\"}\n{\"event\":\"access_session_opened\",\"message\":\"local desktop session opened\"}\n".to_string(),
    ];
    let ok = evaluate_server_logs(&good);
    assert!(ok.ok);
    assert_eq!(ok.server_ready_count, 1);
    assert_eq!(ok.access_session_opened_count, 1);

    let reopened = vec![
        "{\"event\":\"server_ready\"}\n{\"event\":\"access_session_opened\"}\n{\"event\":\"access_session_opened\"}\n".to_string(),
    ];
    let bad_session = evaluate_server_logs(&reopened);
    assert!(!bad_session.ok);
    assert_eq!(bad_session.access_session_opened_count, 2);

    let dropped = vec![
        "{\"event\":\"server_ready\"}\n{\"event\":\"access_session_opened\"}\nevent=stream_unsubscribe_failed\n".to_string(),
    ];
    let bad_marker = evaluate_server_logs(&dropped);
    assert!(!bad_marker.ok);
    assert_eq!(
        bad_marker.bad_marker.as_deref(),
        Some("stream_unsubscribe_failed")
    );
}
