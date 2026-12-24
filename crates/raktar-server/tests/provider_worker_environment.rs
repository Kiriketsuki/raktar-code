mod common;
mod provider_worker_support;

use provider_worker_support::*;
use raktar_messages::{PermissionMode, WorkStyle};
use raktar_server::provider_worker::ProviderTurnStatus;

#[cfg(windows)]
const HOST_PATH_NAME: &str = "Path";
#[cfg(not(windows))]
const HOST_PATH_NAME: &str = "PATH";
const AGENT_PATH_VALUE: &str = "raktar-agent-path-wins";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A1 and B2. An agent variable wins over the server process variable with the same name.
async fn spec05_a1_b2_agent_variable_overrides_server_process_variable() {
    let host_value = std::env::var(HOST_PATH_NAME).expect("server process PATH");
    assert_ne!(host_value, AGENT_PATH_VALUE);
    let rig = start_rig("worker-env-override", fast_config()).await;
    let binary = fake_agent_path();
    let expected = format!("{HOST_PATH_NAME}={AGENT_PATH_VALUE}");
    let mut settings = agent_settings(
        &binary,
        &args(&[
            "--turn-script",
            "end-turn",
            "--require-env",
            expected.as_str(),
        ]),
    );
    settings.environment = vec![env_var(HOST_PATH_NAME, AGENT_PATH_VALUE, false)];
    save_agent(&rig, "cmd-env", settings).await;
    let request = turn_request(
        "thread-env",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (status, error, items) = simple_turn(&rig, request).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    assert!(has_text(&items, "Done."));
    stop_rig(rig).await;
}
