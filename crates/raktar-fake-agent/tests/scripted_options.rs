use std::time::{Duration, Instant};

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    DeleteSessionRequest, InitializeRequest, LoadSessionRequest, NewSessionRequest,
    SessionConfigKind, SessionConfigOptionCategory, SessionConfigSelectOptions,
};
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Client, ErrorCode};

const TEST_TIMEOUT: Duration = Duration::from_secs(10);
const SLOW_HANDSHAKE_MARGIN: Duration = Duration::from_millis(80);

macro_rules! connect_and {
    ($config:expr, $run:expr) => {
        Client
            .v1()
            .name("raktar-fake-agent-test")
            .connect_with(AcpAgent::new($config), $run)
    };
}

fn agent_config() -> AcpAgentConfig {
    AcpAgentConfig::new(env!("CARGO_BIN_EXE_raktar-fake-agent"))
}

#[tokio::test]
async fn scripted_models_option_lists_models() {
    tokio::time::timeout(TEST_TIMEOUT, async {
        let config = agent_config().args(["--models", "model-a=Alpha,model-b=Beta"]);
        let session = connect_and!(config, async |cx| {
            let _initialize = cx
                .send_request(InitializeRequest::new(ProtocolVersion::V1))
                .block_task()
                .await?;
            cx.send_request(NewSessionRequest::new(env!("CARGO_MANIFEST_DIR")))
                .block_task()
                .await
        })
        .await
        .expect("agent run");

        let options = session.config_options.expect("config options");
        assert_eq!(options.len(), 1);
        let option = &options[0];
        assert_eq!(option.id.to_string(), "model");
        assert_eq!(option.category, Some(SessionConfigOptionCategory::Model));
        match &option.kind {
            SessionConfigKind::Select(select) => {
                assert_eq!(select.current_value.to_string(), "model-a");
                match &select.options {
                    SessionConfigSelectOptions::Ungrouped(options) => {
                        let ids: Vec<String> = options
                            .iter()
                            .map(|option| option.value.to_string())
                            .collect();
                        let names: Vec<&str> =
                            options.iter().map(|option| option.name.as_str()).collect();
                        assert_eq!(ids, ["model-a", "model-b"]);
                        assert_eq!(names, ["Alpha", "Beta"]);
                    }
                    other => panic!("expected ungrouped models, got {other:?}"),
                }
            }
            other => panic!("expected select model option, got {other:?}"),
        }
    })
    .await
    .expect("scripted models timed out");
}

#[tokio::test]
async fn scripted_load_session_advertises_and_handles_load() {
    tokio::time::timeout(TEST_TIMEOUT, async {
        let config = agent_config().arg("--load-session");
        let initialize = connect_and!(config, async |cx| {
            let initialize = cx
                .send_request(InitializeRequest::new(ProtocolVersion::V1))
                .block_task()
                .await?;
            let session = cx
                .send_request(NewSessionRequest::new(env!("CARGO_MANIFEST_DIR")))
                .block_task()
                .await?;
            cx.send_request(LoadSessionRequest::new(
                session.session_id.clone(),
                env!("CARGO_MANIFEST_DIR"),
            ))
            .block_task()
            .await?;
            Ok(initialize)
        })
        .await
        .expect("agent run");

        assert!(initialize.agent_capabilities.load_session);
    })
    .await
    .expect("scripted load session timed out");
}

#[tokio::test]
async fn scripted_delete_session_advertises_and_handles_delete() {
    tokio::time::timeout(TEST_TIMEOUT, async {
        let config = agent_config().arg("--delete-session");
        let initialize = connect_and!(config, async |cx| {
            let initialize = cx
                .send_request(InitializeRequest::new(ProtocolVersion::V1))
                .block_task()
                .await?;
            let session = cx
                .send_request(NewSessionRequest::new(env!("CARGO_MANIFEST_DIR")))
                .block_task()
                .await?;
            cx.send_request(DeleteSessionRequest::new(session.session_id))
                .block_task()
                .await?;
            Ok(initialize)
        })
        .await
        .expect("agent run");

        assert!(
            initialize
                .agent_capabilities
                .session_capabilities
                .delete
                .is_some()
        );
    })
    .await
    .expect("scripted delete session timed out");
}

#[tokio::test]
async fn scripted_slow_handshake_delays_initialize() {
    tokio::time::timeout(TEST_TIMEOUT, async {
        let config = agent_config().args(["--slow-handshake-ms", "100"]);
        let started = Instant::now();
        connect_and!(config, async |cx| {
            cx.send_request(InitializeRequest::new(ProtocolVersion::V1))
                .block_task()
                .await
        })
        .await
        .expect("agent run");
        assert!(started.elapsed() >= SLOW_HANDSHAKE_MARGIN);
    })
    .await
    .expect("scripted slow handshake timed out");
}

#[tokio::test]
async fn scripted_sign_in_requirement_advertises_method_and_fails_new_session() {
    tokio::time::timeout(TEST_TIMEOUT, async {
        let config = agent_config().args(["--require-sign-in", "Example login"]);
        let (initialize, error) = connect_and!(config, async |cx| {
            let initialize = cx
                .send_request(InitializeRequest::new(ProtocolVersion::V1))
                .block_task()
                .await?;
            let error = cx
                .send_request(NewSessionRequest::new(env!("CARGO_MANIFEST_DIR")))
                .block_task()
                .await
                .expect_err("session requires sign-in");
            Ok((initialize, error))
        })
        .await
        .expect("agent run");

        assert_eq!(initialize.auth_methods.len(), 1);
        assert_eq!(initialize.auth_methods[0].id().to_string(), "sign-in");
        assert_eq!(initialize.auth_methods[0].name(), "Example login");
        assert_eq!(error.code, ErrorCode::AUTH_REQUIRED);
    })
    .await
    .expect("scripted sign-in check timed out");
}
