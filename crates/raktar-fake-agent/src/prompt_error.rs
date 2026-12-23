use agent_client_protocol::v1::Responder;
use agent_client_protocol::v1::schema::PromptResponse;
use agent_client_protocol::{Error, ErrorCode, Result};

use crate::options::ScriptOptions;

pub const PROMPT_ERROR_MESSAGE: &str = "The scripted prompt failed.";

pub fn respond_prompt_error(
    responder: Responder<PromptResponse>,
    options: &ScriptOptions,
) -> Result<()> {
    let message = options
        .prompt_error_message
        .as_deref()
        .unwrap_or(PROMPT_ERROR_MESSAGE);
    let code = options
        .prompt_error_code
        .unwrap_or(ErrorCode::INTERNAL_ERROR.value());
    let mut error = Error::new(ErrorCode::new(code), message);
    if let Some(data_text) = &options.prompt_error_data {
        let data: agent_client_protocol::__private::serde_json::Value =
            agent_client_protocol::__private::serde_json::from_str(data_text)
                .map_err(|_| Error::invalid_params().data("bad prompt error data json"))?;
        error = error.data(data);
    }
    responder.respond_with_error(error)
}
