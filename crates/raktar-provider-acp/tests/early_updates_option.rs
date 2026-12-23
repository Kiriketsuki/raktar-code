mod support;

use std::path::PathBuf;

use agent_client_protocol::v1::schema::{
    ConfigOptionUpdate, CurrentModeUpdate, SessionConfigOption, SessionUpdate,
};
use raktar_provider_acp::{
    AcpConnection, AcpOptions, PermissionMode, SessionStart, TurnRequest, TurnStatus, WorkStyle,
};

use support::scripted::{
    ScriptOptions, SharedLog, config_with_mode, flat_model_options, mode_state,
    run_scripted_scenario,
};
use support::turn::run_one_turn;

const SESSION: &str = "scripted-session";

fn flat(current: &str, models: &[(&str, &str)]) -> Vec<SessionConfigOption> {
    flat_model_options(current, models).expect("flat model options")
}

fn config_update(options: Vec<SessionConfigOption>) -> SessionUpdate {
    SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(options))
}

fn mode_update(mode: &str) -> SessionUpdate {
    SessionUpdate::CurrentModeUpdate(CurrentModeUpdate::new(mode.to_owned()))
}

fn request(model: &str, permission_mode: PermissionMode, work_style: WorkStyle) -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: model.to_owned(),
        permission_mode,
        work_style,
    }
}

fn normal(model: &str) -> TurnRequest {
    request(model, PermissionMode::Unrestricted, WorkStyle::Normal)
}

fn changed(model: &str) -> TurnRequest {
    request(model, PermissionMode::AskFirst, WorkStyle::Normal)
}

fn plan_only(model: &str) -> TurnRequest {
    request(model, PermissionMode::Unrestricted, WorkStyle::PlanOnly)
}

fn run_open<F, T>(script: ScriptOptions, body: F) -> (T, SharedLog)
where
    F: AsyncFnOnce(&mut AcpConnection, SessionStart) -> T,
{
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    run_scripted_scenario(script, AcpOptions::default(), async move |connection| {
        let mut connection = connection.expect("connection");
        let _initialize = connection.initialize().await.expect("initialize");
        let session = connection
            .open_session(&folder)
            .await
            .expect("open session");
        let result = body(&mut connection, session).await;
        connection.close().expect("close");
        result
    })
}

fn model_values(log: &SharedLog) -> Vec<(String, String)> {
    log.lock()
        .expect("script log")
        .set_config_requests
        .iter()
        .filter(|request| request.config_id.to_string() == "model")
        .map(|request| {
            (
                request.config_id.to_string(),
                request
                    .value
                    .as_value_id()
                    .map(|value| value.to_string())
                    .unwrap_or_default(),
            )
        })
        .collect()
}

fn mode_config_values(log: &SharedLog) -> Vec<String> {
    log.lock()
        .expect("script log")
        .set_config_requests
        .iter()
        .filter(|request| request.config_id.to_string() == "mode")
        .filter_map(|request| request.value.as_value_id().map(|value| value.to_string()))
        .collect()
}

fn two_model_options() -> Vec<SessionConfigOption> {
    flat("a", &[("a", "Alpha"), ("b", "Beta")])
}

fn answer_options() -> Vec<SessionConfigOption> {
    flat("b", &[("b", "Beta"), ("answer", "Answer only")])
}

fn update_options() -> Vec<SessionConfigOption> {
    flat("b", &[("b", "Beta"), ("update", "Update only")])
}

#[test]
// Spec 05 B182, A61. A changed model ignores a config update with another session id.
fn a61_b182_changed_model_ignores_config_update_with_other_session_id() {
    let script = ScriptOptions {
        config_options: Some(two_model_options()),
        config_reply_options: Some(flat("b", &[("b", "Beta"), ("c", "Gamma")])),
        pre_set_config_events: vec![(
            "other-session".to_owned(),
            config_update(flat("x", &[("x", "X")])),
        )],
        ..ScriptOptions::default()
    };
    let (ends, log) = run_open(script, async |connection, _| {
        let first = run_one_turn(connection, normal("b")).await;
        let second = run_one_turn(connection, normal("c")).await;
        (first, second)
    });
    assert_eq!(ends.0.status, TurnStatus::Completed);
    assert_eq!(ends.1.status, TurnStatus::Completed);
    assert_eq!(
        model_values(&log),
        vec![
            ("model".to_owned(), "b".to_owned()),
            ("model".to_owned(), "c".to_owned())
        ]
    );
}

#[test]
// Spec 05 B187, A66. A config update before the answer makes the answer options ignored.
fn a66_b187_config_update_before_answer_wins() {
    let script = ScriptOptions {
        config_options: Some(two_model_options()),
        config_reply_options: Some(answer_options()),
        pre_set_config_events: vec![(SESSION.to_owned(), config_update(update_options()))],
        ..ScriptOptions::default()
    };
    let (ends, log) = run_open(script, async |connection, _| {
        let first = run_one_turn(connection, normal("b")).await;
        let second = run_one_turn(connection, normal("update")).await;
        (first, second)
    });
    assert_eq!(ends.0.status, TurnStatus::Completed);
    assert_eq!(ends.1.status, TurnStatus::Completed);
    assert_eq!(
        model_values(&log),
        vec![
            ("model".to_owned(), "b".to_owned()),
            ("model".to_owned(), "update".to_owned())
        ]
    );
}

#[test]
// Spec 05 B187, A66. A config update right after the answer still replaces its options.
fn a66_b187_config_update_after_answer_wins() {
    let script = ScriptOptions {
        config_options: Some(two_model_options()),
        config_reply_options: Some(answer_options()),
        post_set_config_events: vec![(SESSION.to_owned(), config_update(update_options()))],
        ..ScriptOptions::default()
    };
    let (ends, log) = run_open(script, async |connection, _| {
        let first = run_one_turn(connection, normal("b")).await;
        let second = run_one_turn(connection, normal("update")).await;
        (first, second)
    });
    assert_eq!(ends.0.status, TurnStatus::Completed);
    assert_eq!(ends.1.status, TurnStatus::Completed);
    assert_eq!(model_values(&log).len(), 2);
}

#[test]
// Spec 05 B187, A66. A mode update before the answer never makes the answer ignored.
fn a66_b187_mode_update_keeps_answer_options() {
    let script = ScriptOptions {
        config_options: Some(two_model_options()),
        config_reply_options: Some(answer_options()),
        modes: Some(mode_state("ask", &[("ask", "Ask"), ("code", "Code")])),
        pre_set_config_events: vec![(SESSION.to_owned(), mode_update("code"))],
        ..ScriptOptions::default()
    };
    let (ends, _log) = run_open(script, async |connection, _| {
        let first = run_one_turn(connection, normal("b")).await;
        let second = run_one_turn(connection, normal("answer")).await;
        (first, second)
    });
    assert_eq!(ends.0.status, TurnStatus::Completed);
    assert_eq!(ends.1.status, TurnStatus::Completed);
}

#[test]
// Spec 05 B187, A66. An answer with no config options clears all config options.
fn a66_b187_empty_answer_clears_model_options() {
    let script = ScriptOptions {
        config_options: Some(two_model_options()),
        config_reply_options: Some(Vec::new()),
        ..ScriptOptions::default()
    };
    let (ends, log) = run_open(script, async |connection, _| {
        let first = run_one_turn(connection, normal("b")).await;
        let second = run_one_turn(connection, changed("b")).await;
        (first, second)
    });
    assert_eq!(ends.0.status, TurnStatus::Completed);
    assert_eq!(ends.1.status, TurnStatus::Completed);
    let log = log.lock().expect("script log");
    assert_eq!(log.set_config_requests.len(), 1);
    assert_eq!(log.prompt_requests.len(), 2);
}

fn mode_after_set_mode() -> Vec<String> {
    let script = ScriptOptions {
        config_options: Some(two_model_options()),
        modes: Some(mode_state(
            "code",
            &[("code", "Code"), ("plan", "Plan"), ("other", "Other")],
        )),
        pre_set_mode_events: vec![(SESSION.to_owned(), mode_update("other"))],
        ..ScriptOptions::default()
    };
    let (_, log) = run_open(script, async |connection, _| {
        run_one_turn(connection, plan_only("a")).await;
        run_one_turn(connection, plan_only("b")).await;
    });
    log.lock()
        .expect("script log")
        .set_mode_requests
        .iter()
        .map(|request| request.mode_id.to_string())
        .collect()
}

#[test]
// Spec 05 B187, A66. After session/set_mode the current mode is the mode asked for.
fn a66_b187_set_mode_keeps_asked_mode_over_update() {
    assert_eq!(mode_after_set_mode(), ["plan"]);
}

#[test]
// Spec 05 B187. A config option mode change keeps the mode the answer shows.
fn b187_config_mode_change_uses_answer_mode() {
    let modes = &[("ask", "Ask"), ("code", "Code"), ("plan", "Plan")];
    let reply = config_with_mode(
        flat_model_options("a", &[("a", "Alpha"), ("b", "Beta")]),
        "code",
        modes,
    )
    .expect("reply options");
    let script = ScriptOptions {
        config_options: config_with_mode(
            flat_model_options("a", &[("a", "Alpha"), ("b", "Beta")]),
            "ask",
            modes,
        ),
        config_reply_options: Some(reply),
        modes: Some(mode_state("ask", modes)),
        ..ScriptOptions::default()
    };
    let (_, log) = run_open(script, async |connection, _| {
        run_one_turn(connection, plan_only("a")).await;
        run_one_turn(connection, plan_only("b")).await;
    });
    assert_eq!(mode_config_values(&log), ["plan", "plan"]);
}
