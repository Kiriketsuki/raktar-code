//! WebSocket channel and subscription streams of the wire protocol.

mod connection;
mod frames;
mod handshake;
mod stream;

pub(super) use handshake::socket_route;
