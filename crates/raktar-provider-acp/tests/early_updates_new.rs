mod support;

use std::path::PathBuf;

use agent_client_protocol::v1::schema::{
    ConfigOptionUpdate, CurrentModeUpdate, SessionConfigOption, SessionUpdate,
};
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, PermissionMode, SessionStart, TurnRequest, TurnStatus,
    WorkStyle,
};

use support::scripted::{
    ScriptOptions, SharedLog, config_with_mode, flat_model_options, mode_state,
    run_scripted_scenario,
};
use support::turn::{run_one_turn, try_run_turn};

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

fn request(model: &str, work_style: WorkStyle) -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: model.to_owned(),
        permission_mode: PermissionMode::Unrestricted,
        work_style,
    }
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

fn bind_pre_new(events: Vec<(String, SessionUpdate)>) -> ScriptOptions {
    ScriptOptions {
        pre_new_session_events: events,
        ..ScriptOptions::default()
    }
}

#[test]
// Spec 05 B181, A60. An early config update replaces the reply models.
fn a60_b181_early_config_update_replaces_reply_models() {
    let script = ScriptOptions {
        config_options: Some(flat("reply", &[("reply", "Reply")])),
        pre_new_session_events: vec![(
            SESSION.to_owned(),
            config_update(flat("update", &[("update", "Update")])),
        )],
        ..ScriptOptions::default()
    };
    let (result, log) = run_open(script, async |connection, _| {
        let first = try_run_turn(connection, request("update", WorkStyle::Normal)).await;
        let second = try_run_turn(connection, request("reply", WorkStyle::Normal)).await;
        (first, second)
    });
    assert_eq!(
        result.0.expect("update model starts").status,
        TurnStatus::Completed
    );
    assert_eq!(
        result.1.expect_err("reply model is gone"),
        AcpError::ModelNotAdvertised {
            model: "reply".to_owned()
        }
    );
    assert_eq!(log.lock().expect("script log").prompt_requests.len(), 1);
}

#[test]
// Spec 05 B181, A60. The last early config update replaces the earlier one.
fn a60_b181_last_early_config_update_wins() {
    let script = bind_pre_new(vec![
        (
            SESSION.to_owned(),
            config_update(flat("first", &[("first", "First")])),
        ),
        (
            SESSION.to_owned(),
            config_update(flat("second", &[("second", "Second")])),
        ),
    ]);
    let (result, _log) = run_open(script, async |connection, _| {
        let second = try_run_turn(connection, request("second", WorkStyle::Normal)).await;
        let first = try_run_turn(connection, request("first", WorkStyle::Normal)).await;
        (second, first)
    });
    assert_eq!(
        result.0.expect("second model starts").status,
        TurnStatus::Completed
    );
    assert!(matches!(result.1, Err(AcpError::ModelNotAdvertised { .. })));
}

#[test]
// Spec 05 B181, A60. An empty early config update clears the reply model option.
fn a60_b181_empty_early_config_update_clears_model_list() {
    let script = ScriptOptions {
        config_options: Some(flat("reply-a", &[("reply-a", "A"), ("reply-b", "B")])),
        pre_new_session_events: vec![(SESSION.to_owned(), config_update(Vec::new()))],
        ..ScriptOptions::default()
    };
    let (end, log) = run_open(script, async |connection, _| {
        run_one_turn(connection, request("reply-b", WorkStyle::Normal)).await
    });
    assert_eq!(end.status, TurnStatus::Completed);
    let log = log.lock().expect("script log");
    assert!(log.set_config_requests.is_empty());
    assert_eq!(log.prompt_requests.len(), 1);
}

#[test]
// Spec 05 B181, A60. An early mode update replaces the reply current mode.
fn a60_b181_early_mode_update_replaces_reply_mode() {
    let script = ScriptOptions {
        config_options: Some(flat("model-a", &[("model-a", "Alpha")])),
        modes: Some(mode_state(
            "ask",
            &[("ask", "Ask"), ("code", "Code"), ("plan", "Plan")],
        )),
        pre_new_session_events: vec![(SESSION.to_owned(), mode_update("code"))],
        ..ScriptOptions::default()
    };
    let (_, log) = run_open(script, async |connection, _| {
        run_one_turn(connection, request("model-a", WorkStyle::PlanOnly)).await;
        run_one_turn(connection, request("model-a", WorkStyle::Normal)).await;
    });
    let modes: Vec<String> = log
        .lock()
        .expect("script log")
        .set_mode_requests
        .iter()
        .map(|request| request.mode_id.to_string())
        .collect();
    assert_eq!(modes, ["plan", "code"]);
}

#[test]
// Spec 05 B181, A60. Early mode and config updates apply in the sent order.
fn a60_b181_early_updates_apply_in_sent_order() {
    let modes = &[("ask", "Ask"), ("code", "Code"), ("plan", "Plan")];
    let config = config_with_mode(
        flat_model_options("model-a", &[("model-a", "Alpha")]),
        "ask",
        modes,
    )
    .expect("mode config options");
    let script = ScriptOptions {
        config_options: Some(flat("model-a", &[("model-a", "Alpha")])),
        modes: Some(mode_state("ask", modes)),
        pre_new_session_events: vec![
            (SESSION.to_owned(), mode_update("code")),
            (SESSION.to_owned(), config_update(config)),
        ],
        ..ScriptOptions::default()
    };
    let (_, log) = run_open(script, async |connection, _| {
        run_one_turn(connection, request("model-a", WorkStyle::PlanOnly)).await;
        run_one_turn(connection, request("model-a", WorkStyle::Normal)).await;
    });
    let values: Vec<(String, String)> = log
        .lock()
        .expect("script log")
        .set_config_requests
        .iter()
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
        .collect();
    assert_eq!(
        values,
        vec![
            ("mode".to_owned(), "plan".to_owned()),
            ("mode".to_owned(), "ask".to_owned())
        ]
    );
}

fn run_mode_pair(pre_events: Vec<(String, SessionUpdate)>) -> Vec<String> {
    let script = ScriptOptions {
        config_options: Some(flat("model-a", &[("model-a", "Alpha")])),
        modes: Some(mode_state(
            "ask",
            &[("ask", "Ask"), ("code", "Code"), ("plan", "Plan")],
        )),
        pre_new_session_events: pre_events,
        ..ScriptOptions::default()
    };
    let (_, log) = run_open(script, async |connection, _| {
        run_one_turn(connection, request("model-a", WorkStyle::PlanOnly)).await;
        run_one_turn(connection, request("model-a", WorkStyle::Normal)).await;
    });
    log.lock()
        .expect("script log")
        .set_mode_requests
        .iter()
        .map(|request| request.mode_id.to_string())
        .collect()
}

#[test]
// Spec 05 B182, A61. An early config update with another session id changes nothing.
fn a61_b182_early_config_update_with_other_session_id_is_ignored() {
    let script = ScriptOptions {
        config_options: Some(flat("reply", &[("reply", "Reply")])),
        pre_new_session_events: vec![(
            "other-session".to_owned(),
            config_update(flat("other", &[("other", "Other")])),
        )],
        ..ScriptOptions::default()
    };
    let (end, log) = run_open(script, async |connection, _| {
        run_one_turn(connection, request("reply", WorkStyle::Normal)).await
    });
    assert_eq!(end.status, TurnStatus::Completed);
    assert_eq!(log.lock().expect("script log").prompt_requests.len(), 1);
}

#[test]
// Spec 05 B182, A61. An early mode update with another session id counts for nothing.
fn a61_b182_early_mode_update_with_other_session_id_is_ignored() {
    let modes = run_mode_pair(vec![("other-session".to_owned(), mode_update("code"))]);
    assert_eq!(modes, ["plan", "ask"]);
}

#[test]
// Spec 05 B182, A61. An early mode update must be a mode the agent offers.
fn a61_b182_early_mode_update_must_be_offered() {
    let modes = run_mode_pair(vec![(SESSION.to_owned(), mode_update("missing"))]);
    assert_eq!(modes, ["plan", "ask"]);
}

#[test]
// Spec 05 B182. A blank mode update does not clear the reply mode list.
fn b182_blank_mode_update_keeps_modes() {
    let modes = run_mode_pair(vec![(SESSION.to_owned(), mode_update("   "))]);
    assert_eq!(modes, ["plan", "ask"]);
}

fn bound_events(matching: &str, other_count: usize) -> Vec<(String, SessionUpdate)> {
    let mut events = vec![(
        matching.to_owned(),
        config_update(flat("first", &[("first", "First")])),
    )];
    for index in 0..other_count {
        let model = format!("other-{index}");
        events.push((
            format!("other-session-{index}"),
            config_update(flat(&model, &[(model.as_str(), "Other")])),
        ));
    }
    events
}

fn run_new_bound(other_count: usize) -> bool {
    let script = ScriptOptions {
        config_options: Some(flat("reply", &[("reply", "Reply")])),
        pre_new_session_events: bound_events(SESSION, other_count),
        ..ScriptOptions::default()
    };
    let (result, _log) = run_open(script, async |connection, _| {
        try_run_turn(connection, request("first", WorkStyle::Normal)).await
    });
    result.is_ok()
}

#[test]
// Spec 05 B183, A62. A session/new holds 32 early updates and drops the first on 33.
fn a62_b183_session_new_bound_at_32_and_33() {
    assert!(run_new_bound(31), "32 updates should keep the first update");
    assert!(
        !run_new_bound(32),
        "33 updates should drop the first update"
    );
}

fn run_load_bound(other_count: usize) -> bool {
    let native_id = "native-load-bound";
    let script = ScriptOptions {
        load_session: true,
        config_options: Some(flat("reply", &[("reply", "Reply")])),
        pre_load_events: bound_events(native_id, other_count),
        ..ScriptOptions::default()
    };
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let (result, _log) =
        run_scripted_scenario(script, AcpOptions::default(), async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            connection
                .reactivate_session(native_id, &folder, true)
                .await
                .expect("load");
            try_run_turn(&mut connection, request("first", WorkStyle::Normal))
                .await
                .is_ok()
        });
    result
}

#[test]
// Spec 05 B183, A62. A session/load of a new worker has the same 32 update bound.
fn a62_b183_session_load_bound_at_32_and_33() {
    assert!(
        run_load_bound(31),
        "32 updates should keep the first update"
    );
    assert!(
        !run_load_bound(32),
        "33 updates should drop the first update"
    );
}

fn run_resume_bound(other_count: usize) -> bool {
    let native_id = "native-resume-bound";
    let script = ScriptOptions {
        resume: true,
        config_options: Some(flat("reply", &[("reply", "Reply")])),
        pre_resume_events: bound_events(native_id, other_count),
        ..ScriptOptions::default()
    };
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let (result, _log) =
        run_scripted_scenario(script, AcpOptions::default(), async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            connection
                .reactivate_session(native_id, &folder, true)
                .await
                .expect("resume");
            try_run_turn(&mut connection, request("first", WorkStyle::Normal))
                .await
                .is_ok()
        });
    result
}

#[test]
// Spec 05 B183, A62. A session/resume of a new worker has the same 32 update bound.
fn a62_b183_session_resume_bound_at_32_and_33() {
    assert!(
        run_resume_bound(31),
        "32 updates should keep the first update"
    );
    assert!(
        !run_resume_bound(32),
        "33 updates should drop the first update"
    );
}

#[test]
// Spec 05 B184. A second session/new on one agent process ignores early updates.
fn b184_second_session_new_ignores_early_updates() {
    let script = bind_pre_new(vec![(
        SESSION.to_owned(),
        config_update(flat("update", &[("update", "Update")])),
    )]);
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let (result, _log) =
        run_scripted_scenario(script, AcpOptions::default(), async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _first = connection.open_session(&folder).await.expect("first open");
            let _second = connection.open_session(&folder).await.expect("second open");
            let end = run_one_turn(&mut connection, request("unlisted", WorkStyle::Normal)).await;
            connection.close().expect("close");
            end
        });
    assert_eq!(result.status, TurnStatus::Completed);
}
