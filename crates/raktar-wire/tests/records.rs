use raktar_wire::{
    CatalogChange, CatalogLocation, CatalogSnapshot, CatalogUpdate, ConnectionPass,
    HistoryPageReply, Marker, PassReply, SessionStartReply, SessionStartRequest, SessionToken,
    StartupToken, SubscribeRequest, TextChunk, TextChunkTargetKind, ThreadSnapshot, ThreadUpdate,
    Timestamp,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

fn round_trip<T>(record: &T, expected: Value)
where
    T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let encoded = serde_json::to_value(record).expect("serialize record");
    assert_eq!(encoded, expected);
    let decoded: T = serde_json::from_value(encoded).expect("deserialize record");
    assert_eq!(decoded, *record);
}

fn timestamp(text: &str) -> Timestamp {
    Timestamp::new(text).expect("timestamp")
}

#[test]
fn session_records_round_trip() {
    let request = SessionStartRequest {
        startup_token: StartupToken::new("startup-secret"),
    };
    round_trip(&request, json!({"startup_token": "startup-secret"}));
    let reply = SessionStartReply {
        session_token: SessionToken::new("session-secret"),
        scopes: vec!["state-read".into(), "state-operate".into()],
        expires_at: timestamp("2026-12-21T16:00:00Z"),
    };
    round_trip(
        &reply,
        json!({
            "session_token": "session-secret",
            "scopes": ["state-read", "state-operate"],
            "expires_at": "2026-12-21T16:00:00Z"
        }),
    );
    let pass = PassReply {
        pass: ConnectionPass::new("pass-secret"),
        expires_at: timestamp("2026-12-21T16:05:00Z"),
    };
    round_trip(
        &pass,
        json!({"pass": "pass-secret", "expires_at": "2026-12-21T16:05:00Z"}),
    );
}

#[test]
fn secret_debug_output_is_redacted() {
    let startup = StartupToken::new("startup-secret");
    let session = SessionToken::new("session-secret");
    let pass = ConnectionPass::new("pass-secret");
    for (debug, secret) in [
        (format!("{startup:?}"), "startup-secret"),
        (format!("{session:?}"), "session-secret"),
        (format!("{pass:?}"), "pass-secret"),
    ] {
        assert!(!debug.contains(secret), "debug leaked secret: {debug}");
        assert!(
            debug.contains("redacted"),
            "debug must say redacted: {debug}"
        );
    }
    assert_eq!(startup.expose(), "startup-secret");
    assert_eq!(session.expose(), "session-secret");
    assert_eq!(pass.expose(), "pass-secret");
}

#[test]
fn catalog_snapshot_round_trips_with_empty_retired_threads() {
    let snapshot = CatalogSnapshot {
        cursor: 12,
        projects: vec![json!({"id": "project-1"})],
        threads: vec![json!({"id": "thread-1"})],
        retired_threads: Vec::new(),
    };
    round_trip(
        &snapshot,
        json!({
            "cursor": 12,
            "projects": [{"id": "project-1"}],
            "threads": [{"id": "thread-1"}],
            "retired_threads": []
        }),
    );
}

#[test]
fn catalog_update_round_trips_record_and_id_changes() {
    let active = CatalogUpdate {
        cursor: 8,
        change: Some(CatalogChange {
            change_type: "thread-changed".into(),
            location: Some(CatalogLocation::Active),
            record: Some(json!({"id": "thread-1", "title": "first"})),
            id: None,
        }),
    };
    round_trip(
        &active,
        json!({
            "cursor": 8,
            "change": {
                "type": "thread-changed",
                "location": "active",
                "record": {"id": "thread-1", "title": "first"}
            }
        }),
    );
    let removed = CatalogUpdate {
        cursor: 9,
        change: Some(CatalogChange {
            change_type: "project-removed".into(),
            location: None,
            record: None,
            id: Some("project-1".into()),
        }),
    };
    round_trip(
        &removed,
        json!({"cursor": 9, "change": {"type": "project-removed", "id": "project-1"}}),
    );
    let archived = serde_json::to_value(CatalogLocation::Archived).expect("location");
    assert_eq!(archived, json!("archived"));
    let retired = serde_json::to_value(CatalogLocation::Retired).expect("location");
    assert_eq!(retired, json!("retired"));
}

#[test]
fn catalog_update_round_trips_cursor_only_update() {
    let update = CatalogUpdate {
        cursor: 10,
        change: None,
    };
    round_trip(&update, json!({"cursor": 10}));
}

#[test]
fn thread_snapshot_round_trips_with_optional_fields() {
    let minimal = ThreadSnapshot {
        cursor: 4,
        projection: json!({"thread_id": "thread-1"}),
        older_page_token: None,
        has_older_items: None,
    };
    round_trip(
        &minimal,
        json!({"cursor": 4, "projection": {"thread_id": "thread-1"}}),
    );
    let full = ThreadSnapshot {
        cursor: 5,
        projection: json!({"thread_id": "thread-1"}),
        older_page_token: Some("opaque-cursor".into()),
        has_older_items: Some(true),
    };
    round_trip(
        &full,
        json!({
            "cursor": 5,
            "projection": {"thread_id": "thread-1"},
            "older_page_token": "opaque-cursor",
            "has_older_items": true
        }),
    );
}

#[test]
fn thread_update_round_trips_event() {
    let with_event = ThreadUpdate {
        cursor: 6,
        event: Some(json!({"event_type": "future-type"})),
        text_chunk: None,
    };
    round_trip(
        &with_event,
        json!({"cursor": 6, "event": {"event_type": "future-type"}}),
    );
}

#[test]
fn thread_update_round_trips_text_chunk() {
    let chunk = TextChunk {
        target_kind: TextChunkTargetKind::ActivityItem,
        target_id: "activity-1".into(),
        offset: 5,
        chunk: " world".into(),
        recorded_at: timestamp("2026-12-21T16:00:00Z"),
        is_final: Some(true),
        updated_at: Some(timestamp("2026-12-21T16:00:01Z")),
        pair_updated_at: Some(timestamp("2026-12-21T16:00:02Z")),
    };
    let with_chunk = ThreadUpdate {
        cursor: 7,
        event: None,
        text_chunk: Some(chunk),
    };
    round_trip(
        &with_chunk,
        json!({
            "cursor": 7,
            "text_chunk": {
                "target_kind": "activity_item",
                "target_id": "activity-1",
                "offset": 5,
                "chunk": " world",
                "recorded_at": "2026-12-21T16:00:00Z",
                "final": true,
                "updated_at": "2026-12-21T16:00:01Z",
                "pair_updated_at": "2026-12-21T16:00:02Z"
            }
        }),
    );
    for (kind, name) in [
        (TextChunkTargetKind::Message, "message"),
        (TextChunkTargetKind::ActivityItem, "activity_item"),
        (TextChunkTargetKind::Plan, "plan"),
    ] {
        let encoded = serde_json::to_value(kind).expect("serialize target kind");
        assert_eq!(encoded, json!(name));
    }
}

#[test]
fn history_page_reply_round_trips_and_requires_next_cursor() {
    let last = HistoryPageReply {
        items: vec![json!({"id": "item-1"})],
        next_cursor: None,
        has_older_items: false,
    };
    round_trip(
        &last,
        json!({"items": [{"id": "item-1"}], "next_cursor": null, "has_older_items": false}),
    );
    let more = HistoryPageReply {
        items: Vec::new(),
        next_cursor: Some("older".into()),
        has_older_items: true,
    };
    round_trip(
        &more,
        json!({"items": [], "next_cursor": "older", "has_older_items": true}),
    );
    let missing = json!({"items": [], "has_older_items": false});
    assert!(serde_json::from_value::<HistoryPageReply>(missing).is_err());
}

#[test]
fn records_ignore_unknown_fields() {
    let reply: SessionStartReply = serde_json::from_value(json!({
        "session_token": "session-secret",
        "scopes": [],
        "expires_at": "2026-12-21T16:00:00Z",
        "future_field": 1
    }))
    .expect("unknown field ignored");
    assert!(reply.scopes.is_empty());
}

#[test]
fn marker_record_round_trips_with_and_without_cursor() {
    round_trip(&Marker { cursor: None }, json!({}));
    round_trip(&Marker { cursor: Some(9) }, json!({"cursor": 9}));
}

#[test]
fn subscribe_request_round_trips_optional_fields() {
    round_trip(&SubscribeRequest::default(), json!({}));
    let full = SubscribeRequest {
        cursor: Some(4),
        thread_id: Some("thread-1".into()),
        stream_text: Some(true),
        wait_for_marker: Some(true),
    };
    round_trip(
        &full,
        json!({
            "cursor": 4,
            "thread_id": "thread-1",
            "stream_text": true,
            "wait_for_marker": true
        }),
    );
    let waiting = SubscribeRequest {
        wait_for_marker: Some(true),
        ..SubscribeRequest::default()
    };
    round_trip(&waiting, json!({"wait_for_marker": true}));
}
