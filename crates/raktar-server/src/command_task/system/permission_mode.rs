use raktar_wire::SET_THREAD_PERMISSION_MODE;

use super::super::types::{CommandError, CommandPayload, CommandReply};
use super::CommandHandle;

impl CommandHandle {
    pub async fn set_thread_permission_mode(
        &self,
        command_id: &str,
        thread_id: &str,
        permission_mode: &str,
    ) -> Result<CommandReply, CommandError> {
        let request = self.thread_request(
            command_id,
            SET_THREAD_PERMISSION_MODE,
            thread_id,
            CommandPayload::SetThreadPermissionMode {
                permission_mode: permission_mode.to_string(),
            },
        );
        self.submit(request).await
    }
}
