mod support;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use agent_client_protocol::v1::schema::{
    ConfigOptionUpdate, ContentBlock, ContentChunk, SessionConfigOption,
    SessionConfigOptionCategory, SessionConfigSelectOptions, SessionUpdate, TextContent,
};
use raktar_provider_acp::{AcpOptions, ModelList, SessionStart};

use support::scripted::{
    ScriptOptions, flat_model_options, mode_config_option, run_scripted_scenario,
};

fn scripted_folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn flat(current: &str, models: &[(&str, &str)]) -> Vec<SessionConfigOption> {
    flat_model_options(current, models).expect("flat model options")
}

fn empty_model_options() -> Vec<SessionConfigOption> {
    vec![
        SessionConfigOption::select(
            "model",
            "Model",
            "a",
            SessionConfigSelectOptions::Ungrouped(Vec::new()),
        )
        .category(SessionConfigOptionCategory::Model),
    ]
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

fn run_wait_scenario(
    session_config: Option<Vec<SessionConfigOption>>,
    pre_updates: Vec<SessionUpdate>,
    post_updates: Vec<(Duration, SessionUpdate)>,
    limit: Duration,
) -> (SessionStart, ModelList, Duration) {
    let folder = scripted_folder();
    let script = ScriptOptions {
        config_options: session_config,
        pre_new_session_updates: pre_updates,
        post_new_session_updates: post_updates,
        ..ScriptOptions::default()
    };
    let (result, _log) = run_scripted_scenario(script, AcpOptions::default(), {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let start = connection
                .open_session(&folder)
                .await
                .expect("open session");
            let started = Instant::now();
            let models = connection.wait_for_model_update(limit).await;
            let elapsed = started.elapsed();
            connection.close().expect("close");
            (start, models, elapsed)
        }
    });
    result
}

#[test]
// Spec 06 B15, B45, A18. An update with two models ends the wait early.
fn a18_b15_b45_update_with_two_models_ends_wait_early() {
    let initial = flat("a", &[("a", "Alpha")]);
    let updated = flat("b", &[("a", "Alpha"), ("b", "Beta")]);
    let (start, models, elapsed) = run_wait_scenario(
        Some(initial),
        Vec::new(),
        vec![(Duration::from_millis(30), config_update(updated))],
        Duration::from_secs(2),
    );
    assert_eq!(ids(&start.models), vec!["a"]);
    assert_eq!(ids(&models), vec!["a", "b"]);
    assert_eq!(models.current.as_deref(), Some("b"));
    assert!(
        elapsed < Duration::from_millis(1000),
        "wait did not end at the update: {elapsed:?}"
    );
}

#[test]
// Spec 06 B45, B46, A18. An update before the session/new reply replaces the reply options.
fn a18_b46_update_before_session_new_reply_counts() {
    let reply = flat("a", &[("a", "Alpha")]);
    let early = flat("b", &[("a", "Alpha"), ("b", "Beta")]);
    let (start, models, elapsed) = run_wait_scenario(
        Some(reply),
        vec![config_update(early)],
        Vec::new(),
        Duration::from_secs(2),
    );
    assert_eq!(ids(&start.models), vec!["a", "b"]);
    assert_eq!(start.models.current.as_deref(), Some("b"));
    assert_eq!(ids(&models), vec!["a", "b"]);
    assert!(
        elapsed < Duration::from_millis(500),
        "ready check waited after a two model update: {elapsed:?}"
    );
}

#[test]
// Spec 06 B15, B45, A18. An update with one other model does not end the wait.
fn a18_b45_update_with_one_other_model_does_not_end_wait() {
    let initial = flat("a", &[("a", "Alpha")]);
    let other = flat("c", &[("c", "Gamma")]);
    let limit = Duration::from_millis(150);
    let (_, models, elapsed) = run_wait_scenario(
        Some(initial),
        Vec::new(),
        vec![(Duration::from_millis(30), config_update(other))],
        limit,
    );
    assert_eq!(ids(&models), vec!["c"]);
    assert_eq!(models.current.as_deref(), Some("c"));
    assert!(
        elapsed >= Duration::from_millis(120),
        "one model update ended the wait: {elapsed:?}"
    );
}

#[test]
// Spec 06 B45, A18. An update with a model option of zero models does not end the wait.
fn a18_b45_update_with_zero_models_does_not_end_wait() {
    let initial = flat("a", &[("a", "Alpha")]);
    let limit = Duration::from_millis(150);
    let (_, models, elapsed) = run_wait_scenario(
        Some(initial),
        Vec::new(),
        vec![(
            Duration::from_millis(30),
            config_update(empty_model_options()),
        )],
        limit,
    );
    assert!(models.models.is_empty());
    assert!(
        elapsed >= Duration::from_millis(120),
        "zero model update ended the wait: {elapsed:?}"
    );
}

#[test]
// Spec 06 B45, B46, A18. An update without a model option clears the model option.
fn a18_b45_update_without_model_option_does_not_end_wait() {
    let initial = flat("a", &[("a", "Alpha")]);
    let mode = vec![mode_config_option("code", &[("code", "Code")])];
    let limit = Duration::from_millis(150);
    let (_, models, elapsed) = run_wait_scenario(
        Some(initial),
        Vec::new(),
        vec![(Duration::from_millis(30), config_update(mode))],
        limit,
    );
    assert!(models.models.is_empty());
    assert!(models.current.is_none());
    assert!(
        elapsed >= Duration::from_millis(120),
        "update without a model option ended the wait: {elapsed:?}"
    );
}

#[test]
// Spec 06 B45, A18. An update of another kind does not end the wait.
fn a18_b45_update_of_another_kind_does_not_end_wait() {
    let initial = flat("a", &[("a", "Alpha")]);
    let noise = SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(
        TextContent::new("noise"),
    )));
    let limit = Duration::from_millis(150);
    let (_, models, elapsed) = run_wait_scenario(
        Some(initial),
        Vec::new(),
        vec![(Duration::from_millis(30), noise)],
        limit,
    );
    assert_eq!(ids(&models), vec!["a"]);
    assert!(
        elapsed >= Duration::from_millis(120),
        "another update kind ended the wait: {elapsed:?}"
    );
}

#[test]
// Spec 06 B45, B46, A18. The wait ends at the first update with more than one model.
fn a18_b45_one_then_three_models_ends_at_second_update() {
    let initial = flat("a", &[("a", "Alpha")]);
    let one = flat("c", &[("c", "Gamma")]);
    let three = flat("d", &[("d", "Delta"), ("e", "Echo"), ("f", "Foxtrot")]);
    let (_, models, elapsed) = run_wait_scenario(
        Some(initial),
        Vec::new(),
        vec![
            (Duration::from_millis(40), config_update(one)),
            (Duration::from_millis(90), config_update(three)),
        ],
        Duration::from_secs(2),
    );
    assert_eq!(ids(&models), vec!["d", "e", "f"]);
    assert_eq!(models.current.as_deref(), Some("d"));
    assert!(
        elapsed >= Duration::from_millis(60),
        "wait ended at the first update: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_millis(1000),
        "wait did not end at the second update: {elapsed:?}"
    );
}

#[test]
// Spec 06 B45, B46, A18. Two entries of the same id count as two models for the wait.
fn a18_b45_duplicate_model_ids_end_the_wait_early() {
    let initial = flat("a", &[("a", "Alpha")]);
    let duplicates = flat("dup", &[("dup", "One"), ("dup", "Two")]);
    let (_, models, elapsed) = run_wait_scenario(
        Some(initial),
        Vec::new(),
        vec![(Duration::from_millis(30), config_update(duplicates))],
        Duration::from_secs(2),
    );
    assert_eq!(ids(&models), vec!["dup", "dup"]);
    assert!(
        elapsed < Duration::from_millis(1000),
        "duplicate model ids did not end the wait: {elapsed:?}"
    );
}

#[test]
// Spec 06 B15, A18. A session that opens with two models does not wait.
fn a18_b15_open_with_two_models_does_not_wait() {
    let initial = flat("a", &[("a", "Alpha"), ("b", "Beta")]);
    let (_, models, elapsed) = run_wait_scenario(
        Some(initial),
        Vec::new(),
        Vec::new(),
        Duration::from_secs(2),
    );
    assert_eq!(ids(&models), vec!["a", "b"]);
    assert!(
        elapsed < Duration::from_millis(500),
        "two model session waited: {elapsed:?}"
    );
}
