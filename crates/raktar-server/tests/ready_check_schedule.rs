mod common;
mod ready_check_support;

use std::fs;
use std::time::{Duration, Instant};

use raktar_core::{
    DISPLAY_NAME_KEY, ENVIRONMENT_SETTING_KIND, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID,
    PROVIDER_DISABLED_MESSAGE, PROVIDER_NOT_CONFIGURED_MESSAGE, PROVIDER_RECORD_KIND,
    PROVIDER_RECORD_SAVED_EVENT, decode_stored_provider_record, encode_local_agent_settings_record,
};
use raktar_messages::{LocalAgentEnvironmentVariable, ProviderStatus, SignInStatus};
use raktar_server::command_task::CommandSystem;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_ready::{
    MODEL_UPDATE_WAIT_TIMEOUT, PERIODIC_CHECK_INTERVAL, PERIODIC_FAILURE_RETRY_INTERVAL,
    PROVIDER_CHECK_TIMEOUT, SESSION_DELETE_LIMIT,
};
use raktar_server::state_home;
use raktar_store::Store;
use ready_check_support::*;

const PROVIDER_RECORD_SELECT: &str =
    "SELECT record_text FROM read_models WHERE kind = ?1 AND \"key\" = ?2";

#[test]
fn a12_b32_default_check_limits_match_the_spec() {
    assert_eq!(PROVIDER_CHECK_TIMEOUT, Duration::from_secs(60));
    assert_eq!(MODEL_UPDATE_WAIT_TIMEOUT, Duration::from_secs(5));
    assert_eq!(PERIODIC_CHECK_INTERVAL, Duration::from_secs(300));
    assert_eq!(PERIODIC_FAILURE_RETRY_INTERVAL, Duration::from_secs(30));
    assert_eq!(SESSION_DELETE_LIMIT, Duration::from_secs(5));
}

#[test]
fn b31_e8_production_start_runs_initial_check_on_fresh_home() {
    let home = common::TempHome::new("ready-startup-fresh");
    let port = common::free_loopback_port("127.0.0.1");
    let process = common::spawn_ready(&home.path, "127.0.0.1", port);
    let connection =
        rusqlite::Connection::open(state_home::database_path(&home.path)).expect("raw db");
    connection
        .busy_timeout(Duration::from_secs(10))
        .expect("busy timeout");
    let deadline = Instant::now() + WAIT;
    let record = loop {
        let row = connection.query_row(
            PROVIDER_RECORD_SELECT,
            rusqlite::params![PROVIDER_RECORD_KIND, LOCAL_PROVIDER_ID],
            |row| row.get::<_, String>(0),
        );
        if let Ok(text) = row
            && let Ok(record) = decode_stored_provider_record(&text)
            && record.status == ProviderStatus::Warning
            && !record.found
            && record.message.as_deref() == Some(PROVIDER_NOT_CONFIGURED_MESSAGE)
        {
            break record;
        }
        assert!(
            Instant::now() < deadline,
            "provider record was not published at start"
        );
        std::thread::sleep(POLL);
    };
    drop(connection);
    assert_eq!(record.sign_in_status, SignInStatus::Unknown);
    assert_eq!(record.models.len(), 1);
    assert_eq!(record.models[0].id, "default");
    process.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a12_b31_b35_e9_periodic_detection_failure_retries_then_publishes_error() {
    let clock = AdvanceClock::new();
    let mut config = base_config(clock.clone());
    config.periodic_interval = Duration::from_millis(140);
    config.periodic_retry_interval = Duration::from_millis(40);
    let rig = start_rig("ready-a12-retry", clock.clone(), config).await;
    wait_initial_record(&rig).await;
    let binary = fake_agent_path();
    let copied = rig
        .home
        .path
        .join(format!("{}.exe", common::unique_name("fake-copy")));
    fs::copy(&binary, &copied).expect("copy fake agent");
    let settings = agent_settings(&copied, &["--models", "a=Alpha,b=Beta"]);
    save_agent(&rig, "cmd-a12-ready", settings).await;
    let ready = wait_ready(&rig).await;
    fs::remove_file(&copied).expect("remove fake agent");
    clock.advance_seconds(901);
    wait_status(&rig, |status| status.consecutive_periodic_failures == 1).await;
    let kept = current_records(&rig).await;
    assert_eq!(kept[0].record, ready);
    let failed = wait_for_record(&rig, |record| record.status == ProviderStatus::Error).await;
    assert!(!failed.found);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a12_b31_settings_change_runs_a_new_check() {
    let rig = start_default("ready-a12-settings").await;
    let binary = fake_agent_path();
    let counter = rig.home.path.join("settings-runs.txt");
    let counter_text = counter.to_string_lossy().into_owned();
    let first = agent_settings(
        &binary,
        &["--models", "a=Alpha,b=Beta", "--run-counter", &counter_text],
    );
    save_agent(&rig, "cmd-a12-one", first).await;
    wait_ready(&rig).await;
    wait_counter(&counter, 1).await;
    let second = agent_settings(
        &binary,
        &["--models", "c=Gamma", "--run-counter", &counter_text],
    );
    save_agent(&rig, "cmd-a12-two", second).await;
    let record = wait_for_record(&rig, |record| {
        record.status == ProviderStatus::Ready && record.models.len() == 1
    })
    .await;
    assert_eq!(record.models[0].id, "c");
    wait_counter(&counter, 2).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a13_b36_restart_shows_saved_record_until_new_check_finishes() {
    let clock = AdvanceClock::new();
    let config = base_config(clock.clone());
    let mut rig = start_rig("ready-a13-restart", clock.clone(), config.clone()).await;
    wait_initial_record(&rig).await;
    let binary = fake_agent_path();
    let settings = agent_settings(
        &binary,
        &[
            "--models",
            "a=Alpha,b=Beta",
            "--slow-handshake-ms",
            SLOW_HANDSHAKE_MS,
        ],
    );
    save_agent(&rig, "cmd-a13-one", settings).await;
    let saved = wait_ready(&rig).await;
    let home = rig.home;
    rig.system.shutdown().await;
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("reopen store");
    clock.advance_seconds(10);
    let mut system = CommandSystem::start_with_follow_up(store, identity, follow_up(clock.clone()))
        .expect("restart system");
    let handle = system.start_ready_check(config);
    let restarted = ReadyRig {
        home,
        system,
        clock,
        handle,
    };
    let old = wait_for_record(&restarted, |record| record == &saved).await;
    assert_eq!(old.checked_at, saved.checked_at);
    let updated = wait_for_record(&restarted, |record| {
        record.status == ProviderStatus::Ready && record.checked_at != saved.checked_at
    })
    .await;
    assert!(updated.found);
    stop_rig(restarted).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a13_b37_record_change_reaches_live_events_and_fields() {
    let rig = start_default("ready-a13-live").await;
    let mut live = rig.system.handle().subscribe();
    let binary = fake_agent_path();
    let settings = agent_settings(&binary, &["--models", "a=Alpha,b=Beta"]);
    save_agent(&rig, "cmd-a13-live", settings).await;
    let record = wait_ready(&rig).await;
    let mut seen = false;
    for _ in 0..100 {
        match live.try_recv() {
            Ok(event) if event.event.event_type == PROVIDER_RECORD_SAVED_EVENT => {
                seen = true;
                break;
            }
            Ok(_) => {}
            Err(tokio::sync::broadcast::error::TryRecvError::Empty) => {
                tokio::time::sleep(POLL).await;
            }
            Err(error) => panic!("live event wait failed: {error:?}"),
        }
    }
    assert!(seen, "provider record update was not published");
    assert_eq!(record.status, ProviderStatus::Ready);
    assert!(record.found);
    assert!(record.version.is_some());
    assert_eq!(record.sign_in_status, SignInStatus::Unknown);
    assert_eq!(record.message, None);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a13_e8_missing_saved_record_starts_checking_and_runs_a_check() {
    let clock = AdvanceClock::new();
    let config = base_config(clock.clone());
    let home = common::TempHome::new("ready-a13-e8");
    drop(Store::open(state_home::database_path(&home.path)).expect("schema"));
    let binary = fake_agent_path();
    let settings = agent_settings(
        &binary,
        &["--models", "a=Alpha,b=Beta", "--slow-handshake-ms", "600"],
    );
    let connection =
        rusqlite::Connection::open(state_home::database_path(&home.path)).expect("raw database");
    let record_text = encode_local_agent_settings_record(&settings).expect("encode settings");
    connection
        .execute(
            UPSERT_SETTING_ROW,
            rusqlite::params![LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, record_text],
        )
        .expect("seed local agent settings");
    drop(connection);
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system = CommandSystem::start_with_follow_up(store, identity, follow_up(clock.clone()))
        .expect("system");
    let handle = system.start_ready_check(config);
    let rig = ReadyRig {
        home,
        system,
        clock,
        handle,
    };
    let checking = wait_for_record(&rig, |record| {
        record.status == ProviderStatus::Warning && !record.found && record.message.is_none()
    })
    .await;
    assert_eq!(checking.sign_in_status, SignInStatus::Unknown);
    let ready = wait_ready(&rig).await;
    assert_eq!(ready.models.len(), 2);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a3_b9_disabled_agent_runs_no_check_or_event() {
    let clock = AdvanceClock::new();
    let mut config = base_config(clock.clone());
    config.periodic_interval = Duration::from_millis(30);
    let rig = start_rig("ready-a3-off", clock.clone(), config).await;
    wait_initial_record(&rig).await;
    let binary = fake_agent_path();
    let counter = rig.home.path.join("a3-runs.txt");
    let counter_text = counter.to_string_lossy().into_owned();
    let mut settings = agent_settings(
        &binary,
        &["--models", "a=Alpha,b=Beta", "--run-counter", &counter_text],
    );
    save_agent(&rig, "on-a3-off", settings.clone()).await;
    wait_ready(&rig).await;
    wait_counter(&counter, 1).await;
    settings.enabled = false;
    save_agent(&rig, "off-a3-off", settings).await;
    let disabled = wait_for_record(&rig, |record| record.status == ProviderStatus::Disabled).await;
    assert!(!disabled.found);
    assert_eq!(disabled.message.as_deref(), Some(PROVIDER_DISABLED_MESSAGE));
    let events = stored_event_count(&rig).await;
    let checks = rig.handle.status().checks_run;
    rig.handle
        .request_check(None)
        .await
        .expect("check request while off");
    assert_eq!(stored_event_count(&rig).await, events);
    assert_eq!(rig.handle.status().checks_run, checks);
    let ticks = rig.handle.status().periodic_ticks;
    clock.advance_seconds(300);
    wait_status(&rig, |status| status.periodic_ticks >= ticks + 3).await;
    assert_eq!(stored_event_count(&rig).await, events);
    assert_eq!(rig.handle.status().checks_run, checks);
    assert_eq!(counter_lines(&counter), 1);
    let record = wait_for_record(&rig, |record| record.status == ProviderStatus::Disabled).await;
    assert_eq!(record, disabled);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a13_e10_ready_check_needs_no_network() {
    let rig = start_default("ready-a13-e10").await;
    let binary = fake_agent_path();
    let mut settings = agent_settings(&binary, &["--models", "a=Alpha,b=Beta"]);
    settings.environment = vec![
        LocalAgentEnvironmentVariable {
            name: "HTTP_PROXY".to_string(),
            value: "http://127.0.0.1:1".to_string(),
            sensitive: false,
            redacted: false,
        },
        LocalAgentEnvironmentVariable {
            name: "HTTPS_PROXY".to_string(),
            value: "http://127.0.0.1:1".to_string(),
            sensitive: true,
            redacted: false,
        },
    ];
    save_agent(&rig, "cmd-a13-e10", settings).await;
    let record = wait_ready(&rig).await;
    assert!(record.found);
    assert_eq!(record.message, None);
    let serialized = format!("{record:?}");
    assert!(!serialized.contains("127.0.0.1:1"));
    stop_rig(rig).await;
}

fn seed_bad_display_name(home: &common::TempHome) {
    drop(Store::open(state_home::database_path(&home.path)).expect("schema"));
    let connection =
        rusqlite::Connection::open(state_home::database_path(&home.path)).expect("raw db");
    connection
        .execute(
            UPSERT_SETTING_ROW,
            rusqlite::params![ENVIRONMENT_SETTING_KIND, DISPLAY_NAME_KEY, "rkm1 1 broken"],
        )
        .expect("seed bad display name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b7_rejected_settings_file_publishes_warning_provider_record() {
    let clock = AdvanceClock::new();
    let config = base_config(clock.clone());
    let home = common::TempHome::new("ready-b7-rejected");
    seed_bad_display_name(&home);
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system = CommandSystem::start_with_follow_up(store, identity, follow_up(clock.clone()))
        .expect("system");
    let state = system.handle().decision_state().await.expect("state");
    assert!(state.settings_file_rejected());
    let mut live = system.handle().subscribe();
    let handle = system.start_ready_check(config);
    let rig = ReadyRig {
        home,
        system,
        clock,
        handle,
    };
    let record = wait_for_record(&rig, |record| {
        record.status == ProviderStatus::Warning
            && !record.found
            && record.message.as_deref() == Some(PROVIDER_NOT_CONFIGURED_MESSAGE)
    })
    .await;
    assert_eq!(record.sign_in_status, SignInStatus::Unknown);
    assert_eq!(record.models.len(), 1);
    assert_eq!(record.models[0].id, "default");
    let mut seen = false;
    for _ in 0..200 {
        match live.try_recv() {
            Ok(event) if event.event.event_type == PROVIDER_RECORD_SAVED_EVENT => {
                seen = true;
                break;
            }
            Ok(_) => {}
            Err(tokio::sync::broadcast::error::TryRecvError::Empty) => {
                tokio::time::sleep(POLL).await;
            }
            Err(error) => panic!("live event wait failed: {error:?}"),
        }
    }
    assert!(seen, "provider record update was not published");
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a19_e8_unreadable_saved_provider_record_starts_checking_and_keeps_settings_file() {
    let clock = AdvanceClock::new();
    let config = base_config(clock.clone());
    let home = common::TempHome::new("ready-a19-unreadable");
    drop(Store::open(state_home::database_path(&home.path)).expect("schema"));
    let binary = fake_agent_path();
    let settings = agent_settings(
        &binary,
        &["--models", "a=Alpha,b=Beta", "--slow-handshake-ms", "600"],
    );
    let settings_text =
        encode_local_agent_settings_record(&settings).expect("encode local agent settings");
    {
        let connection =
            rusqlite::Connection::open(state_home::database_path(&home.path)).expect("raw db");
        connection
            .execute(
                UPSERT_SETTING_ROW,
                rusqlite::params![LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, settings_text],
            )
            .expect("seed local agent settings");
        connection
            .execute(
                UPSERT_SETTING_ROW,
                rusqlite::params![PROVIDER_RECORD_KIND, LOCAL_PROVIDER_ID, "rkm1 1 broken"],
            )
            .expect("seed unreadable provider record");
    }
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system = CommandSystem::start_with_follow_up(store, identity, follow_up(clock.clone()))
        .expect("system");
    let state = system.handle().decision_state().await.expect("state");
    assert!(!state.settings_file_rejected());
    let handle = system.start_ready_check(config);
    let rig = ReadyRig {
        home,
        system,
        clock,
        handle,
    };
    let checking = wait_for_record(&rig, |record| {
        record.status == ProviderStatus::Warning && !record.found && record.message.is_none()
    })
    .await;
    assert_eq!(checking.sign_in_status, SignInStatus::Unknown);
    let ready = wait_ready(&rig).await;
    assert_eq!(ready.models.len(), 2);
    stop_rig(rig).await;
}
