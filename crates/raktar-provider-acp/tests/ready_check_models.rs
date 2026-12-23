mod support;

use std::path::PathBuf;
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    ConfigOptionUpdate, ContentBlock, ContentChunk, SessionConfigOption,
    SessionConfigOptionCategory, SessionConfigSelectOptions, SessionUpdate, TextContent,
};
use raktar_provider_acp::{AcpOptions, ModelList, SessionStart};

use support::scripted::{
    ScriptOptions, flat_model_options, mode_config_option, run_scripted_scenario,
};
use support::timeout::WAIT_PAST_TEST_TIMEOUT;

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
    post_updates: Vec<SessionUpdate>,
) -> (SessionStart, ModelList) {
    let folder = scripted_folder();
    // Send each post update in order with no sleep between them.
    let post_new_session_updates = post_updates
        .into_iter()
        .map(|update| (Duration::ZERO, update))
        .collect();
    let script = ScriptOptions {
        config_options: session_config,
        pre_new_session_updates: pre_updates,
        post_new_session_updates,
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
            let models = connection
                .wait_for_model_update(WAIT_PAST_TEST_TIMEOUT)
                .await;
            connection.close().expect("close");
            (start, models)
        }
    });
    result
}

#[test]
// Spec 06 B15, B45, A18. An update with two models ends the wait early.
fn a18_b15_b45_update_with_two_models_ends_wait_early() {
    let initial = flat("a", &[("a", "Alpha")]);
    let updated = flat("b", &[("a", "Alpha"), ("b", "Beta")]);
    let (_, models) = run_wait_scenario(Some(initial), Vec::new(), vec![config_update(updated)]);
    assert_eq!(ids(&models), vec!["a", "b"]);
    assert_eq!(models.current.as_deref(), Some("b"));
}

#[test]
// Spec 06 B45, B46, A18. An update before the session/new reply replaces the reply options.
fn a18_b46_update_before_session_new_reply_counts() {
    let reply = flat("a", &[("a", "Alpha")]);
    let early = flat("b", &[("a", "Alpha"), ("b", "Beta")]);
    let (start, models) = run_wait_scenario(Some(reply), vec![config_update(early)], Vec::new());
    assert_eq!(ids(&start.models), vec!["a", "b"]);
    assert_eq!(start.models.current.as_deref(), Some("b"));
    assert_eq!(ids(&models), vec!["a", "b"]);
}

#[test]
// Spec 06 B15, B45, A18. An update with one other model does not end the wait.
fn a18_b45_update_with_one_other_model_does_not_end_wait() {
    let initial = flat("a", &[("a", "Alpha")]);
    let other = flat("c", &[("c", "Gamma")]);
    let ending = flat("c", &[("c", "Gamma"), ("d", "Delta")]);
    let (_, models) = run_wait_scenario(
        Some(initial),
        Vec::new(),
        vec![config_update(other), config_update(ending)],
    );
    assert_eq!(ids(&models), vec!["c", "d"]);
    assert_eq!(models.current.as_deref(), Some("c"));
}

#[test]
// Spec 06 B45, A18. An update with a model option of zero models does not end the wait.
fn a18_b45_update_with_zero_models_does_not_end_wait() {
    let initial = flat("a", &[("a", "Alpha")]);
    let ending = flat("a", &[("a", "Alpha"), ("b", "Beta")]);
    let (_, models) = run_wait_scenario(
        Some(initial),
        Vec::new(),
        vec![config_update(empty_model_options()), config_update(ending)],
    );
    assert_eq!(ids(&models), vec!["a", "b"]);
}

#[test]
// Spec 06 B45, B46, A18. An update without a model option clears the model option.
fn a18_b45_update_without_model_option_does_not_end_wait() {
    let initial = flat("a", &[("a", "Alpha")]);
    let mode = vec![mode_config_option("code", &[("code", "Code")])];
    let ending = flat("b", &[("a", "Alpha"), ("b", "Beta")]);
    let (_, models) = run_wait_scenario(
        Some(initial),
        Vec::new(),
        vec![config_update(mode), config_update(ending)],
    );
    assert_eq!(ids(&models), vec!["a", "b"]);
    assert_eq!(models.current.as_deref(), Some("b"));
}

#[test]
// Spec 06 B45, A18. An update of another kind does not end the wait.
fn a18_b45_update_of_another_kind_does_not_end_wait() {
    let initial = flat("a", &[("a", "Alpha")]);
    let noise = SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(
        TextContent::new("noise"),
    )));
    let ending = flat("b", &[("a", "Alpha"), ("b", "Beta")]);
    let (_, models) = run_wait_scenario(
        Some(initial),
        Vec::new(),
        vec![noise, config_update(ending)],
    );
    assert_eq!(ids(&models), vec!["a", "b"]);
}

#[test]
// Spec 06 B45, B46, A18. The wait ends at the first update with more than one model.
fn a18_b45_one_then_three_models_ends_at_second_update() {
    let initial = flat("a", &[("a", "Alpha")]);
    let one = flat("c", &[("c", "Gamma")]);
    let three = flat("d", &[("d", "Delta"), ("e", "Echo"), ("f", "Foxtrot")]);
    let (_, models) = run_wait_scenario(
        Some(initial),
        Vec::new(),
        vec![config_update(one), config_update(three)],
    );
    assert_eq!(ids(&models), vec!["d", "e", "f"]);
    assert_eq!(models.current.as_deref(), Some("d"));
}

#[test]
// Spec 06 B45, B46, A18. Two entries of the same id count as two models for the wait.
fn a18_b45_duplicate_model_ids_end_the_wait_early() {
    let initial = flat("a", &[("a", "Alpha")]);
    let duplicates = flat("dup", &[("dup", "One"), ("dup", "Two")]);
    let (_, models) = run_wait_scenario(Some(initial), Vec::new(), vec![config_update(duplicates)]);
    assert_eq!(ids(&models), vec!["dup", "dup"]);
}

#[test]
// Spec 06 B15, A18. A session that opens with two models does not wait.
fn a18_b15_open_with_two_models_does_not_wait() {
    let initial = flat("a", &[("a", "Alpha"), ("b", "Beta")]);
    let (_, models) = run_wait_scenario(Some(initial), Vec::new(), Vec::new());
    assert_eq!(ids(&models), vec!["a", "b"]);
}
