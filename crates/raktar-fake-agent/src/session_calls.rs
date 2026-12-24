use std::path::Path;
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    CloseSessionRequest, CloseSessionResponse, DeleteSessionRequest, DeleteSessionResponse,
    LoadSessionRequest, LoadSessionResponse, ResumeSessionRequest, ResumeSessionResponse,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Client, Error, ErrorCode, Result};

use crate::log_request;
use crate::options::ScriptOptions;

const LOAD_ERROR_MESSAGE: &str = "scripted load failure";
const CLOSE_MARKER_POLL: Duration = Duration::from_millis(2);

pub(crate) async fn handle_load_session(
    request: LoadSessionRequest,
    responder: Responder<LoadSessionResponse>,
    _cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    log_request(options, "session/load");
    log_request(options, &format!("session/load id={}", request.session_id));
    if options.exit_on_load {
        std::process::exit(0);
    }
    if !options.load_session {
        return responder.respond_with_error(Error::method_not_found());
    }
    if options.fail_load {
        let message = options
            .load_error_message
            .as_deref()
            .unwrap_or(LOAD_ERROR_MESSAGE);
        return responder.respond_with_error(Error::new(ErrorCode::INTERNAL_ERROR, message));
    }
    if options.sign_in_method.is_some() {
        return responder.respond_with_error(Error::auth_required());
    }
    responder.respond(LoadSessionResponse::new().config_options(options.model_config_options()))
}

pub(crate) async fn handle_resume_session(
    request: ResumeSessionRequest,
    responder: Responder<ResumeSessionResponse>,
    _cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    log_request(options, "session/resume");
    log_request(
        options,
        &format!("session/resume id={}", request.session_id),
    );
    if options.exit_on_load {
        std::process::exit(0);
    }
    if !options.resume_session {
        return responder.respond_with_error(Error::method_not_found());
    }
    if options.fail_load {
        let message = options
            .load_error_message
            .as_deref()
            .unwrap_or(LOAD_ERROR_MESSAGE);
        return responder.respond_with_error(Error::new(ErrorCode::INTERNAL_ERROR, message));
    }
    if options.sign_in_method.is_some() {
        return responder.respond_with_error(Error::auth_required());
    }
    responder.respond(ResumeSessionResponse::new().config_options(options.model_config_options()))
}

pub(crate) async fn handle_close_session(
    _request: CloseSessionRequest,
    responder: Responder<CloseSessionResponse>,
    _cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    log_request(options, "session/close");
    if !options.close_session {
        return responder.respond_with_error(Error::method_not_found());
    }
    write_close_marker(options.close_arrived_file.as_deref())?;
    if let Some(path) = &options.close_wait_for {
        wait_for_path(path).await?;
    }
    write_close_marker(options.close_replied_file.as_deref())?;
    options.sleep_before_close_session().await;
    responder.respond(CloseSessionResponse::new())
}

pub(crate) async fn handle_delete_session(
    _request: DeleteSessionRequest,
    responder: Responder<DeleteSessionResponse>,
    _cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    log_request(options, "session/delete");
    if !options.delete_session {
        return responder.respond_with_error(Error::method_not_found());
    }
    if let Some(delay) = options.delete_delay {
        tokio::time::sleep(delay).await;
    }
    if let Some(path) = &options.delete_marker
        && std::fs::write(path, b"deleted").is_err()
    {
        return responder.respond_with_error(Error::invalid_params().data("delete marker failed"));
    }
    responder.respond(DeleteSessionResponse::new())
}

fn write_close_marker(path: Option<&str>) -> Result<()> {
    let Some(path) = path else {
        return Ok(());
    };
    std::fs::write(path, b"close")
        .map_err(|_| Error::invalid_params().data("close marker write failed"))
}

async fn wait_for_path(path: &str) -> Result<()> {
    while !Path::new(path).is_file() {
        tokio::time::sleep(CLOSE_MARKER_POLL).await;
    }
    Ok(())
}
