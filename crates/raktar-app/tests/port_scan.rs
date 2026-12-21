use raktar_app::port_scan::{
    DEFAULT_PORT, MIN_PORT, PortScanError, choose_port, find_free_loopback_port, scan_upward,
};

const EPHEMERAL_RANGE_FLOOR: u16 = 32_768;
const PRIVILEGED_PORT_LIMIT: u16 = 1_024;

#[test]
fn default_port_is_below_the_ephemeral_range_and_above_privileged_ports() {
    let default_port = std::hint::black_box(DEFAULT_PORT);
    let min_port = std::hint::black_box(MIN_PORT);
    assert!(default_port > PRIVILEGED_PORT_LIMIT);
    assert!(default_port < EPHEMERAL_RANGE_FLOOR);
    assert!(min_port <= default_port);
}

#[test]
fn scan_starts_at_default_and_moves_up_one() {
    let mut seen = Vec::new();
    let port = scan_upward(DEFAULT_PORT, |candidate| {
        seen.push(candidate);
        candidate == DEFAULT_PORT + 2
    })
    .expect("free port");
    assert_eq!(port, DEFAULT_PORT + 2);
    assert_eq!(seen, vec![DEFAULT_PORT, DEFAULT_PORT + 1, DEFAULT_PORT + 2]);
}

#[test]
fn scan_reaches_the_maximum_port_number() {
    let port = scan_upward(u16::MAX - 1, |candidate| candidate == u16::MAX).expect("max port");
    assert_eq!(port, u16::MAX);
    assert_eq!(
        scan_upward(u16::MAX, |_| false),
        Err(PortScanError::NoFreePort)
    );
}

#[test]
fn scan_reports_no_free_port_from_default() {
    let mut calls = 0_u64;
    let result = scan_upward(DEFAULT_PORT, |_| {
        calls += 1;
        false
    });
    assert_eq!(result, Err(PortScanError::NoFreePort));
    assert_eq!(calls, u64::from(u16::MAX - DEFAULT_PORT) + 1);
}

#[test]
fn configured_port_skips_the_scan_and_zero_is_rejected() {
    let mut calls = 0_u32;
    let configured = choose_port(Some(12_345), |_| {
        calls += 1;
        false
    });
    assert_eq!(configured, Ok(12_345));
    assert_eq!(calls, 0);
    assert_eq!(
        choose_port(Some(0), |_| true),
        Err(PortScanError::InvalidPort)
    );
    let scanned = choose_port(None, |candidate| candidate == DEFAULT_PORT + 1);
    assert_eq!(scanned, Ok(DEFAULT_PORT + 1));
}

#[test]
fn free_loopback_port_is_usable() {
    let port = find_free_loopback_port().expect("free port");
    assert!(port >= DEFAULT_PORT);
    let listener = std::net::TcpListener::bind(("127.0.0.1", port)).expect("bind chosen port");
    drop(listener);
}
