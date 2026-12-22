//! Split form of a snapshot above the socket frame limit.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::envelope::{Envelope, EnvelopeKind};
use crate::error::WireFailure;
use crate::limits::{MAX_SOCKET_FRAME_BYTES, MIN_SNAPSHOT_PARTS};

/// Payload field that marks one part of a split snapshot.
pub const SNAPSHOT_PART_FIELD: &str = "snapshot_part";
/// Raw payload JSON bytes in one part.
///
/// Worst-case JSON escaping is six bytes per input byte (`\u00XX`).
/// One MiB then stays under the 8 MiB socket frame limit with envelope overhead.
pub const SNAPSHOT_SPLIT_CHUNK_BYTES: usize = 1024 * 1024;

/// One part of a snapshot split above the socket frame limit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotPart {
    pub index: u32,
    pub count: u32,
    pub chunk: String,
}

/// One result step while joining the parts of a split snapshot.
#[derive(Debug, Clone, PartialEq)]
pub enum SnapshotJoin {
    Pending,
    Complete(Value),
}

/// Lazy splitter that builds one snapshot part frame at a time.
#[derive(Debug)]
pub struct SnapshotSplitter {
    id: Option<String>,
    name: String,
    payload_json: String,
    boundaries: Vec<usize>,
    next_index: u32,
    count: u32,
}

impl SnapshotSplitter {
    /// Make a splitter when the snapshot needs more than one socket frame.
    pub fn new(envelope: &Envelope) -> Result<Option<Self>, WireFailure> {
        if envelope.kind != EnvelopeKind::Snapshot {
            return Err(WireFailure::InvalidEnvelope);
        }
        envelope.validate()?;
        let encoded = serde_json::to_vec(envelope).map_err(|_| WireFailure::InvalidEnvelope)?;
        if encoded.len() <= MAX_SOCKET_FRAME_BYTES {
            return Ok(None);
        }
        drop(encoded);
        let payload_json =
            serde_json::to_string(&envelope.payload).map_err(|_| WireFailure::InvalidEnvelope)?;
        let boundaries = chunk_boundaries(&payload_json)?;
        let count = boundaries.len().saturating_sub(1);
        let count = u32::try_from(count).map_err(|_| WireFailure::TooLarge)?;
        if count < MIN_SNAPSHOT_PARTS {
            return Err(WireFailure::InvalidEnvelope);
        }
        Ok(Some(Self {
            id: envelope.id.clone(),
            name: envelope.name.clone(),
            payload_json,
            boundaries,
            next_index: 0,
            count,
        }))
    }

    /// Number of parts that make up the snapshot.
    pub const fn part_count(&self) -> u32 {
        self.count
    }

    /// Build the next part frame, or none when every part was built.
    pub fn next_part(&mut self) -> Result<Option<Envelope>, WireFailure> {
        if self.next_index >= self.count {
            return Ok(None);
        }
        let index = self.next_index;
        let index_usize = usize::try_from(index).map_err(|_| WireFailure::TooLarge)?;
        let start = self
            .boundaries
            .get(index_usize)
            .copied()
            .ok_or(WireFailure::InvalidEnvelope)?;
        let end = self
            .boundaries
            .get(index_usize.saturating_add(1))
            .copied()
            .ok_or(WireFailure::InvalidEnvelope)?;
        let chunk = self
            .payload_json
            .get(start..end)
            .ok_or(WireFailure::InvalidEnvelope)?
            .to_string();
        let part = SnapshotPart {
            index,
            count: self.count,
            chunk,
        };
        let payload = snapshot_part_payload(&part)?;
        let frame = Envelope::new(
            EnvelopeKind::Snapshot,
            self.id.clone(),
            self.name.clone(),
            payload,
        )?;
        self.next_index = index.checked_add(1).ok_or(WireFailure::TooLarge)?;
        Ok(Some(frame))
    }
}

/// Join the parts of a split snapshot as they arrive.
#[derive(Debug, Default)]
pub struct SnapshotJoiner {
    count: Option<u32>,
    next_index: u32,
    chunks: String,
}

impl SnapshotJoiner {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a split snapshot has started and its last part is still open.
    pub fn is_joining(&self) -> bool {
        self.count.is_some()
    }

    /// Drop the state of a split snapshot in progress.
    pub fn reset(&mut self) {
        self.count = None;
        self.next_index = 0;
        self.chunks.clear();
    }

    /// Take one part and return the joined payload after the last part.
    pub fn accept(&mut self, part: SnapshotPart) -> Result<SnapshotJoin, WireFailure> {
        validate_snapshot_part(&part)?;
        match self.count {
            None => {
                if part.index != 0 {
                    return Err(WireFailure::InvalidEnvelope);
                }
                self.count = Some(part.count);
                self.next_index = 0;
            }
            Some(count) => {
                if part.count != count || part.index != self.next_index {
                    self.reset();
                    return Err(WireFailure::InvalidEnvelope);
                }
            }
        }
        let result = self.push_part(part);
        if result.is_err() {
            self.reset();
        }
        result
    }

    fn push_part(&mut self, part: SnapshotPart) -> Result<SnapshotJoin, WireFailure> {
        self.chunks.push_str(&part.chunk);
        self.next_index = self
            .next_index
            .checked_add(1)
            .ok_or(WireFailure::TooLarge)?;
        let count = self.count.ok_or(WireFailure::InvalidEnvelope)?;
        if self.next_index < count {
            return Ok(SnapshotJoin::Pending);
        }
        let value: Value =
            serde_json::from_str(&self.chunks).map_err(|_| WireFailure::InvalidEnvelope)?;
        if !value.is_object() {
            return Err(WireFailure::InvalidEnvelope);
        }
        self.reset();
        Ok(SnapshotJoin::Complete(value))
    }
}

/// Read one split part from a snapshot payload, or none for a single snapshot.
pub fn snapshot_part_from_payload(payload: &Value) -> Result<Option<SnapshotPart>, WireFailure> {
    let Some(value) = payload.get(SNAPSHOT_PART_FIELD) else {
        return Ok(None);
    };
    let part: SnapshotPart =
        serde_json::from_value(value.clone()).map_err(|_| WireFailure::InvalidEnvelope)?;
    validate_snapshot_part(&part)?;
    Ok(Some(part))
}

fn validate_snapshot_part(part: &SnapshotPart) -> Result<(), WireFailure> {
    if part.count < MIN_SNAPSHOT_PARTS || part.index >= part.count {
        return Err(WireFailure::InvalidEnvelope);
    }
    Ok(())
}

fn snapshot_part_payload(part: &SnapshotPart) -> Result<Value, WireFailure> {
    let value = serde_json::to_value(part).map_err(|_| WireFailure::InvalidEnvelope)?;
    let mut payload = serde_json::Map::new();
    payload.insert(SNAPSHOT_PART_FIELD.to_string(), value);
    Ok(Value::Object(payload))
}

fn chunk_boundaries(text: &str) -> Result<Vec<usize>, WireFailure> {
    let mut boundaries = vec![0_usize];
    let mut offset = 0_usize;
    while offset < text.len() {
        let remaining = text.len().saturating_sub(offset);
        let step = remaining.min(SNAPSHOT_SPLIT_CHUNK_BYTES);
        let mut end = offset.checked_add(step).ok_or(WireFailure::TooLarge)?;
        while end > offset && !text.is_char_boundary(end) {
            end = end.saturating_sub(1);
        }
        if end == offset {
            return Err(WireFailure::InvalidEnvelope);
        }
        boundaries.push(end);
        offset = end;
    }
    Ok(boundaries)
}
