mod support;

use std::path::PathBuf;
use std::time::Duration;

use agent_client_protocol::v1::schema::{ConfigOptionUpdate, SessionConfigOption, SessionUpdate};
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, PermissionMode, TurnRequest, TurnStatus, WorkStyle,
};

use support::scripted::{
    ScriptOptions, SharedLog, flat_model_options, run_scripted_scenario,
};
use support::turn::try_run_turn;

const NATIVE_LOAD: &str = "native-load-wire";
const NATIVE_RESUME: &str = "native-resume-wire";
const UPDATE_LIMIT: Duration = Duration::from_secs(2);
const REPLY_MODELS: &[(&str, &str)] = &[("reply", "Reply")];
const UPDATE_MODELS: &[(&str, &str)] = &[("update-a", "A"), ("update-b", "B")];

fn flat(current: &str, models: &[(&str, &str)]) -> Vec<SessionConfigOption> {
    flat_model_options(current, models).expect("flat model options")
}

fn config_update(current: &str, models: &[(&str, &str)]) -> SessionUpdate {
    SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(flat(current, models)))
}

fn normal_request(model: &str) -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: model.to_owned(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::Normal,
    }
}

fn run_reactivate<F, T>(
    script: ScriptOptions,
    native: &'static str,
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
            .reactivate_session(native, &folder, false)
            .await
            .expect("reactivate");
        let result = body(&mut connection).await;
        connection.close().expect("close");
        result
    })
}

#[test]
// Spec 05 B87. A later load applies a config update sent right after the reply.
fn b87_later_load_applies_update_sent_with_reply() {
    let script = ScriptOptions {
        load_session: true,
        config_options: Some(flat("reply", REPLY_MODELS)),
        post_load_events: vec![(
            NATIVE_LOAD.to_owned(),
            config_update("update-a", UPDATE_MODELS),
        )],
        ..ScriptOptions::default()
    };
    let (result, _log) = run_reactivate(script, NATIVE_LOAD, async |connection| {
        let _models = connection.wait_for_model_update(UPDATE_LIMIT).await;
        let update = try_run_turn(connection, normal_request("update-a")).await;
        let reply = try_run_turn(connection, normal_request("reply")).await;
        (update, reply)
    });
    assert_eq!(
        result.0.expect("update model starts").status,
        TurnStatus::Completed
    );
    assert!(matches!(result.1, Err(AcpError::ModelNotAdvertised { .. })));
}

#[test]
// Spec 05 B185. A later resume applies a config update sent right after the reply.
fn b185_later_resume_applies_update_sent_with_reply() {
    let script = ScriptOptions {
        resume: true,
        config_options: Some(flat("reply", REPLY_MODELS)),
        post_resume_events: vec![(
            NATIVE_RESUME.to_owned(),
            config_update("update-a", UPDATE_MODELS),
        )],
        ..ScriptOptions::default()
    };
    let (result, _log) = run_reactivate(script, NATIVE_RESUME, async |connection| {
        let _models = connection.wait_for_model_update(UPDATE_LIMIT).await;
        let update = try_run_turn(connection, normal_request("update-a")).await;
        let reply = try_run_turn(connection, normal_request("reply")).await;
        (update, reply)
    });
    assert_eq!(
        result.0.expect("update model starts").status,
        TurnStatus::Completed
    );
    assert!(matches!(result.1, Err(AcpError::ModelNotAdvertised { .. })));
}

#[test]
// Spec 05 B181. A new conversation keeps its update rule when reply and update come together.
fn b181_new_conversation_applies_update_sent_with_reply() {
    let script = ScriptOptions {
        config_options: Some(flat("reply", REPLY_MODELS)),
        post_new_session_config: Some(flat("update-a", UPDATE_MODELS)),
        ..ScriptOptions::default()
    };
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let (result, _log) =
        run_scripted_scenario(script, AcpOptions::default(), async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection
                .open_session(&folder)
                .await
                .expect("open session");
            let _models = connection.wait_for_model_update(UPDATE_LIMIT).await;
            let update = try_run_turn(&mut connection, normal_request("update-a")).await;
            let reply = try_run_turn(&mut connection, normal_request("reply")).await;
            connection.close().expect("close");
            (update, reply)
        });
    assert_eq!(
        result.0.expect("update model starts").status,
        TurnStatus::Completed
    );
    assert!(matches!(result.1, Err(AcpError::ModelNotAdvertised { .. })));
}
