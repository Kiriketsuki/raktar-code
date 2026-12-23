mod support;

use std::path::PathBuf;
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    ConfigOptionUpdate, ContentBlock, ContentChunk, CurrentModeUpdate, Plan, PlanEntry,
    PlanEntryPriority, PlanEntryStatus, SessionConfigOption, SessionConfigOptionCategory,
    SessionConfigSelectOption, SessionConfigSelectOptions, SessionMode, SessionModeState,
    SessionUpdate, TextContent, ToolCall,
};
use raktar_provider_acp::{AcpError, AcpOptions, ConfigOptionKind};

use support::scripted::{ScriptOptions, flat_model_options, run_scripted_scenario};
use support::transport::run_raw_scenario;
use support::turn::{
    raw_rejected_initialize_peer, raw_session_load_timeout_peer, raw_session_new_timeout_peer,
    raw_session_resume_timeout_peer,
};

fn scripted_folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn speed_config(current: &str) -> Option<Vec<SessionConfigOption>> {
    Some(vec![
        SessionConfigOption::select(
            "speed",
            "Speed",
            current.to_owned(),
            SessionConfigSelectOptions::Ungrouped(vec![
                SessionConfigSelectOption::new("slow", "Slow"),
                SessionConfigSelectOption::new("fast", "Fast"),
            ]),
        )
        .category(SessionConfigOptionCategory::Speed),
    ])
}

fn speed_and_model_config(
    speed: &str,
    model: &str,
    models: &[(&str, &str)],
) -> Option<Vec<SessionConfigOption>> {
    let mut options = flat_model_options(model, models)?;
    options.extend(speed_config(speed)?);
    Some(options)
}

fn run_load(script: ScriptOptions, native_id: &str) -> raktar_provider_acp::SessionStart {
    let folder = scripted_folder();
    let native_id = native_id.to_owned();
    let (session, _log) = run_scripted_scenario(script, AcpOptions::default(), {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let session = connection
                .reactivate_session(&native_id, &folder, true)
                .await
                .expect("reactivate");
            connection.close().expect("close");
            session
        }
    });
    session
}

#[test]
fn rejected_request_is_not_a_malformed_frame() {
    run_raw_scenario(
        raw_rejected_initialize_peer,
        AcpOptions::default(),
        async |connection| {
            let mut connection = connection.expect("connection");
            let error = connection.initialize().await.expect_err("rejected request");
            assert_eq!(error, AcpError::RejectedRequest);
            assert_eq!(error.tag(), "request-rejected");
            connection.close().expect("close");
        },
    );
}

#[test]
fn b81_e3_session_new_timeout_reports_its_own_tag() {
    let options = AcpOptions {
        new_session_timeout: Duration::from_millis(20),
        ..AcpOptions::default()
    };
    let folder = scripted_folder();
    run_raw_scenario(raw_session_new_timeout_peer, options, {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let error = connection
                .open_session(&folder)
                .await
                .expect_err("session new timeout");
            assert_eq!(error, AcpError::SessionNewTimeout);
            assert_eq!(error.tag(), "session-new-timeout");
            connection.close().expect("close");
        }
    });
}

#[test]
fn b81_e3_session_load_timeout_reports_its_own_tag() {
    let options = AcpOptions {
        load_session_timeout: Duration::from_millis(20),
        ..AcpOptions::default()
    };
    let folder = scripted_folder();
    run_raw_scenario(raw_session_load_timeout_peer, options, {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let error = connection
                .reactivate_session("native-load", &folder, true)
                .await
                .expect_err("session load timeout");
            assert_eq!(error, AcpError::SessionLoadTimeout);
            assert_eq!(error.tag(), "session-load-timeout");
            connection.close().expect("close");
        }
    });
}

#[test]
fn b81_e3_session_resume_timeout_reports_its_own_tag() {
    let options = AcpOptions {
        resume_session_timeout: Duration::from_millis(20),
        ..AcpOptions::default()
    };
    let folder = scripted_folder();
    run_raw_scenario(raw_session_resume_timeout_peer, options, {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let error = connection
                .reactivate_session("native-resume", &folder, true)
                .await
                .expect_err("session resume timeout");
            assert_eq!(error, AcpError::SessionResumeTimeout);
            assert_eq!(error.tag(), "session-resume-timeout");
            connection.close().expect("close");
        }
    });
}

#[test]
fn b83_b84_b85_load_keeps_setup_data_and_drops_replayed_history() {
    let modes = SessionModeState::new(
        "code",
        vec![
            SessionMode::new("code", "Code"),
            SessionMode::new("plan", "Plan"),
        ],
    );
    let replay_updates = vec![
        SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(TextContent::new(
            "replayed history",
        )))),
        SessionUpdate::ToolCall(ToolCall::new("replayed-tool", "Replayed tool")),
        SessionUpdate::Plan(Plan::new(vec![PlanEntry::new(
            "Replayed step",
            PlanEntryPriority::High,
            PlanEntryStatus::Pending,
        )])),
    ];
    let mut config_options =
        flat_model_options("model-l", &[("model-l", "Loaded")]).expect("model options");
    config_options.extend(speed_config("slow").expect("speed options"));
    let script = ScriptOptions {
        load_session: true,
        modes: Some(modes),
        config_options: Some(config_options),
        replay_updates,
        ..ScriptOptions::default()
    };
    let session = run_load(script, "native-load-history");

    assert_eq!(session.modes.current.as_deref(), Some("code"));
    assert_eq!(session.modes.available.len(), 2);
    assert_eq!(session.modes.available[1].id, "plan");
    assert_eq!(session.config_options.len(), 1);
    assert_eq!(session.config_options[0].id, "speed");
    assert_eq!(session.models.current.as_deref(), Some("model-l"));
}

#[test]
fn b86_load_keeps_last_mode_and_config_updates() {
    let modes = SessionModeState::new(
        "code",
        vec![
            SessionMode::new("code", "Code"),
            SessionMode::new("plan", "Plan"),
        ],
    );
    let first_config = speed_and_model_config(
        "slow",
        "model-a",
        &[("model-a", "Alpha"), ("model-b", "Beta")],
    )
    .expect("config");
    let last_config = speed_and_model_config(
        "fast",
        "model-b",
        &[
            ("model-a", "Alpha"),
            ("model-b", "Beta"),
            ("model-c", "Gamma"),
        ],
    )
    .expect("config");
    let replay_updates = vec![
        SessionUpdate::CurrentModeUpdate(CurrentModeUpdate::new("code")),
        SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(first_config.clone())),
        SessionUpdate::CurrentModeUpdate(CurrentModeUpdate::new("plan")),
        SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(last_config)),
    ];
    let script = ScriptOptions {
        load_session: true,
        modes: Some(modes),
        config_options: Some(first_config),
        replay_updates,
        ..ScriptOptions::default()
    };
    let session = run_load(script, "native-load-updates");

    assert_eq!(session.modes.current.as_deref(), Some("plan"));
    assert_eq!(session.modes.available.len(), 2);
    assert_eq!(session.config_options[0].id, "speed");
    match &session.config_options[0].kind {
        ConfigOptionKind::Select { current, .. } => assert_eq!(current, "fast"),
        other => panic!("expected select option, got {other:?}"),
    }
    assert_eq!(session.models.current.as_deref(), Some("model-b"));
    let model_ids: Vec<&str> = session
        .models
        .models
        .iter()
        .map(|model| model.id.as_str())
        .collect();
    assert_eq!(model_ids, ["model-a", "model-b", "model-c"]);
}
