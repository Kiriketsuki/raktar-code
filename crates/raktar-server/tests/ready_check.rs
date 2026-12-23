mod common;
mod ready_check_support;

use std::fs;
use std::time::{Duration, Instant};

use raktar_core::{
    LOCAL_PROVIDER_ID, PROVIDER_CHECK_FAILED_MESSAGE, PROVIDER_DISABLED_MESSAGE,
    PROVIDER_TIMEOUT_MESSAGE,
};
use raktar_messages::{ProviderRecord, ProviderStatus, SignInStatus};
use ready_check_support::*;

const B47_DELETE_DELAY: Duration = Duration::from_secs(4);
const B47_CHECK_TIMEOUT: Duration = Duration::from_secs(3);
const B47_SESSION_DELETE_LIMIT: Duration = Duration::from_secs(6);
const SHORT_MODEL_UPDATE_WAIT: Duration = Duration::from_millis(25);
const MODEL_WAIT_LOAD_MARGIN: Duration = Duration::from_secs(3);
const SLOW_MODEL_UPDATE_DELAY: Duration = Duration::from_secs(5);
const SLOW_MODEL_UPDATE_CHECK_TIMEOUT: Duration = Duration::from_secs(8);
const SECOND_CHECK_START_GAP: Duration = Duration::from_millis(300);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a4_ready_check_uses_stdio_arguments_no_tool_server_and_no_capabilities() {
    let rig = start_default("ready-a4").await;
    let binary = fake_agent_path();
    let settings = agent_settings(
        &binary,
        &["--strict-ready-check", "--models", "a=Model A,b=Model B"],
    );
    save_agent(&rig, "cmd-a4", settings).await;
    let record = wait_ready(&rig).await;
    assert!(record.found);
    assert!(
        record
            .version
            .as_deref()
            .is_some_and(|value| !value.is_empty())
    );
    assert_eq!(record.sign_in_status, SignInStatus::Unknown);
    assert_eq!(record.message, None);
    assert!(!record.checked_at.is_empty());
    let pairs = model_pairs(&record);
    assert_eq!(
        entry(&pairs, "a"),
        &("a".to_string(), "Model A".to_string(), true)
    );
    assert_eq!(
        entry(&pairs, "b"),
        &("b".to_string(), "Model B".to_string(), false)
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a5_b15_slow_model_update_is_read_within_the_wait_limit() {
    let clock = AdvanceClock::new();
    let config = long_wait_config(clock.clone());
    let rig = start_rig("ready-a5-update", clock, config).await;
    wait_initial_record(&rig).await;
    let binary = fake_agent_path();
    let settings = agent_settings(
        &binary,
        &[
            "--update-models",
            "a=Alpha,b=Beta",
            "--model-update-delay-ms",
            "30",
        ],
    );
    save_agent(&rig, "cmd-a5-update", settings).await;
    let record = wait_ready(&rig).await;
    let pairs = model_pairs(&record);
    assert_eq!(pairs.len(), 2);
    assert!(entry(&pairs, "a").2);
    assert!(!entry(&pairs, "b").2);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a5_b15_model_update_wait_stops_at_its_limit() {
    let clock = AdvanceClock::new();
    let wait_limit = SHORT_MODEL_UPDATE_WAIT;
    let mut config = base_config(clock.clone());
    config.model_update_wait = wait_limit;
    config.check_timeout = SLOW_MODEL_UPDATE_CHECK_TIMEOUT;
    let rig = start_rig("ready-a5-wait", clock, config).await;
    wait_initial_record(&rig).await;
    let binary = fake_agent_path();
    let delay_text = SLOW_MODEL_UPDATE_DELAY.as_millis().to_string();
    let settings = agent_settings(
        &binary,
        &[
            "--update-models",
            "a=Alpha,b=Beta",
            "--model-update-delay-ms",
            &delay_text,
        ],
    );
    let started = Instant::now();
    save_agent(&rig, "cmd-a5-wait", settings).await;
    let record = wait_ready(&rig).await;
    let elapsed = started.elapsed();
    assert!(
        elapsed >= wait_limit,
        "model update wait ended before its limit: {elapsed:?}"
    );
    assert!(
        elapsed < wait_limit + MODEL_WAIT_LOAD_MARGIN,
        "model update wait went past its limit and margin: {elapsed:?}"
    );
    assert_eq!(record.models.len(), 1);
    assert_eq!(record.models[0].id, "default");
    assert!(record.models[0].default_flag);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a5_b16_e5_timeout_records_warning_and_message() {
    let clock = AdvanceClock::new();
    let mut config = base_config(clock.clone());
    config.check_timeout = Duration::from_millis(80);
    let rig = start_rig("ready-a5-timeout", clock, config).await;
    wait_initial_record(&rig).await;
    let binary = fake_agent_path();
    let settings = agent_settings(
        &binary,
        &["--models", "a=Alpha,b=Beta", "--slow-handshake-ms", "500"],
    );
    save_agent(&rig, "cmd-a5-timeout", settings).await;
    let record = wait_for_record(&rig, |record| {
        record.message.as_deref() == Some(PROVIDER_TIMEOUT_MESSAGE)
    })
    .await;
    assert_eq!(record.status, ProviderStatus::Warning);
    assert!(record.found);
    assert_eq!(record.sign_in_status, SignInStatus::Unknown);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a5_b17_session_delete_runs_when_the_agent_advertises_it() {
    let rig = start_default("ready-a5-delete").await;
    let binary = fake_agent_path();
    let marker = rig.home.path.join("delete-marker.txt");
    let marker_text = marker.to_string_lossy().into_owned();
    let settings = agent_settings(
        &binary,
        &[
            "--models",
            "a=Alpha,b=Beta",
            "--delete-session",
            "--delete-marker",
            &marker_text,
        ],
    );
    save_agent(&rig, "cmd-a5-delete", settings).await;
    wait_ready(&rig).await;
    let deadline = Instant::now() + WAIT;
    loop {
        if fs::read_to_string(&marker).ok().as_deref() == Some("deleted") {
            break;
        }
        assert!(Instant::now() < deadline, "test session was not deleted");
        tokio::time::sleep(POLL).await;
    }
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b47_delete_time_is_outside_the_check_timeout() {
    let clock = AdvanceClock::new();
    let mut config = base_config(clock.clone());
    config.check_timeout = B47_CHECK_TIMEOUT;
    config.session_delete_limit = B47_SESSION_DELETE_LIMIT;
    let rig = start_rig("ready-b47-delete", clock, config).await;
    wait_initial_record(&rig).await;
    let binary = fake_agent_path();
    let marker = rig.home.path.join("b47-delete-marker.txt");
    let marker_text = marker.to_string_lossy().into_owned();
    let delay_text = B47_DELETE_DELAY.as_millis().to_string();
    let settings = agent_settings(
        &binary,
        &[
            "--models",
            "a=Alpha,b=Beta",
            "--delete-session",
            "--delete-marker",
            &marker_text,
            "--delete-delay-ms",
            &delay_text,
        ],
    );
    save_agent(&rig, "cmd-b47-delete", settings).await;
    let record = wait_ready(&rig).await;
    assert_eq!(record.status, ProviderStatus::Ready);
    assert_eq!(
        fs::read_to_string(&marker).ok().as_deref(),
        Some("deleted"),
        "test session delete did not finish"
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a7_b20_b21_e4_sign_in_and_other_failure_records() {
    let rig = start_default("ready-a7").await;
    let binary = fake_agent_path();
    let listed = ["--models", "a=Alpha,b=Beta"];
    save_agent(&rig, "cmd-a7-ready", agent_settings(&binary, &listed)).await;
    wait_ready(&rig).await;
    let sign_in_args = ["--models", "a=Alpha,b=Beta", "--require-sign-in", "browser"];
    save_agent(
        &rig,
        "cmd-a7-sign-in",
        agent_settings(&binary, &sign_in_args),
    )
    .await;
    let sign_in = wait_for_record(&rig, |record| {
        record.sign_in_status == SignInStatus::Unauthenticated
    })
    .await;
    assert_eq!(sign_in.status, ProviderStatus::Warning);
    assert!(sign_in.found);
    assert_eq!(
        sign_in.message.as_deref(),
        Some("Sign-in is required with browser.")
    );
    let sign_in_pairs = model_pairs(&sign_in);
    assert_eq!(sign_in_pairs[0].0, "default");
    assert_eq!(sign_in_pairs.len(), 3);
    save_agent(&rig, "cmd-a7-ready-2", agent_settings(&binary, &listed)).await;
    wait_ready(&rig).await;
    let fail_args = ["--models", "a=Alpha,b=Beta", "--fail-session"];
    save_agent(&rig, "cmd-a7-fail", agent_settings(&binary, &fail_args)).await;
    let failed = wait_for_record(&rig, |record| {
        record.message.as_deref() == Some(PROVIDER_CHECK_FAILED_MESSAGE)
    })
    .await;
    assert_eq!(failed.status, ProviderStatus::Warning);
    assert!(failed.found);
    assert_eq!(failed.sign_in_status, SignInStatus::Unknown);
    let failed_pairs = model_pairs(&failed);
    assert!(entry(&failed_pairs, "a").2);
    assert!(!entry(&failed_pairs, "b").2);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a11_b30_failed_check_keeps_the_accepted_model_list() {
    let rig = start_default("ready-a11-kept").await;
    let binary = fake_agent_path();
    let listed = ["--models", "a=Alpha,b=Beta"];
    save_agent(&rig, "cmd-a11-ready", agent_settings(&binary, &listed)).await;
    let ready = wait_ready(&rig).await;
    assert_eq!(ready.models.len(), 2);
    let fail_args = ["--models", "a=Alpha,b=Beta", "--fail-session"];
    save_agent(&rig, "cmd-a11-fail", agent_settings(&binary, &fail_args)).await;
    let failed = wait_for_record(&rig, |record| {
        record.message.as_deref() == Some(PROVIDER_CHECK_FAILED_MESSAGE)
    })
    .await;
    assert_eq!(failed.models, ready.models);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a11_b33_b34_cache_is_reused_until_expiry_and_check_request_bypasses_it() {
    let clock = AdvanceClock::new();
    let mut config = base_config(clock.clone());
    config.periodic_interval = Duration::from_millis(20);
    let rig = start_rig("ready-a11-cache", clock.clone(), config).await;
    wait_initial_record(&rig).await;
    let binary = fake_agent_path();
    let counter = rig.home.path.join("runs.txt");
    let counter_text = counter.to_string_lossy().into_owned();
    let settings = agent_settings(
        &binary,
        &["--models", "a=Alpha,b=Beta", "--run-counter", &counter_text],
    );
    save_agent(&rig, "cmd-a11-cache", settings).await;
    wait_ready(&rig).await;
    wait_counter(&counter, 1).await;
    wait_status(&rig, |status| status.cache_lifetime_ms == 900_000).await;
    wait_status(&rig, |status| status.periodic_ticks >= 3).await;
    assert_eq!(counter_lines(&counter), 1);
    clock.advance_seconds(901);
    wait_counter(&counter, 2).await;
    rig.handle.request_check(None).await.expect("check request");
    wait_counter(&counter, 3).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b31_display_name_only_change_runs_ready_check() {
    let rig = start_default("ready-b31-name").await;
    let binary = fake_agent_path();
    let counter = rig.home.path.join("runs.txt");
    let counter_text = counter.to_string_lossy().into_owned();
    let mut settings = agent_settings(
        &binary,
        &["--models", "a=Alpha,b=Beta", "--run-counter", &counter_text],
    );
    settings.display_name = Some("First Agent".to_string());
    save_agent(&rig, "cmd-b31-name-1", settings.clone()).await;
    wait_ready(&rig).await;
    wait_counter(&counter, 1).await;
    let mut renamed = settings;
    renamed.display_name = Some("Second Agent".to_string());
    save_agent(&rig, "cmd-b31-name-2", renamed).await;
    wait_counter(&counter, 2).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a18_b15_b45_one_model_update_does_not_end_the_wait() {
    let clock = AdvanceClock::new();
    let mut config = base_config(clock.clone());
    let wait_limit = Duration::from_millis(400);
    config.model_update_wait = wait_limit;
    let rig = start_rig("ready-a18-one-model", clock, config).await;
    wait_initial_record(&rig).await;
    let binary = fake_agent_path();
    // Send the update before the reply so a slow runner cannot miss it.
    let settings = agent_settings(
        &binary,
        &["--update-models", "c=Gamma", "--early-model-update"],
    );
    let started = Instant::now();
    save_agent(&rig, "cmd-a18-one-model", settings).await;
    let record = wait_ready(&rig).await;
    assert!(
        started.elapsed() >= wait_limit.saturating_sub(Duration::from_millis(50)),
        "one model update ended the wait early"
    );
    let pairs = model_pairs(&record);
    assert_eq!(pairs.len(), 1);
    assert_eq!(
        entry(&pairs, "c"),
        &("c".to_string(), "Gamma".to_string(), true)
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a18_b45_duplicate_model_ids_end_wait_early_and_record_has_one_model() {
    let clock = AdvanceClock::new();
    let config = long_wait_config(clock.clone());
    let rig = start_rig("ready-a18-dup", clock, config).await;
    wait_initial_record(&rig).await;
    let binary = fake_agent_path();
    let settings = agent_settings(&binary, &["--update-models", "a=Alpha,a=Beta"]);
    save_agent(&rig, "cmd-a18-dup", settings).await;
    let record = wait_ready(&rig).await;
    let pairs = model_pairs(&record);
    assert_eq!(pairs.len(), 1);
    assert_eq!(
        entry(&pairs, "a"),
        &("a".to_string(), "Alpha".to_string(), true)
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a18_b15_two_models_on_open_does_not_wait() {
    let clock = AdvanceClock::new();
    let config = long_wait_config(clock.clone());
    let rig = start_rig("ready-a18-open-two", clock, config).await;
    wait_initial_record(&rig).await;
    let binary = fake_agent_path();
    let settings = agent_settings(&binary, &["--models", "a=Alpha,b=Beta"]);
    save_agent(&rig, "cmd-a18-open-two", settings).await;
    let record = wait_ready(&rig).await;
    assert_eq!(record.models.len(), 2);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a18_b47_e5_timeout_during_wait_fails_with_timeout_record() {
    let clock = AdvanceClock::new();
    let mut config = base_config(clock.clone());
    config.check_timeout = Duration::from_millis(250);
    config.model_update_wait = Duration::from_millis(500);
    let rig = start_rig("ready-a18-b47", clock, config).await;
    wait_initial_record(&rig).await;
    let binary = fake_agent_path();
    let settings = agent_settings(&binary, &[]);
    save_agent(&rig, "cmd-a18-b47", settings).await;
    let record = wait_for_record(&rig, |record| {
        record.message.as_deref() == Some(PROVIDER_TIMEOUT_MESSAGE)
    })
    .await;
    assert_eq!(record.status, ProviderStatus::Warning);
    assert!(record.found);
    assert_eq!(record.sign_in_status, SignInStatus::Unknown);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a20_b46_b48_update_with_other_session_id_counts_before_and_after_reply() {
    let rig = start_default("ready-a20-early").await;
    let binary = fake_agent_path();
    let args = [
        "--models",
        "a=Alpha",
        "--update-session-id",
        "other-session",
        "--update-models",
        "b=Beta,c=Gamma",
    ];
    let mut early_args = args.to_vec();
    early_args.push("--early-model-update");
    save_agent(&rig, "cmd-a20-early", agent_settings(&binary, &early_args)).await;
    let record = wait_ready(&rig).await;
    assert_a20_update_models(&record);
    stop_rig(rig).await;

    let clock = AdvanceClock::new();
    let config = long_wait_config(clock.clone());
    let late = start_rig("ready-a20-late", clock, config).await;
    wait_initial_record(&late).await;
    save_agent(&late, "cmd-a20-late", agent_settings(&binary, &args)).await;
    let record = wait_ready(&late).await;
    assert_a20_update_models(&record);
    stop_rig(late).await;
}

fn assert_a20_update_models(record: &ProviderRecord) {
    let pairs = model_pairs(record);
    assert_eq!(pairs.len(), 2);
    assert_eq!(
        entry(&pairs, "b"),
        &("b".to_string(), "Beta".to_string(), true)
    );
    assert_eq!(
        entry(&pairs, "c"),
        &("c".to_string(), "Gamma".to_string(), false)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a24_b34_three_requests_without_provider_id_share_one_check() {
    let rig = start_default("ready-a24-shared").await;
    let binary = fake_agent_path();
    let counter = rig.home.path.join("a24-shared-runs.txt");
    let counter_text = counter.to_string_lossy().into_owned();
    let settings = agent_settings(
        &binary,
        &[
            "--models",
            "a=Alpha,b=Beta",
            "--slow-handshake-ms",
            SLOW_HANDSHAKE_MS,
            "--run-counter",
            &counter_text,
        ],
    );
    save_agent(&rig, "cmd-a24-shared", settings).await;
    wait_ready(&rig).await;
    wait_counter(&counter, 1).await;
    let checks_before = rig.handle.status().checks_run;
    let (first, second, third) = tokio::join!(
        rig.handle.request_check(None),
        rig.handle.request_check(None),
        rig.handle.request_check(None),
    );
    first.expect("first check request");
    second.expect("second check request");
    third.expect("third check request");
    let checks_after = rig.handle.status().checks_run;
    assert_eq!(
        checks_after,
        checks_before + 1,
        "three check requests must run one check"
    );
    assert_eq!(
        counter_lines(&counter),
        2,
        "three check requests must start one agent process"
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a24_b34_local_agent_id_request_starts_after_running_check() {
    let rig = start_default("ready-a24-local").await;
    let binary = fake_agent_path();
    let counter = rig.home.path.join("a24-local-runs.txt");
    let counter_text = counter.to_string_lossy().into_owned();
    let settings = agent_settings(
        &binary,
        &[
            "--models",
            "a=Alpha,b=Beta",
            "--slow-handshake-ms",
            SLOW_HANDSHAKE_MS,
            "--run-counter",
            &counter_text,
        ],
    );
    save_agent(&rig, "cmd-a24-local", settings).await;
    wait_ready(&rig).await;
    wait_counter(&counter, 1).await;
    let first_handle = rig.handle.clone();
    let first = tokio::spawn(async move { first_handle.request_check(None).await });
    wait_counter(&counter, 2).await;
    let first_start_seen = Instant::now();
    let second_handle = rig.handle.clone();
    let second =
        tokio::spawn(async move { second_handle.request_check(Some(LOCAL_PROVIDER_ID)).await });
    wait_counter(&counter, 3).await;
    let second_start_seen = Instant::now();
    assert!(
        second_start_seen.duration_since(first_start_seen) >= SECOND_CHECK_START_GAP,
        "second check started before the first check ended"
    );
    first
        .await
        .expect("first task")
        .expect("first check request");
    second
        .await
        .expect("second task")
        .expect("second check request");
    assert_eq!(
        counter_lines(&counter),
        3,
        "second check must start one agent process"
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a24_b34_request_after_check_ended_starts_new_check() {
    let rig = start_default("ready-a24-after").await;
    let binary = fake_agent_path();
    let counter = rig.home.path.join("a24-after-runs.txt");
    let counter_text = counter.to_string_lossy().into_owned();
    let settings = agent_settings(
        &binary,
        &["--models", "a=Alpha,b=Beta", "--run-counter", &counter_text],
    );
    save_agent(&rig, "cmd-a24-after", settings).await;
    wait_ready(&rig).await;
    wait_counter(&counter, 1).await;
    let checks_before = rig.handle.status().checks_run;
    rig.handle
        .request_check(None)
        .await
        .expect("first check request");
    wait_counter(&counter, 2).await;
    rig.handle
        .request_check(None)
        .await
        .expect("second check request");
    wait_counter(&counter, 3).await;
    assert_eq!(
        rig.handle.status().checks_run,
        checks_before + 2,
        "each request after the check ended must run a new check"
    );
    assert_eq!(
        counter_lines(&counter),
        3,
        "each request after the check ended must start an agent process"
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a22_b9_turn_off_during_check_cancels_result_and_keeps_time() {
    let clock = AdvanceClock::new();
    let mut config = base_config(clock.clone());
    config.check_timeout = Duration::from_secs(60);
    config.model_update_wait = Duration::from_secs(60);
    config.periodic_interval = Duration::from_millis(30);
    let rig = start_rig("ready-a22-off", clock.clone(), config).await;
    wait_initial_record(&rig).await;
    let (pid, mut settings) = start_slow_agent_check(&rig, "a22-off").await;
    settings.enabled = false;
    save_agent(&rig, "off-a22", settings).await;
    let disabled = wait_for_record(&rig, |record| record.status == ProviderStatus::Disabled).await;
    assert!(!disabled.found);
    assert_eq!(disabled.message.as_deref(), Some(PROVIDER_DISABLED_MESSAGE));
    let stable_checked_at = disabled.checked_at.clone();
    wait_process_ended(pid).await;
    let events = stored_event_count(&rig).await;
    let ticks = rig.handle.status().periodic_ticks;
    clock.advance_seconds(300);
    wait_status(&rig, |status| status.periodic_ticks >= ticks + 3).await;
    let records = current_records(&rig).await;
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].provider_id, LOCAL_PROVIDER_ID);
    assert_eq!(records[0].record.status, ProviderStatus::Disabled);
    assert_eq!(records[0].record.checked_at, stable_checked_at);
    assert_eq!(stored_event_count(&rig).await, events);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a22_b9_enable_after_off_runs_new_check() {
    let clock = AdvanceClock::new();
    let mut config = base_config(clock.clone());
    config.check_timeout = Duration::from_secs(60);
    config.model_update_wait = Duration::from_secs(60);
    let rig = start_rig("ready-a22-back-on", clock, config).await;
    wait_initial_record(&rig).await;
    let (pid, mut settings) = start_slow_agent_check(&rig, "a22-back-on").await;
    settings.enabled = false;
    save_agent(&rig, "off-a22-back-on", settings.clone()).await;
    wait_for_record(&rig, |record| record.status == ProviderStatus::Disabled).await;
    wait_process_ended(pid).await;
    settings.enabled = true;
    settings.arguments = vec!["--models".to_string(), "c=Gamma,d=Delta".to_string()];
    save_agent(&rig, "on-a22-back-on", settings).await;
    let ready = wait_ready(&rig).await;
    let pairs = model_pairs(&ready);
    assert_eq!(pairs.len(), 2);
    assert_eq!(
        entry(&pairs, "c"),
        &("c".to_string(), "Gamma".to_string(), true)
    );
    assert_eq!(
        entry(&pairs, "d"),
        &("d".to_string(), "Delta".to_string(), false)
    );
    stop_rig(rig).await;
}
