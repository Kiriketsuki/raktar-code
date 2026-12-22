use std::path::Path;
use std::process::ExitCode;

use crate::error::{EXIT_OWNED_STATE_HOME, EXIT_STARTUP_FAILURE};
use crate::logging::{self, COMPONENT};
use crate::owner::{self, OwnerRuntimeRecord};

use super::UNKNOWN_IDENTITY;

pub(super) fn fail_startup(identity: &str, tag: &'static str, message: &str) -> ExitCode {
    logging::error_event(identity, "startup_failed", tag, message);
    ExitCode::from(EXIT_STARTUP_FAILURE)
}

pub(super) fn refuse_owned(state_home: &Path) -> ExitCode {
    let owner = owner::read_owner_runtime_record(state_home).ok().flatten();
    let message = owned_home_message(owner.as_ref());
    match owner.as_ref() {
        Some(record) => {
            let version = match &record.server_version {
                Some(text) => text.as_str(),
                None => "",
            };
            let service_manager = record.service_manager == Some(true);
            tracing::error!(
                component = COMPONENT,
                event = "startup_failed",
                environment_identity = UNKNOWN_IDENTITY,
                error_tag = "owned-state-home",
                owner_process_id = record.process_id,
                owner_port = u64::from(record.port),
                owner_server_version = version,
                owner_service_manager = service_manager,
                message = message.as_str()
            );
        }
        None => {
            tracing::error!(
                component = COMPONENT,
                event = "startup_failed",
                environment_identity = UNKNOWN_IDENTITY,
                error_tag = "owned-state-home",
                message = message.as_str()
            );
        }
    }
    ExitCode::from(EXIT_OWNED_STATE_HOME)
}

fn owned_home_message(record: Option<&OwnerRuntimeRecord>) -> String {
    let Some(record) = record else {
        return "state home is owned by another server".to_string();
    };
    let mut parts = vec![
        format!("process {}", record.process_id),
        format!("port {}", record.port),
    ];
    if let Some(version) = &record.server_version {
        parts.push(format!("version {version}"));
    }
    if record.service_manager == Some(true) {
        parts.push("service manager".to_string());
    }
    format!("state home is owned by {}", parts.join(", "))
}
