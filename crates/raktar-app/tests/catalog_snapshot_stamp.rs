//! Integration tests for catalog snapshot stamping of spec 14 B12, B15, A6 and 01 B13.

use std::time::{Duration, Instant};

use raktar_app::environment_data::{
    EnvironmentAction, EnvironmentDataController, EnvironmentEvent, EnvironmentViewData,
    SubscriptionToken,
};
use raktar_app::stream_controller::{STREAM_RETRY_FIRST, StreamAction, StreamController};
use raktar_client::{CatalogStreamEvent, ProfileStamp, SNAPSHOT_RESUME_MAX_AGE, SnapshotStamp};
use raktar_wire::{CatalogSnapshot, EnvironmentPart, EnvironmentSnapshot, EnvironmentUpdate};
use serde_json::{Value, json};

const LIVE_SERVER_VERSION: &str = "9.4.1";
const UPDATED_SERVER_VERSION: &str = "9.5.0";
const LIVE_MIGRATION_HEAD: Option<i64> = Some(7);
const UPDATED_MIGRATION_HEAD: Option<i64> = Some(8);
const FIRST_CURSOR: u64 = 12;
const SECOND_CURSOR: u64 = 20;
const ONE_SECOND: Duration = Duration::from_secs(1);
const ONE_MINUTE: Duration = Duration::from_secs(60);
const TWELVE_HOURS: Duration = Duration::from_secs(12 * 3_600);

fn profile_json(server_version: &str, migration_head: Option<i64>) -> Value {
    let mut value = json!({
        "environment_identity": "env-live",
        "display_name": "Workstation",
        "platform": {"os": "windows", "architecture": "x86_64"},
        "server_version": server_version,
        "protocol_version": 1,
    });
    if let Some(head) = migration_head {
        value["migration_head"] = json!(head);
    }
    value
}

fn environment_snapshot(server_version: &str, migration_head: Option<i64>) -> EnvironmentSnapshot {
    EnvironmentSnapshot {
        environment_profile: profile_json(server_version, migration_head),
        server_settings: json!({"display_name": "Workstation"}),
        keyboard_bindings: json!({"effective": [], "problems": []}),
        provider_records: json!([]),
        local_agent_settings: json!([]),
        startup_report: None,
    }
}

fn catalog_snapshot(cursor: u64) -> CatalogSnapshot {
    CatalogSnapshot {
        cursor,
        projects: vec![json!({"id": "p1", "title": "Work"})],
        threads: vec![json!({"id": "t1", "project_id": "p1", "title": "Alpha"})],
        retired_threads: Vec::new(),
    }
}

fn live_profile_from_environment(
    server_version: &str,
    migration_head: Option<i64>,
    now: Instant,
) -> (EnvironmentDataController, SubscriptionToken, ProfileStamp) {
    let (env, actions) = EnvironmentDataController::new().apply(EnvironmentEvent::Connected, now);
    let token = match actions.as_slice() {
        [EnvironmentAction::Subscribe(token)] => *token,
        other => panic!("expected subscribe action, got {other:?}"),
    };
    let snapshot = environment_snapshot(server_version, migration_head);
    let (env, _) = env.apply(EnvironmentEvent::Snapshot(token, Box::new(snapshot)), now);
    let EnvironmentViewData::Live(parts) = env.view() else {
        panic!("expected live environment view");
    };
    let stamp = ProfileStamp::from_environment_profile(&parts.environment_profile)
        .expect("live profile stamp");
    (env, token, stamp)
}

fn open_stamped_catalog(
    now: Instant,
    server_version: &str,
    migration_head: Option<i64>,
) -> StreamController {
    let (_, _, stamp) = live_profile_from_environment(server_version, migration_head, now);
    let mut controller = StreamController::new();
    let _ = controller.start(now);
    controller.set_profile(Some(stamp));
    let _ = controller.catalog_event(
        CatalogStreamEvent::Snapshot(catalog_snapshot(FIRST_CURSOR)),
        now,
    );
    let _ = controller.catalog_event(CatalogStreamEvent::Marker(None), now);
    controller
}

#[test]
fn b12_b15_01_b13_stored_catalog_stamp_comes_from_live_profile() {
    assert_ne!(LIVE_SERVER_VERSION, env!("CARGO_PKG_VERSION"));
    let t0 = Instant::now();
    let controller = open_stamped_catalog(t0, LIVE_SERVER_VERSION, LIVE_MIGRATION_HEAD);
    assert_eq!(
        controller.catalog_stamp(),
        Some(&SnapshotStamp {
            server_version: LIVE_SERVER_VERSION.to_string(),
            migration_head: LIVE_MIGRATION_HEAD,
            loaded_at: t0,
        })
    );
}

#[test]
fn b15_a6_reconnect_within_twelve_hours_with_matching_profile_resumes_cursor() {
    assert_eq!(SNAPSHOT_RESUME_MAX_AGE, TWELVE_HOURS);
    let t0 = Instant::now();
    let mut controller = open_stamped_catalog(t0, LIVE_SERVER_VERSION, LIVE_MIGRATION_HEAD);
    let _ = controller.connection_lost(t0);
    let before_limit = t0 + SNAPSHOT_RESUME_MAX_AGE - ONE_SECOND;
    let (_, _, same_profile) =
        live_profile_from_environment(LIVE_SERVER_VERSION, LIVE_MIGRATION_HEAD, before_limit);
    controller.set_profile(Some(same_profile));
    let actions = controller.connection_ready(before_limit);
    assert!(actions.contains(&StreamAction::SubscribeCatalog(Some(FIRST_CURSOR))));
}

#[test]
fn b15_a6_reconnect_with_new_server_version_loads_fresh_snapshot() {
    let t0 = Instant::now();
    let mut controller = open_stamped_catalog(t0, LIVE_SERVER_VERSION, LIVE_MIGRATION_HEAD);
    let _ = controller.connection_lost(t0);
    let reconnect_at = t0 + ONE_MINUTE;
    let (_, _, updated) =
        live_profile_from_environment(UPDATED_SERVER_VERSION, LIVE_MIGRATION_HEAD, reconnect_at);
    controller.set_profile(Some(updated));
    let actions = controller.connection_ready(reconnect_at);
    assert!(actions.contains(&StreamAction::SubscribeCatalog(None)));
    let _ = controller.catalog_event(
        CatalogStreamEvent::Snapshot(catalog_snapshot(SECOND_CURSOR)),
        reconnect_at,
    );
    assert_eq!(
        controller.catalog_stamp(),
        Some(&SnapshotStamp {
            server_version: UPDATED_SERVER_VERSION.to_string(),
            migration_head: LIVE_MIGRATION_HEAD,
            loaded_at: reconnect_at,
        })
    );
}

#[test]
fn b15_a6_reconnect_with_new_migration_head_loads_fresh_snapshot() {
    let t0 = Instant::now();
    let cases = [
        (LIVE_MIGRATION_HEAD, UPDATED_MIGRATION_HEAD),
        (LIVE_MIGRATION_HEAD, None),
        (None, LIVE_MIGRATION_HEAD),
    ];
    for (initial_head, next_head) in cases {
        let mut controller = open_stamped_catalog(t0, LIVE_SERVER_VERSION, initial_head);
        let _ = controller.connection_lost(t0);
        let reconnect_at = t0 + ONE_MINUTE;
        let (_, _, updated) =
            live_profile_from_environment(LIVE_SERVER_VERSION, next_head, reconnect_at);
        controller.set_profile(Some(updated));
        let actions = controller.connection_ready(reconnect_at);
        assert!(actions.contains(&StreamAction::SubscribeCatalog(None)));
    }
}

#[test]
fn b15_a6_reconnect_after_twelve_hours_loads_fresh_snapshot() {
    let t0 = Instant::now();
    for reconnect_at in [
        t0 + SNAPSHOT_RESUME_MAX_AGE,
        t0 + SNAPSHOT_RESUME_MAX_AGE + ONE_SECOND,
    ] {
        let mut controller = open_stamped_catalog(t0, LIVE_SERVER_VERSION, LIVE_MIGRATION_HEAD);
        let _ = controller.connection_lost(t0);
        let (_, _, same_profile) =
            live_profile_from_environment(LIVE_SERVER_VERSION, LIVE_MIGRATION_HEAD, reconnect_at);
        controller.set_profile(Some(same_profile));
        let actions = controller.connection_ready(reconnect_at);
        assert!(actions.contains(&StreamAction::SubscribeCatalog(None)));
    }
}

#[test]
fn b15_a6_01_b13_live_profile_update_forces_fresh_snapshot_on_catalog_retry() {
    let t0 = Instant::now();
    let (env, token, initial_stamp) =
        live_profile_from_environment(LIVE_SERVER_VERSION, LIVE_MIGRATION_HEAD, t0);
    let mut controller = StreamController::new();
    let _ = controller.start(t0);
    controller.set_profile(Some(initial_stamp));
    let _ = controller.catalog_event(
        CatalogStreamEvent::Snapshot(catalog_snapshot(FIRST_CURSOR)),
        t0,
    );
    let _ = controller.catalog_event(CatalogStreamEvent::Marker(None), t0);

    let update = EnvironmentUpdate {
        part: EnvironmentPart::EnvironmentProfile,
        value: profile_json(LIVE_SERVER_VERSION, UPDATED_MIGRATION_HEAD),
    };
    let (env, _) = env.apply(EnvironmentEvent::Update(token, update), t0 + ONE_SECOND);
    let EnvironmentViewData::Live(parts) = env.view() else {
        panic!("expected live environment view");
    };
    let next_stamp = ProfileStamp::from_environment_profile(&parts.environment_profile)
        .expect("updated profile stamp");
    controller.set_profile(Some(next_stamp));
    let _ = controller.catalog_event(CatalogStreamEvent::Closed, t0 + ONE_SECOND);
    let retry = controller.tick(t0 + ONE_SECOND + STREAM_RETRY_FIRST);
    assert!(retry.contains(&StreamAction::SubscribeCatalog(None)));
}

#[test]
fn b15_missing_profile_leaves_no_stamp_and_loads_fresh_snapshot() {
    let t0 = Instant::now();
    let mut controller = StreamController::new();
    let _ = controller.start(t0);
    let _ = controller.catalog_event(
        CatalogStreamEvent::Snapshot(catalog_snapshot(FIRST_CURSOR)),
        t0,
    );
    let _ = controller.catalog_event(CatalogStreamEvent::Marker(None), t0);
    assert_eq!(controller.catalog_stamp(), None);
    let _ = controller.connection_lost(t0);
    let actions = controller.connection_ready(t0 + ONE_SECOND);
    assert!(actions.contains(&StreamAction::SubscribeCatalog(None)));
}

#[test]
fn b15_a6_valid_stamp_with_missing_profile_on_reconnect_loads_fresh_snapshot() {
    let t0 = Instant::now();
    let mut controller = open_stamped_catalog(t0, LIVE_SERVER_VERSION, LIVE_MIGRATION_HEAD);
    assert!(controller.catalog_stamp().is_some());
    let _ = controller.connection_lost(t0);
    controller.set_profile(None);
    let actions = controller.connection_ready(t0 + ONE_SECOND);
    assert!(actions.contains(&StreamAction::SubscribeCatalog(None)));
}
