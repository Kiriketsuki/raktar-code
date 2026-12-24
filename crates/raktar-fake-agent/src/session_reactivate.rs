use agent_client_protocol::v1::schema::{
    LoadSessionRequest, LoadSessionResponse, ResumeSessionRequest, ResumeSessionResponse,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Client, Error, ErrorCode, Result};

use super::log_request;
use crate::options::ScriptOptions;

const LOAD_ERROR_MESSAGE: &str = "scripted load failure";

pub(super) async fn handle_load_session(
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

pub(super) async fn handle_resume_session(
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
