use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};

/// First port the desktop shell tries when no port is configured.
/// It sits below the Windows and Linux ephemeral port ranges.
pub const DEFAULT_PORT: u16 = 28_173;
/// Lowest port number the shell scans.
pub const MIN_PORT: u16 = 1;

const LOOPBACK_ADDRESS: Ipv4Addr = Ipv4Addr::LOCALHOST;

/// Error from choosing a free local port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortScanError {
    NoFreePort,
    InvalidPort,
}

impl PortScanError {
    pub fn tag(self) -> &'static str {
        match self {
            Self::NoFreePort => "no-free-port",
            Self::InvalidPort => "invalid-port",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::NoFreePort => "no free loopback port is left from the default port upward",
            Self::InvalidPort => "the configured port is not valid",
        }
    }
}

/// Use a configured port or scan upward from the default port.
pub fn choose_port<F>(configured: Option<u16>, is_free: F) -> Result<u16, PortScanError>
where
    F: FnMut(u16) -> bool,
{
    match configured {
        None => scan_upward(DEFAULT_PORT, is_free),
        Some(port) if port < MIN_PORT => Err(PortScanError::InvalidPort),
        Some(port) => Ok(port),
    }
}

/// Scan one port at a time from the start port to the maximum port number.
pub fn scan_upward<F>(start: u16, mut is_free: F) -> Result<u16, PortScanError>
where
    F: FnMut(u16) -> bool,
{
    if start < MIN_PORT {
        return Err(PortScanError::InvalidPort);
    }
    let mut candidate = start;
    loop {
        if is_free(candidate) {
            return Ok(candidate);
        }
        if candidate == u16::MAX {
            return Err(PortScanError::NoFreePort);
        }
        candidate += 1;
    }
}

/// Find the first free loopback port at or above the default port.
pub fn find_free_loopback_port() -> Result<u16, PortScanError> {
    choose_loopback_port(None)
}

/// Use a configured port or scan for a free loopback port.
pub fn choose_loopback_port(configured: Option<u16>) -> Result<u16, PortScanError> {
    choose_port(configured, is_loopback_port_free)
}

fn is_loopback_port_free(port: u16) -> bool {
    let address = SocketAddrV4::new(LOOPBACK_ADDRESS, port);
    TcpListener::bind(address).is_ok()
}
