//! Local agent settings save command and live worker close (spec 05 B206).

use raktar_core::LOCAL_PROVIDER_ID;
use raktar_messages::LocalAgentSettings;
use tokio::sync::oneshot;

use super::super::types::{CommandError, SettingsSaveOutcome};
use super::{CommandHandle, CommandMessage};

impl CommandHandle {
    pub async fn save_local_agent_settings(
        &self,
        command_id: &str,
        settings: LocalAgentSettings,
    ) -> Result<SettingsSaveOutcome, CommandError> {
        self.save_local_agent_settings_with_cursor(command_id, settings)
            .await
            .map(|(outcome, _)| outcome)
    }

    pub(crate) async fn save_local_agent_settings_with_cursor(
        &self,
        command_id: &str,
        settings: LocalAgentSettings,
    ) -> Result<(SettingsSaveOutcome, Option<i64>), CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::SaveLocalAgentSettings {
                command_id: command_id.to_string(),
                provider_id: LOCAL_PROVIDER_ID.to_string(),
                settings,
                reply,
            })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        let commit = reply_rx.await.map_err(|_| CommandError::TaskClosed)??;
        if commit.close_workers
            && let Some(provider) = self.provider_slot.handle()
        {
            provider.close_provider_workers(LOCAL_PROVIDER_ID).await;
        }
        Ok((commit.outcome, commit.cursor))
    }
}
