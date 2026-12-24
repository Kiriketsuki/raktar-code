//! Stored command records for the check request of spec 03 B46.

use raktar_store::{
    CommandRecord, CommandStatus as StoreCommandStatus, CommitRequest, ErrorKind as StoreErrorKind,
};
use raktar_wire::CHECK_REQUEST;

use super::CommandHandle;
use crate::command_task::CommandError;
use crate::store_task::StoreTaskError;

impl CommandHandle {
    /// Read a stored check request reply, or refuse a command id of another name or target.
    pub(crate) async fn stored_check_request(
        &self,
        command_id: &str,
    ) -> Result<Option<(String, i64)>, CommandError> {
        let records = self
            .store
            .read_command_records()
            .await
            .map_err(CommandError::Store)?;
        let Some(record) = records
            .into_iter()
            .find(|record| record.command_id == command_id)
        else {
            return Ok(None);
        };
        if !self.check_request_record_matches(&record) {
            return Err(CommandError::Conflict);
        }
        let Some(reply_text) = record.reply_text else {
            return Err(CommandError::MissingStoredReply);
        };
        Ok(Some((reply_text, record.outcome_sequence)))
    }

    /// Store the accepted check request and its provider record reply.
    pub(crate) async fn record_check_request(
        &self,
        command_id: &str,
        accepted_at: i64,
        reply_text: String,
    ) -> Result<(String, i64), CommandError> {
        let target_stream = format!(
            "{}{}",
            crate::command_task::ENVIRONMENT_STREAM_PREFIX,
            self.environment_target.id
        );
        let request = CommitRequest {
            command_id: command_id.to_string(),
            target_kind: self.environment_target.kind,
            target: self.environment_target.id.clone(),
            target_stream,
            command_name: CHECK_REQUEST.to_string(),
            accepted_at,
            status: StoreCommandStatus::Accepted,
            error: None,
            reply_text: Some(reply_text),
            events: Vec::new(),
            read_model_changes: Vec::new(),
            queued_actions: Vec::new(),
        };
        let result = self
            .store
            .commit(request)
            .await
            .map_err(check_request_store_error)?;
        let Some(reply_text) = result.command_record.reply_text else {
            return Err(CommandError::MissingStoredReply);
        };
        Ok((reply_text, result.outcome_sequence))
    }

    fn check_request_record_matches(&self, record: &CommandRecord) -> bool {
        record.target_kind == self.environment_target.kind
            && record.target == self.environment_target.id
            && record.command_name == CHECK_REQUEST
    }
}

fn check_request_store_error(error: StoreTaskError) -> CommandError {
    match error {
        StoreTaskError::Store(store_error) if store_error.kind() == StoreErrorKind::Conflict => {
            CommandError::Conflict
        }
        other => CommandError::Store(other),
    }
}
