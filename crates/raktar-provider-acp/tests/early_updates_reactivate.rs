mod support;

use std::path::PathBuf;

use agent_client_protocol::v1::schema::{
    ConfigOptionUpdate, CurrentModeUpdate, SessionConfigOption, SessionUpdate,
};
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, PermissionMode, TurnRequest, TurnStatus, WorkStyle,
};

use support::scripted::{
    ScriptOptions, SharedLog, flat_model_options, mode_state, run_scripted_scenario,
};
use support::turn::{run_one_turn, try_run_turn};

const NATIVE_LOAD: &str = "native-load";
const NATIVE_RESUME: &str = "native-resume";

fn flat(current: &str, models: &[(&str, &str)]) -> Vec<SessionConfigOption> {
    flat_model_options(current, models).expect("flat model options")
}

fn config_update(options: Vec<SessionConfigOption>) -> SessionUpdate {
    SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(options))
}

fn mode_update(mode: &str) -> SessionUpdate {
    SessionUpdate::CurrentModeUpdate(CurrentModeUpdate::new(mode.to_owned()))
}

fn request(model: &str, work_style: WorkStyle, permission_mode: PermissionMode) -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: model.to_owned(),
        permission_mode,
        work_style,
    }
}

fn plain_request(model: &str, work_style: WorkStyle) -> TurnRequest {
    request(model, work_style, PermissionMode::Unrestricted)
}

fn modes() -> agent_client_protocol::v1::schema::SessionModeState {
    mode_state("ask", &[("ask", "Ask"), ("code", "Code"), ("plan", "Plan")])
}

fn run_reactivate<F, T>(
    script: ScriptOptions,
    native: &'static str,
    opens: bool,
    body: F,
) -> (T, SharedLog)
where
    F: AsyncFnOnce(&mut AcpConnection) -> T,
{
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    run_scripted_scenario(script, AcpOptions::default(), async move |connection| {
        let mut connection = connection.expect("connection");
        let _initialize = connection.initialize().await.expect("initialize");
        connection
            .reactivate_session(native, &folder, opens)
            .await
            .expect("reactivate");
        let result = body(&mut connection).await;
        connection.close().expect("close");
        result
    })
}

#[test]
// Spec 05 B181, A60. A resume that opens a new worker applies early updates.
fn a60_b181_resume_new_worker_applies_early_config_update() {
    let script = ScriptOptions {
        resume: true,
        config_options: Some(flat("reply", &[("reply", "Reply")])),
        pre_resume_events: vec![(
            NATIVE_RESUME.to_owned(),
            config_update(flat("update", &[("update", "Update")])),
        )],
        ..ScriptOptions::default()
    };
    let (result, _log) = run_reactivate(script, NATIVE_RESUME, true, async |connection| {
        let update = try_run_turn(connection, plain_request("update", WorkStyle::Normal)).await;
        let reply = try_run_turn(connection, plain_request("reply", WorkStyle::Normal)).await;
        (update, reply)
    });
    assert_eq!(
        result.0.expect("update model starts").status,
        TurnStatus::Completed
    );
    assert!(matches!(result.1, Err(AcpError::ModelNotAdvertised { .. })));
}

#[test]
// Spec 05 B185, A64. A later resume keeps the reply models and reply mode.
fn a64_b185_later_resume_keeps_reply_models_and_modes() {
    let script = ScriptOptions {
        resume: true,
        config_options: Some(flat("reply", &[("reply", "Reply")])),
        modes: Some(modes()),
        pre_resume_events: vec![
            (
                NATIVE_RESUME.to_owned(),
                config_update(flat("update", &[("update", "Update")])),
            ),
            (NATIVE_RESUME.to_owned(), mode_update("code")),
        ],
        ..ScriptOptions::default()
    };
    let (result, log) = run_reactivate(script, NATIVE_RESUME, false, async |connection| {
        let first = run_one_turn(connection, plain_request("reply", WorkStyle::Normal)).await;
        let plan = run_one_turn(
            connection,
            request("reply", WorkStyle::PlanOnly, PermissionMode::AskFirst),
        )
        .await;
        let normal = run_one_turn(
            connection,
            request("reply", WorkStyle::Normal, PermissionMode::AskFirst),
        )
        .await;
        (first, plan, normal)
    });
    assert_eq!(result.0.status, TurnStatus::Completed);
    assert_eq!(result.1.status, TurnStatus::Completed);
    assert_eq!(result.2.status, TurnStatus::Completed);
    let modes: Vec<String> = log
        .lock()
        .expect("script log")
        .set_mode_requests
        .iter()
        .map(|request| request.mode_id.to_string())
        .collect();
    assert_eq!(modes, ["plan", "ask"]);
}

#[test]
// Spec 05 B185, A64. A later resume drops early updates when the reply holds no options.
fn a64_b185_later_resume_empty_reply_drops_config_update() {
    let script = ScriptOptions {
        resume: true,
        config_options: None,
        pre_resume_events: vec![(
            NATIVE_RESUME.to_owned(),
            config_update(flat("update-a", &[("update-a", "A"), ("update-b", "B")])),
        )],
        ..ScriptOptions::default()
    };
    let (result, log) = run_reactivate(script, NATIVE_RESUME, false, async |connection| {
        run_one_turn(connection, plain_request("update-b", WorkStyle::Normal)).await
    });
    assert_eq!(result.status, TurnStatus::Completed);
    let log = log.lock().expect("script log");
    assert!(log.set_config_requests.is_empty());
    assert_eq!(log.prompt_requests.len(), 1);
}

#[test]
// Spec 05 B182, A61. A load that opens a new worker ignores another session id update.
fn a61_b182_load_new_worker_ignores_config_update_with_other_session_id() {
    let script = ScriptOptions {
        load_session: true,
        config_options: Some(flat("reply", &[("reply", "Reply")])),
        pre_load_events: vec![(
            "other-session".to_owned(),
            config_update(flat("other", &[("other", "Other")])),
        )],
        ..ScriptOptions::default()
    };
    let (result, _log) = run_reactivate(script, NATIVE_LOAD, true, async |connection| {
        let reply = try_run_turn(connection, plain_request("reply", WorkStyle::Normal)).await;
        let other = try_run_turn(connection, plain_request("other", WorkStyle::Normal)).await;
        (reply, other)
    });
    assert_eq!(
        result.0.expect("reply model starts").status,
        TurnStatus::Completed
    );
    assert!(matches!(
        result.1,
        Err(AcpError::ModelNotAdvertised { .. })
    ));
}

#[test]
// Spec 05 B87. A later load without reply options keeps the last early config update.
fn b87_later_load_without_reply_config_keeps_last_early_config_update() {
    let script = ScriptOptions {
        load_session: true,
        config_options: None,
        pre_load_events: vec![
            (
                NATIVE_LOAD.to_owned(),
                config_update(flat("first", &[("first", "First")])),
            ),
            (
                NATIVE_LOAD.to_owned(),
                config_update(flat("last", &[("last", "Last")])),
            ),
        ],
        ..ScriptOptions::default()
    };
    let (result, _log) = run_reactivate(script, NATIVE_LOAD, false, async |connection| {
        let last = try_run_turn(connection, plain_request("last", WorkStyle::Normal)).await;
        let first = try_run_turn(connection, plain_request("first", WorkStyle::Normal)).await;
        (last, first)
    });
    assert_eq!(
        result.0.expect("last model starts").status,
        TurnStatus::Completed
    );
    assert!(matches!(
        result.1,
        Err(AcpError::ModelNotAdvertised { .. })
    ));
}

#[test]
// Spec 05 B87. A later load drops an early mode update and keeps the reply mode.
fn b87_later_load_drops_early_mode_update() {
    let script = ScriptOptions {
        load_session: true,
        config_options: Some(flat("reply", &[("reply", "Reply")])),
        modes: Some(modes()),
        pre_load_events: vec![(NATIVE_LOAD.to_owned(), mode_update("code"))],
        ..ScriptOptions::default()
    };
    let (_, log) = run_reactivate(script, NATIVE_LOAD, false, async |connection| {
        run_one_turn(connection, plain_request("reply", WorkStyle::PlanOnly)).await;
        run_one_turn(connection, plain_request("reply", WorkStyle::Normal)).await;
    });
    let modes: Vec<String> = log
        .lock()
        .expect("script log")
        .set_mode_requests
        .iter()
        .map(|request| request.mode_id.to_string())
        .collect();
    assert_eq!(modes, ["plan", "ask"]);
}

#[test]
// Spec 05 B186, A65. A load that opens a new worker applies its early config update.
fn a65_b186_load_new_worker_applies_early_config_update() {
    let script = ScriptOptions {
        load_session: true,
        config_options: Some(flat("reply", &[("reply", "Reply")])),
        pre_load_events: vec![(
            NATIVE_LOAD.to_owned(),
            config_update(flat("update", &[("update", "Update")])),
        )],
        ..ScriptOptions::default()
    };
    let (result, _log) = run_reactivate(script, NATIVE_LOAD, true, async |connection| {
        let update = try_run_turn(connection, plain_request("update", WorkStyle::Normal)).await;
        let reply = try_run_turn(connection, plain_request("reply", WorkStyle::Normal)).await;
        (update, reply)
    });
    assert_eq!(
        result.0.expect("update model starts").status,
        TurnStatus::Completed
    );
    assert!(matches!(result.1, Err(AcpError::ModelNotAdvertised { .. })));
}

#[test]
// Spec 05 B186, A65. A later load keeps the reply models and ignores the early update.
fn a65_b186_later_load_keeps_reply_models() {
    let script = ScriptOptions {
        load_session: true,
        config_options: Some(flat("reply", &[("reply", "Reply")])),
        pre_load_events: vec![(
            NATIVE_LOAD.to_owned(),
            config_update(flat("update", &[("update", "Update")])),
        )],
        ..ScriptOptions::default()
    };
    let (result, _log) = run_reactivate(script, NATIVE_LOAD, false, async |connection| {
        let reply = try_run_turn(connection, plain_request("reply", WorkStyle::Normal)).await;
        let update = try_run_turn(connection, plain_request("update", WorkStyle::Normal)).await;
        (reply, update)
    });
    assert_eq!(
        result.0.expect("reply model starts").status,
        TurnStatus::Completed
    );
    assert!(matches!(result.1, Err(AcpError::ModelNotAdvertised { .. })));
}

#[test]
// Spec 05 B186, E19, A65. The retry after a failed load follows the later-load rule.
fn a65_b186_e19_retry_after_failed_load_keeps_reply_models() {
    let script = ScriptOptions {
        load_session: true,
        load_failures: 1,
        config_options: Some(flat("reply", &[("reply", "Reply")])),
        pre_load_events: vec![(
            NATIVE_LOAD.to_owned(),
            config_update(flat("update", &[("update", "Update")])),
        )],
        ..ScriptOptions::default()
    };
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let (result, _log) =
        run_scripted_scenario(script, AcpOptions::default(), async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let error = connection
                .reactivate_session(NATIVE_LOAD, &folder, true)
                .await
                .expect_err("first load fails");
            assert_eq!(error, AcpError::ProtocolError);
            connection
                .reactivate_session(NATIVE_LOAD, &folder, false)
                .await
                .expect("retry load");
            let reply =
                try_run_turn(&mut connection, plain_request("reply", WorkStyle::Normal)).await;
            let update =
                try_run_turn(&mut connection, plain_request("update", WorkStyle::Normal)).await;
            connection.close().expect("close");
            (reply, update)
        });
    assert_eq!(
        result.0.expect("reply model starts").status,
        TurnStatus::Completed
    );
    assert!(matches!(result.1, Err(AcpError::ModelNotAdvertised { .. })));
}
