use raktar_wire::{
    Envelope, EnvelopeKind, MAX_SOCKET_FRAME_BYTES, SNAPSHOT_PART_FIELD, SnapshotJoin,
    SnapshotJoiner, SnapshotPart, SnapshotSplitter, WireFailure, encode_socket,
    snapshot_part_from_payload,
};
use serde_json::{Value, json};

const SUBSCRIPTION_ID: &str = "sub";
const CATALOG_STREAM: &str = "catalog";

fn snapshot_envelope(payload: Value) -> Envelope {
    Envelope::new(
        EnvelopeKind::Snapshot,
        Some(SUBSCRIPTION_ID.to_string()),
        CATALOG_STREAM,
        payload,
    )
    .expect("snapshot envelope")
}

fn split_frames(envelope: &Envelope) -> Vec<Envelope> {
    let mut splitter = SnapshotSplitter::new(envelope)
        .expect("splitter")
        .expect("snapshot must split");
    let count = splitter.part_count();
    let mut frames = Vec::new();
    while let Some(frame) = splitter.next_part().expect("next part") {
        frames.push(frame);
    }
    assert_eq!(
        u32::try_from(frames.len()).expect("frame count"),
        count,
        "every part is emitted"
    );
    frames
}

fn join_frames(frames: &[Envelope]) -> Value {
    let mut joiner = SnapshotJoiner::new();
    let mut joined = None;
    for frame in frames {
        let part = snapshot_part_from_payload(&frame.payload)
            .expect("part payload")
            .expect("split part");
        match joiner.accept(part).expect("accept part") {
            SnapshotJoin::Pending => {}
            SnapshotJoin::Complete(payload) => joined = Some(payload),
        }
    }
    joined.expect("joined snapshot")
}

fn part(index: u32, count: u32, chunk: &str) -> SnapshotPart {
    SnapshotPart {
        index,
        count,
        chunk: chunk.to_string(),
    }
}

#[test]
fn a42_b184_snapshot_at_limit_stays_single_and_above_splits_into_bounded_parts() {
    let empty = snapshot_envelope(json!({"cursor": 3, "data": ""}));
    let overhead = encode_socket(&empty).expect("encode empty").len();
    let fill = MAX_SOCKET_FRAME_BYTES - overhead;
    let at_limit = snapshot_envelope(json!({"cursor": 3, "data": "a".repeat(fill)}));
    let encoded = encode_socket(&at_limit).expect("encode at limit");
    assert_eq!(encoded.len(), MAX_SOCKET_FRAME_BYTES);
    assert!(
        SnapshotSplitter::new(&at_limit)
            .expect("check limit")
            .is_none()
    );

    let above = snapshot_envelope(json!({"cursor": 3, "data": "a".repeat(fill + 1)}));
    let frames = split_frames(&above);
    assert!(frames.len() >= 2);
    for (index, frame) in frames.iter().enumerate() {
        assert_eq!(frame.kind, EnvelopeKind::Snapshot);
        assert_eq!(frame.id.as_deref(), Some(SUBSCRIPTION_ID));
        assert_eq!(frame.name, CATALOG_STREAM);
        let part = snapshot_part_from_payload(&frame.payload)
            .expect("part payload")
            .expect("split part");
        assert_eq!(part.index, u32::try_from(index).expect("index"));
        assert_eq!(part.count, u32::try_from(frames.len()).expect("count"));
        assert!(encode_socket(frame).expect("part fits frame").len() <= MAX_SOCKET_FRAME_BYTES);
    }
    assert_eq!(join_frames(&frames), above.payload);
    assert_eq!(frames[0].payload[SNAPSHOT_PART_FIELD]["index"], 0);
}

#[test]
fn a42_b184_split_parts_join_with_control_and_unicode_text() {
    let control = snapshot_envelope(json!({
        "cursor": 1,
        "data": "\u{1}".repeat(1_500_000),
        "text": "€".repeat(3_100_000)
    }));
    let control_frames = split_frames(&control);
    assert!(control_frames.len() >= 2);
    for frame in &control_frames {
        assert!(encode_socket(frame).expect("part fits").len() <= MAX_SOCKET_FRAME_BYTES);
    }
    assert_eq!(join_frames(&control_frames), control.payload);
}

#[test]
fn a42_b184_joiner_rejects_bad_order_count_and_shape() {
    let mut joiner = SnapshotJoiner::new();
    assert_eq!(
        joiner.accept(part(1, 2, "{}")),
        Err(WireFailure::InvalidEnvelope)
    );
    assert!(!joiner.is_joining());
    assert_eq!(joiner.accept(part(0, 2, "{")), Ok(SnapshotJoin::Pending));
    assert!(joiner.is_joining());
    assert_eq!(
        joiner.accept(part(1, 3, "}")),
        Err(WireFailure::InvalidEnvelope)
    );
    assert!(!joiner.is_joining());
    assert_eq!(
        joiner.accept(part(0, 1, "{}")),
        Err(WireFailure::InvalidEnvelope)
    );
    assert_eq!(
        snapshot_part_from_payload(&json!({"snapshot_part": {"index": 0}})),
        Err(WireFailure::InvalidEnvelope)
    );
    assert_eq!(snapshot_part_from_payload(&json!({"cursor": 1})), Ok(None));
}

#[test]
fn a42_b184_joiner_rejects_bad_json_parts() {
    let mut joiner = SnapshotJoiner::new();
    assert_eq!(joiner.accept(part(0, 2, "{")), Ok(SnapshotJoin::Pending));
    assert_eq!(
        joiner.accept(part(1, 2, "not-json")),
        Err(WireFailure::InvalidEnvelope)
    );
    assert!(!joiner.is_joining());
    assert_eq!(joiner.accept(part(0, 2, "[]")), Ok(SnapshotJoin::Pending));
    assert_eq!(
        joiner.accept(part(1, 2, "")),
        Err(WireFailure::InvalidEnvelope)
    );
}
