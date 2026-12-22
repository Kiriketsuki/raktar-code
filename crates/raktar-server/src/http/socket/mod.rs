//! WebSocket channel and subscription streams of the wire protocol.

use std::time::Duration;

mod connection;
mod frames;
mod handshake;
mod stream;
mod window;

pub(super) use handshake::socket_route;

/// Interval without a server write before the server sends a keep-alive frame. Spec 02 B169.
pub(super) const SERVER_KEEP_ALIVE: Duration = Duration::from_secs(20);
/// Whole time limit of the error and close path after a protocol error.
/// A build choice of Raktar Code.
pub(super) const SOCKET_FINISH_LIMIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy)]
pub(super) struct SocketTiming {
    pub(super) keep_alive: Duration,
    pub(super) finish_limit: Duration,
}

impl Default for SocketTiming {
    fn default() -> Self {
        Self {
            keep_alive: SERVER_KEEP_ALIVE,
            finish_limit: SOCKET_FINISH_LIMIT,
        }
    }
}
