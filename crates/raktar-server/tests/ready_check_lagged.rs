mod common;
mod ready_check_support;

use std::path::Path;

use raktar_core::PROVIDER_DISABLED_MESSAGE;
use raktar_messages::{
    Event, LocalAgentEnvironmentVariable, LocalAgentSettings, ProviderStatus, Value,
};
use raktar_server::command_task::{LIVE_SUBSCRIBER_CAPACITY, LiveEvent};
use raktar_server::test_gates::arm_ready_live_pause;
use ready_check_support::{
    ReadyRig, WAIT, agent_settings, counter_lines, fake_agent_path, save_agent, start_default,
    stop_rig, wait_counter, wait_for_record, wait_ready,
};

const OVERFLOW_MARGIN: usize = 16;
const LAG_OVERFLOW_EVENTS: usize = LIVE_SUBSCRIBER_CAPACITY + OVERFLOW_MARGIN;
const WAKE_EVENT_INDEX: usize = 0;
const WAKE_EVENT_COUNT: usize = 1;
const OVERFLOW_START_INDEX: usize = WAKE_EVENT_INDEX + WAKE_EVENT_COUNT;
const FILLER_STREAM: &str = "environment:ready-lag";
const FILLER_EVENT_TYPE: &str = "setting.display_name_set";
const FILLER_OCCURRED_AT: &str = "2027-01-01T00:00:00Z";
const FILLER_FIELD: &str = "display_name";
const MODEL_ARGS: &str = "a=Alpha,b=Beta";
const EXPECTED_MODEL_COUNT: usize = 2;
const EXPECTED_CHECKS: usize = 1;
const SECOND_CHECKS: usize = 2;
const ZERO_CHECKS: usize = 0;
const ON_COUNTER_FILE: &str = "lag-switch-on-runs.txt";
const OFF_COUNTER_FILE: &str = "lag-switch-off-runs.txt";
const SECRET_COUNTER_FILE: &str = "lag-secret-only-runs.txt";
const CMD_INIT_OFF: &str = "cmd-lag-init-off";
const CMD_LAG_ON: &str = "cmd-lag-switch-on";
const CMD_INIT_ON: &str = "cmd-lag-init-on";
const CMD_LAG_OFF: &str = "cmd-lag-switch-off";
const CMD_INIT_SECRET: &str = "cmd-lag-init-secret";
const CMD_LAG_SECRET: &str = "cmd-lag-secret-only";
const SECRET_VAR_NAME: &str = "API_SECRET";
const FIRST_SECRET_VALUE: &str = "first-secret-value";
const SECOND_SECRET_VALUE: &str = "second-secret-value";

fn build_agent_settings(executable: &Path, counter: &Path, enabled: bool) -> LocalAgentSettings {
    let counter_text = counter.to_string_lossy().into_owned();
    let mut settings = agent_settings(
        executable,
        &["--models", MODEL_ARGS, "--run-counter", &counter_text],
    );
    settings.enabled = enabled;
    settings
}

fn build_secret_agent_settings(
    executable: &Path,
    counter: &Path,
    secret_value: &str,
) -> LocalAgentSettings {
    let mut settings = build_agent_settings(executable, counter, true);
    settings.environment = vec![LocalAgentEnvironmentVariable {
        name: SECRET_VAR_NAME.to_string(),
        value: secret_value.to_string(),
        sensitive: true,
        redacted: false,
    }];
    settings
}

fn filler_live_event(index: usize) -> LiveEvent {
    let number = u64::try_from(index + 1).expect("event number fits");
    let sequence = i64::try_from(number).expect("event sequence fits");
    LiveEvent {
        sequence,
        event: Event {
            event_sequence: number,
            event_id: format!("ready-lag-event-{index}"),
            command_id: None,
            stream: FILLER_STREAM.to_string(),
            stream_position: number,
            event_type: FILLER_EVENT_TYPE.to_string(),
            occurred_at: FILLER_OCCURRED_AT.to_string(),
            run_id: None,
            turn_step_id: None,
            payload: Value::Record(vec![(
                FILLER_FIELD.to_string(),
                Value::Text(format!("Filler {index}")),
            )]),
        },
    }
}

fn emit_filler_events(rig: &ReadyRig, start_index: usize, count: usize) {
    let handle = rig.system.handle();
    for offset in 0..count {
        let event = filler_live_event(start_index + offset);
        assert!(handle.broadcast_live_for_test(event));
    }
}

async fn pause_and_lag_save(rig: &ReadyRig, command_id: &str, settings: LocalAgentSettings) {
    assert_eq!(
        rig.system.store_handle().state_home(),
        rig.home.path.as_path()
    );
    let key = rig.home.path.to_string_lossy().into_owned();
    let mut pause = arm_ready_live_pause(&key).await;
    // Wake the ready loop so it reaches the pause point deterministically.
    emit_filler_events(rig, WAKE_EVENT_INDEX, WAKE_EVENT_COUNT);
    assert!(
        tokio::time::timeout(WAIT, pause.wait_entered())
            .await
            .expect("ready loop pause timed out")
    );
    save_agent(rig, command_id, settings).await;
    // Overfill the broadcast buffer so the settings save event is dropped.
    emit_filler_events(rig, OVERFLOW_START_INDEX, LAG_OVERFLOW_EVENTS);
    pause.release();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ready_check_lagged_switch_to_on_runs_check() {
    let rig = start_default("ready-lagged-switch-on").await;
    let binary = fake_agent_path();
    let counter = rig.home.path.join(ON_COUNTER_FILE);
    let off_settings = build_agent_settings(&binary, &counter, false);
    save_agent(&rig, CMD_INIT_OFF, off_settings).await;
    wait_for_record(&rig, |record| record.status == ProviderStatus::Disabled).await;
    assert_eq!(counter_lines(&counter), ZERO_CHECKS);

    let on_settings = build_agent_settings(&binary, &counter, true);
    pause_and_lag_save(&rig, CMD_LAG_ON, on_settings).await;

    let record = wait_ready(&rig).await;
    wait_counter(&counter, EXPECTED_CHECKS).await;
    assert_eq!(record.models.len(), EXPECTED_MODEL_COUNT);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ready_check_lagged_switch_to_off_commits_disabled() {
    let rig = start_default("ready-lagged-switch-off").await;
    let binary = fake_agent_path();
    let counter = rig.home.path.join(OFF_COUNTER_FILE);
    let on_settings = build_agent_settings(&binary, &counter, true);
    save_agent(&rig, CMD_INIT_ON, on_settings).await;
    wait_ready(&rig).await;
    wait_counter(&counter, EXPECTED_CHECKS).await;

    let off_settings = build_agent_settings(&binary, &counter, false);
    pause_and_lag_save(&rig, CMD_LAG_OFF, off_settings).await;

    let disabled = wait_for_record(&rig, |record| record.status == ProviderStatus::Disabled).await;
    assert!(!disabled.found);
    assert_eq!(disabled.message.as_deref(), Some(PROVIDER_DISABLED_MESSAGE));
    assert_eq!(counter_lines(&counter), EXPECTED_CHECKS);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ready_check_lagged_sensitive_value_only_change_runs_check() {
    let rig = start_default("ready-lagged-secret-only").await;
    let binary = fake_agent_path();
    let counter = rig.home.path.join(SECRET_COUNTER_FILE);
    let first = build_secret_agent_settings(&binary, &counter, FIRST_SECRET_VALUE);
    save_agent(&rig, CMD_INIT_SECRET, first).await;
    wait_ready(&rig).await;
    wait_counter(&counter, EXPECTED_CHECKS).await;

    let second = build_secret_agent_settings(&binary, &counter, SECOND_SECRET_VALUE);
    pause_and_lag_save(&rig, CMD_LAG_SECRET, second).await;

    wait_counter(&counter, SECOND_CHECKS).await;
    let record = wait_ready(&rig).await;
    assert_eq!(record.models.len(), EXPECTED_MODEL_COUNT);
    stop_rig(rig).await;
}
