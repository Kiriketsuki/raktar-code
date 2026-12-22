//! Size limits and replay bounds of the wire protocol.

/// Maximum size of one HTTP body in bytes. The spec default is 1 MiB.
pub const MAX_HTTP_BODY_BYTES: usize = 1024 * 1024;
/// Maximum size of one WebSocket text frame in bytes. The Q1 default is 8 MiB.
pub const MAX_SOCKET_FRAME_BYTES: usize = 8 * 1024 * 1024;
/// Minimum number of parts in a split snapshot. A build choice of Raktar Code.
pub const MIN_SNAPSHOT_PARTS: u32 = 2;
/// Maximum number of catalog events in one replay. The Q4 default is 1,000.
pub const CATALOG_REPLAY_MAX_EVENTS: usize = 1_000;
/// Maximum bytes of catalog replay data. The Q4 default is 8 MiB.
pub const CATALOG_REPLAY_MAX_BYTES: usize = 8 * 1024 * 1024;
/// Maximum number of thread events in one replay. The Q4 default is 128.
pub const THREAD_REPLAY_MAX_EVENTS: usize = 128;
/// Maximum bytes of thread replay data. The Q4 default is 1 MiB.
pub const THREAD_REPLAY_MAX_BYTES: usize = 1024 * 1024;
