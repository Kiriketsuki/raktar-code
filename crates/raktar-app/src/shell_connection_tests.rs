//! Unit tests for LocalConnectionShell identity-change stream cleanup.

use std::sync::mpsc;
use std::time::Instant;

use raktar_client::{CatalogPhase, ConnectionState, ConnectionUpdate, ThreadPhase};
use raktar_wire::{CatalogSnapshot, ThreadSnapshot};
use serde_json::json;

use super::*;
use crate::launcher::LauncherConfig;

impl LocalConnectionShell {
    pub(crate) fn install_test_updates(
        &mut self,
        updates: Receiver<ConnectionUpdate>,
        identity: Option<&str>,
    ) {
        self.updates = Some(updates);
        self.view = self.view.clone().apply_update(ConnectionUpdate {
            state: ConnectionState::Connected,
            failure: None,
            retry_delay: None,
            identity: identity.map(str::to_string),
            address_generation: 0,
        });
        self.last_connection = ConnectionState::Connected;
    }
}

fn test_shell() -> LocalConnectionShell {
    let dir = std::env::temp_dir().join(format!("raktar-shell-conn-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let binary = std::env::current_exe().expect("current exe");
    let launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(dir), binary).expect("launcher");
    LocalConnectionShell::new(launcher)
}

fn seed_old_identity(shell: &mut LocalConnectionShell) -> mpsc::Sender<ConnectionUpdate> {
    assert!(shell.updates.is_none(), "take real updates first");
    let (tx, rx) = mpsc::channel();
    let now = Instant::now();
    let mut controller = StreamController::new();
    let _ = controller.start(now);
    controller.set_identity(Some("env-a"));
    controller.set_profile(Some(raktar_client::ProfileStamp {
        server_version: "1.2.3".to_string(),
        migration_head: Some(4),
    }));
    let _ = controller.catalog_event(
        CatalogStreamEvent::Snapshot(CatalogSnapshot {
            cursor: 1,
            projects: vec![json!({"id": "p1", "title": "Work"})],
            threads: vec![json!({"id": "t1", "project_id": "p1", "title": "Old"})],
            retired_threads: Vec::new(),
        }),
        now,
    );
    let _ = controller.catalog_event(CatalogStreamEvent::Marker(None), now);
    let _ = controller.route_changed(Some("t1".to_string()), now);
    let _ = controller.thread_event(
        ThreadStreamEvent::Snapshot(ThreadSnapshot {
            cursor: 2,
            projection: json!({"thread": {"thread_id": "t1", "title": "Old"}}),
            older_page_token: None,
            has_older_items: None,
        }),
        now,
    );
    let _ = controller.thread_event(ThreadStreamEvent::Marker, now);
    shell.updates = Some(rx);
    shell.view = shell.view.clone().apply_update(ConnectionUpdate {
        state: ConnectionState::Connected,
        failure: None,
        retry_delay: None,
        identity: Some("env-a".to_string()),
        address_generation: 0,
    });
    shell.last_connection = ConnectionState::Connected;
    shell.desired_thread_id = Some("t1".to_string());
    shell.streams = Some(controller);
    shell.refresh_stream_notices();
    let _ = shell.take_stream_notices();
    tx
}

#[test]
fn b161_identity_change_drops_last_thread_last_catalog_and_queued_notices() {
    let mut shell = test_shell();
    let tx = seed_old_identity(&mut shell);
    assert!(shell.last_thread.is_some());
    assert!(shell.last_catalog.is_some());

    // Queue a stale notice from env-a before the identity update arrives.
    shell.resend_notices();
    assert!(!shell.stream_notices.is_empty());

    tx.send(ConnectionUpdate {
        state: ConnectionState::Connected,
        failure: None,
        retry_delay: None,
        identity: Some("env-b".to_string()),
        address_generation: 0,
    })
    .expect("send identity change");
    shell.poll_updates();

    assert!(shell.take_identity_changed());
    assert!(!shell.take_identity_changed());
    assert!(shell.last_thread.is_none());
    assert!(shell.catalog_stamp().is_none());
    assert!(shell.desired_thread_id.is_none());
    assert_eq!(shell.last_connection, ConnectionState::Connecting);
    let notices = shell.take_stream_notices();
    assert!(
        notices.iter().all(|notice| !matches!(
            notice,
            StreamNotice::Thread(Some(data)) if data.environment_id.as_deref() == Some("env-a")
        )),
        "old thread notice must be dropped on identity change"
    );
    assert!(
        notices.iter().all(|notice| !matches!(
            notice,
            StreamNotice::Catalog { environment_id, .. } if environment_id.as_deref() == Some("env-a")
        )),
        "old catalog notice must be dropped on identity change"
    );

    // Reopening a window via resend_notices sends no old thread or old catalog.
    shell.resend_notices();
    let resent = shell.take_stream_notices();
    assert!(
        resent
            .iter()
            .all(|notice| !matches!(notice, StreamNotice::Thread(Some(_)))),
        "new window must receive no old thread data"
    );
    assert!(
        resent.iter().all(|notice| !matches!(
            notice,
            StreamNotice::Catalog { data, .. } if data.phase != CatalogPhase::Empty
        )),
        "new window must receive no old catalog rows"
    );
}

#[test]
fn b160_b161_same_identity_keeps_last_thread_and_last_catalog() {
    let mut shell = test_shell();
    let tx = seed_old_identity(&mut shell);
    tx.send(ConnectionUpdate {
        state: ConnectionState::Connected,
        failure: None,
        retry_delay: None,
        identity: Some("env-a".to_string()),
        address_generation: 0,
    })
    .expect("send same identity");
    shell.poll_updates();

    assert!(!shell.take_identity_changed());
    let kept = shell.last_thread.as_ref().expect("kept thread");
    assert_eq!(kept.environment_id.as_deref(), Some("env-a"));
    assert_eq!(kept.phase, ThreadPhase::Live);
    assert!(shell.catalog_stamp().is_some());
    assert_eq!(shell.desired_thread_id.as_deref(), Some("t1"));
    let (env, catalog) = shell.last_catalog.as_ref().expect("kept catalog");
    assert_eq!(env.as_deref(), Some("env-a"));
    assert_eq!(catalog.phase, CatalogPhase::Live);
}

#[test]
fn case2_identity_matches_checks_identity_and_pending_address_confirmation() {
    let mut shell = test_shell();
    let tx = seed_old_identity(&mut shell);
    shell.forwarded_address = Some("http://127.0.0.1:4100".to_string());
    shell.last_connected_address = Some("http://127.0.0.1:4100".to_string());
    shell.pending_address_confirmation = false;

    assert!(shell.identity_matches(Some("env-a")));
    assert!(!shell.identity_matches(Some("env-b")));
    assert!(!shell.identity_matches(None));
    assert!(!shell.identity_matches(Some("   ")));

    shell.pending_address_confirmation = true;
    assert!(shell.identity_matches(Some("env-a")));
    assert!(!shell.identity_matches(None));
    assert!(!shell.identity_matches(Some("   ")));
    shell.lookup_thread("t1".to_string(), None);
    assert!(shell.thread_lookups.is_empty());
    let _ = shell.take_stream_notices();

    shell.forwarded_address = Some("http://127.0.0.1:4200".to_string());
    tx.send(ConnectionUpdate {
        state: ConnectionState::Connected,
        failure: None,
        retry_delay: None,
        identity: Some("env-a".to_string()),
        address_generation: 0,
    })
    .expect("send connected confirmation");
    shell.poll_updates();

    assert!(!shell.pending_address_confirmation);
    assert_eq!(
        shell.last_connected_address.as_deref(),
        Some("http://127.0.0.1:4200")
    );
    assert!(shell.identity_matches(Some("env-a")));
}

#[test]
fn race_stale_connected_update_does_not_clear_pending_address_confirmation() {
    let mut shell = test_shell();
    let tx = seed_old_identity(&mut shell);
    shell.view = shell.view.clone().apply_update(ConnectionUpdate {
        state: ConnectionState::Connecting,
        failure: None,
        retry_delay: None,
        identity: Some("env-a".to_string()),
        address_generation: 0,
    });
    shell.expected_address_generation = 1;
    shell.pending_address_confirmation = true;

    tx.send(ConnectionUpdate {
        state: ConnectionState::Connected,
        failure: None,
        retry_delay: None,
        identity: Some("env-a".to_string()),
        address_generation: 0,
    })
    .expect("send stale connected update");
    shell.poll_updates();

    assert!(shell.pending_address_confirmation);
    assert_ne!(shell.view.state, ConnectionState::Connected);

    tx.send(ConnectionUpdate {
        state: ConnectionState::Connected,
        failure: None,
        retry_delay: None,
        identity: Some("env-b".to_string()),
        address_generation: 1,
    })
    .expect("send current connected update");
    shell.poll_updates();

    assert!(!shell.pending_address_confirmation);
    assert_eq!(shell.view.state, ConnectionState::Connected);
    assert_eq!(shell.view.identity.as_deref(), Some("env-b"));
}

#[test]
fn case4_no_thread_subscription_or_lookup_while_disconnected() {
    let mut shell = test_shell();
    let tx = seed_old_identity(&mut shell);
    shell.view = shell.view.clone().apply_update(ConnectionUpdate {
        state: ConnectionState::Connecting,
        failure: None,
        retry_delay: None,
        identity: Some("env-a".to_string()),
        address_generation: 0,
    });
    shell.apply_connection_state(ConnectionState::Connecting, Instant::now());
    let _ = shell.take_stream_notices();

    shell.lookup_thread("t1".to_string(), None);
    assert!(shell.thread_lookups.is_empty());
    let notices = shell.take_stream_notices();
    assert!(matches!(
        notices.as_slice(),
        [StreamNotice::ThreadLookup {
            environment_id: Some(env),
            thread_id,
            answer: PromotingAnswer::NoAnswerYet,
        }] if env == "env-a" && thread_id == "t1"
    ));

    tx.send(ConnectionUpdate {
        state: ConnectionState::Connecting,
        failure: None,
        retry_delay: None,
        identity: Some("env-b".to_string()),
        address_generation: 0,
    })
    .expect("send disconnected identity change");
    shell.poll_updates();
    assert!(shell.take_identity_changed());
    let _ = shell.take_stream_notices();

    shell.set_thread(Some("t1".to_string()));
    assert!(shell.thread_subscription.is_none());
}

fn shutdown_test_client(
    shell: &mut LocalConnectionShell,
    real_updates: Receiver<ConnectionUpdate>,
) {
    shell.thread_subscription = None;
    shell.catalog_subscription = None;
    if let Some(client) = shell.client.take() {
        let owned = Arc::try_unwrap(client).ok().expect("sole client");
        owned.shutdown().expect("shutdown");
    }
    shell.updates = None;
    drop(real_updates);
}

#[test]
fn set_thread_during_pending_address_confirmation_resumes_on_batched_reconnect() {
    let listener_a = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind a");
    let listener_b = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind b");
    let base_a = format!("http://{}", listener_a.local_addr().expect("addr a"));
    let base_b = format!("http://{}", listener_b.local_addr().expect("addr b"));
    let mut shell = test_shell();
    shell.start_client(&base_a).expect("start client");
    // Keep the real client receiver alive until shutdown so the client thread stays running.
    let real_updates = shell.updates.take().expect("real client updates");
    let tx = seed_old_identity(&mut shell);
    shell.forwarded_ready = true;
    shell.forwarded_address = Some(base_a.clone());
    shell.last_connected_address = Some(base_a);
    shell.set_thread(None);
    let _ = shell.take_stream_notices();

    shell.forward_ready(&base_b).expect("forward ready b");
    assert_eq!(shell.last_connection, ConnectionState::Connecting);
    shell.set_thread(Some("t1".to_string()));
    assert!(shell.thread_subscription.is_none());
    assert_eq!(
        shell.last_thread.as_ref().expect("held").phase,
        ThreadPhase::Held
    );
    for state in [ConnectionState::Connecting, ConnectionState::Connected] {
        let update = ConnectionUpdate {
            state,
            failure: None,
            retry_delay: None,
            identity: Some("env-a".to_string()),
            address_generation: 1,
        };
        tx.send(update).expect("send batched update");
    }
    shell.poll_updates();
    shell.poll_streams(Instant::now());
    assert!(!shell.pending_address_confirmation);
    assert_eq!(shell.last_connection, ConnectionState::Connected);
    assert!(shell.thread_subscription.is_some());
    assert_eq!(
        shell.last_thread.as_ref().expect("resumed").phase,
        ThreadPhase::Synchronizing
    );
    shutdown_test_client(&mut shell, real_updates);
}
