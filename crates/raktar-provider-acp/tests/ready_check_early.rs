mod support;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use agent_client_protocol::v1::schema::{ConfigOptionUpdate, SessionConfigOption, SessionUpdate};
use raktar_provider_acp::{AcpOptions, ModelList};

use support::scripted::{
    ScriptOptions, flat_model_options, mode_config_option, run_scripted_scenario,
};

const OTHER_SESSION: &str = "other-session";
const UPDATE_DELAY: Duration = Duration::from_millis(120);
const WAIT_LIMIT: Duration = Duration::from_secs(2);

fn flat(current: &str, models: &[(&str, &str)]) -> Vec<SessionConfigOption> {
    flat_model_options(current, models).expect("flat model options")
}

fn config_update(options: Vec<SessionConfigOption>) -> SessionUpdate {
    SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(options))
}

fn ids(models: &ModelList) -> Vec<&str> {
    models
        .models
        .iter()
        .map(|model| model.id.as_str())
        .collect()
}

struct ReadyOutcome {
    thread_models: ModelList,
    ready_models: ModelList,
    elapsed: Duration,
}

fn run_ready_script(script: ScriptOptions) -> ReadyOutcome {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let (outcome, _log) =
        run_scripted_scenario(script, AcpOptions::default(), async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let session = connection
                .open_session(&folder)
                .await
                .expect("open session");
            let started = Instant::now();
            let ready_models = connection.wait_for_model_update(WAIT_LIMIT).await;
            let elapsed = started.elapsed();
            connection.close().expect("close");
            ReadyOutcome {
                thread_models: session.models,
                ready_models,
                elapsed,
            }
        });
    outcome
}

#[test]
// Spec 06 B46, B48, A20. An early update with another session id counts for the ready check.
fn a20_b46_b48_early_update_with_other_session_id_counts_for_ready() {
    let script = ScriptOptions {
        config_options: Some(flat("a", &[("a", "Alpha")])),
        pre_new_session_events: vec![(
            OTHER_SESSION.to_owned(),
            config_update(flat("b", &[("a", "Alpha"), ("b", "Beta")])),
        )],
        ..ScriptOptions::default()
    };
    let outcome = run_ready_script(script);
    assert_eq!(ids(&outcome.thread_models), ["a"]);
    assert_eq!(ids(&outcome.ready_models), ["a", "b"]);
    assert_eq!(outcome.ready_models.current.as_deref(), Some("b"));
    assert!(outcome.elapsed < Duration::from_millis(500));
}

#[test]
// Spec 06 B48, A20. An update with another session id after the reply ends the wait.
fn a20_b48_update_with_other_session_id_after_reply_ends_wait() {
    let script = ScriptOptions {
        config_options: Some(flat("a", &[("a", "Alpha")])),
        post_new_session_events: vec![(
            UPDATE_DELAY,
            OTHER_SESSION.to_owned(),
            config_update(flat("b", &[("a", "Alpha"), ("b", "Beta")])),
        )],
        ..ScriptOptions::default()
    };
    let outcome = run_ready_script(script);
    assert_eq!(ids(&outcome.thread_models), ["a"]);
    assert_eq!(ids(&outcome.ready_models), ["a", "b"]);
    assert_eq!(outcome.ready_models.current.as_deref(), Some("b"));
    assert!(
        outcome.elapsed < Duration::from_secs(1),
        "ready wait did not end at the update: {:?}",
        outcome.elapsed
    );
}

#[test]
// Spec 06 B46, B48. The ready view wins when a reply holds two models and an early other id update holds three.
fn b46_b48_ready_reply_two_models_and_early_other_update_three_models() {
    let script = ScriptOptions {
        config_options: Some(flat("reply-a", &[("reply-a", "A"), ("reply-b", "B")])),
        pre_new_session_events: vec![(
            OTHER_SESSION.to_owned(),
            config_update(flat(
                "x",
                &[("x", "X"), ("y", "Y"), ("z", "Z")],
            )),
        )],
        ..ScriptOptions::default()
    };
    let outcome = run_ready_script(script);
    assert_eq!(ids(&outcome.thread_models), ["reply-a", "reply-b"]);
    assert_eq!(ids(&outcome.ready_models), ["x", "y", "z"]);
    assert_eq!(outcome.ready_models.current.as_deref(), Some("x"));
    assert!(
        outcome.elapsed < Duration::from_millis(500),
        "ready wait did not return at once: {:?}",
        outcome.elapsed
    );
}

#[test]
// Spec 06 B46. An early update without a model option replaces the reply model option.
fn b46_early_update_without_model_option_replaces_reply() {
    let update = vec![mode_config_option("code", &[("code", "Code")])];
    let script = ScriptOptions {
        config_options: Some(flat("a", &[("a", "Alpha")])),
        pre_new_session_events: vec![(OTHER_SESSION.to_owned(), config_update(update))],
        ..ScriptOptions::default()
    };
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let limit = Duration::from_millis(150);
    let ((models, elapsed), _log) =
        run_scripted_scenario(script, AcpOptions::default(), async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection
                .open_session(&folder)
                .await
                .expect("open session");
            let started = Instant::now();
            let models = connection.wait_for_model_update(limit).await;
            let elapsed = started.elapsed();
            connection.close().expect("close");
            (models, elapsed)
        });
    assert!(models.models.is_empty());
    assert!(elapsed >= limit.saturating_sub(Duration::from_millis(30)));
}

#[test]
// Spec 06 B46. With no early update the ready check uses the reply model option.
fn b46_no_update_uses_reply_model_option() {
    let script = ScriptOptions {
        config_options: Some(flat("b", &[("a", "Alpha"), ("b", "Beta")])),
        ..ScriptOptions::default()
    };
    let outcome = run_ready_script(script);
    assert_eq!(ids(&outcome.ready_models), ["a", "b"]);
    assert_eq!(outcome.ready_models.current.as_deref(), Some("b"));
    assert!(outcome.elapsed < Duration::from_millis(500));
}

#[test]
// Spec 06 B45, B46. A one model update after the reply does not end the wait early.
fn b46_one_model_update_after_reply_keeps_wait() {
    let script = ScriptOptions {
        config_options: Some(flat("a", &[("a", "Alpha")])),
        post_new_session_events: vec![(
            UPDATE_DELAY,
            OTHER_SESSION.to_owned(),
            config_update(flat("c", &[("c", "Gamma")])),
        )],
        ..ScriptOptions::default()
    };
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let limit = Duration::from_millis(220);
    let ((models, elapsed), _log) =
        run_scripted_scenario(script, AcpOptions::default(), async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection
                .open_session(&folder)
                .await
                .expect("open session");
            let started = Instant::now();
            let models = connection.wait_for_model_update(limit).await;
            let elapsed = started.elapsed();
            connection.close().expect("close");
            (models, elapsed)
        });
    assert_eq!(ids(&models), ["c"]);
    assert!(elapsed >= limit.saturating_sub(Duration::from_millis(30)));
}
