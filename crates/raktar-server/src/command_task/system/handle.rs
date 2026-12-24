use raktar_core::binding_rules::BindingRule;
use raktar_core::{
    DecisionState, DeliveryChoice, LOCAL_PROVIDER_ID, RecordProviderCheck, StartupReportRecord,
    trim_white_space,
};
use raktar_messages::{LocalAgentSettings, ProviderRecord};
#[cfg(feature = "test-support")]
use raktar_store::{ActionRecord, CommitResult};
use raktar_store::{EventFilter, StoredEvent, TargetKind};
use raktar_wire::{
    CREATE_THREAD, DELETE_THREAD, KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE, PROJECT_CREATE,
    RENAME_THREAD, RETIRE_THREAD, SERVER_SETTINGS_RESET, SERVER_SETTINGS_SAVE,
};
use tokio::sync::{broadcast, oneshot};

use super::super::run_commands::{RunAction, RunCommandRequest};
use super::super::thread_commands::{derived_thread_id, thread_create_reply};
use super::super::types::{
    CommandError, CommandPayload, CommandReply, CommandRequest, CreateThreadInput,
    FirstMessageInput, FollowUpResult, LiveEvent, ProviderInputReply, RunCommandReply,
    SettingsSaveOutcome, ThreadCreateReply,
};
use super::{CommandHandle, CommandMessage};
use crate::provider_worker::ProviderInput;
use crate::store_task::StoreHandle;

impl CommandHandle {
    pub(crate) fn store_handle(&self) -> StoreHandle {
        self.store.clone()
    }

    pub async fn save_server_settings(
        &self,
        command_id: &str,
        display_name: Option<&str>,
    ) -> Result<CommandReply, CommandError> {
        let request = self.environment_request(
            command_id,
            SERVER_SETTINGS_SAVE,
            CommandPayload::SaveServerSettings {
                display_name: display_name.map(str::to_string),
            },
        );
        self.submit(request).await
    }

    pub async fn reset_server_settings(
        &self,
        command_id: &str,
    ) -> Result<CommandReply, CommandError> {
        let request = self.environment_request(
            command_id,
            SERVER_SETTINGS_RESET,
            CommandPayload::ResetServerSettings,
        );
        self.submit(request).await
    }

    pub async fn save_keyboard_binding(
        &self,
        command_id: &str,
        binding: BindingRule,
        replaced_binding: Option<BindingRule>,
    ) -> Result<CommandReply, CommandError> {
        let request = self.environment_request(
            command_id,
            KEYBOARD_BINDING_SAVE,
            CommandPayload::SaveBindingRule {
                binding,
                replaced_binding,
            },
        );
        self.submit(request).await
    }

    pub async fn reset_keyboard_binding(
        &self,
        command_id: &str,
        default_binding: BindingRule,
        replaced_binding: BindingRule,
    ) -> Result<CommandReply, CommandError> {
        let request = self.environment_request(
            command_id,
            KEYBOARD_BINDING_RESET,
            CommandPayload::ResetBindingRule {
                default_binding,
                replaced_binding,
            },
        );
        self.submit(request).await
    }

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
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    pub async fn record_provider_check(
        &self,
        mut input: RecordProviderCheck,
    ) -> Result<ProviderRecord, CommandError> {
        input.stream = super::super::task_loop::environment_stream(&self.environment_target.id);
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::RecordProviderCheck { input, reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    pub async fn record_startup_report(
        &self,
        report: StartupReportRecord,
    ) -> Result<StartupReportRecord, CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::RecordStartupReport { report, reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    pub async fn create_project(
        &self,
        command_id: &str,
        project_id: &str,
        title: &str,
        workspace_root: &str,
        create_folder: bool,
    ) -> Result<CommandReply, CommandError> {
        let request = CommandRequest {
            command_id: command_id.to_string(),
            command_name: PROJECT_CREATE.to_string(),
            target_kind: TargetKind::Project,
            target: project_id.to_string(),
            payload: CommandPayload::CreateProject {
                title: title.to_string(),
                workspace_root: workspace_root.to_string(),
                create_folder,
            },
        };
        self.submit(request).await
    }

    pub async fn create_thread(
        &self,
        input: CreateThreadInput<'_>,
    ) -> Result<ThreadCreateReply, CommandError> {
        let thread_id = match input.thread_id {
            Some(thread_id) => trim_white_space(thread_id).to_string(),
            None => derived_thread_id(input.command_id),
        };
        let request = create_thread_request(&input, thread_id, None);
        let reply = self.submit(request).await?;
        thread_create_reply(reply)
    }

    pub(crate) async fn create_thread_with_first_message(
        &self,
        input: CreateThreadInput<'_>,
        message_id: Option<&str>,
        text: &str,
    ) -> Result<ThreadCreateReply, CommandError> {
        let thread_id = match input.thread_id {
            Some(thread_id) => trim_white_space(thread_id).to_string(),
            None => derived_thread_id(input.command_id),
        };
        let first_message = FirstMessageInput {
            message_id: message_id.map(str::to_string),
            text: text.to_string(),
        };
        let request = create_thread_request(&input, thread_id, Some(first_message));
        let reply = self.submit(request).await?;
        thread_create_reply(reply)
    }

    pub async fn rename_thread(
        &self,
        command_id: &str,
        thread_id: &str,
        title: &str,
    ) -> Result<CommandReply, CommandError> {
        let request = self.thread_request(
            command_id,
            RENAME_THREAD,
            thread_id,
            CommandPayload::RenameThread {
                title: title.to_string(),
            },
        );
        self.submit(request).await
    }

    pub async fn delete_thread(
        &self,
        command_id: &str,
        thread_id: &str,
    ) -> Result<CommandReply, CommandError> {
        let request = self.thread_request(
            command_id,
            DELETE_THREAD,
            thread_id,
            CommandPayload::DeleteThread,
        );
        self.submit(request).await
    }

    pub async fn retire_thread(
        &self,
        command_id: &str,
        thread_id: &str,
    ) -> Result<CommandReply, CommandError> {
        let request = self.thread_request(
            command_id,
            RETIRE_THREAD,
            thread_id,
            CommandPayload::RetireThread,
        );
        self.submit(request).await
    }

    pub async fn visit_thread(
        &self,
        command_id: &str,
        thread_id: &str,
        visit_time: &str,
    ) -> Result<CommandReply, CommandError> {
        let request = self.thread_request(
            command_id,
            raktar_wire::VISIT_THREAD,
            thread_id,
            CommandPayload::VisitThread {
                visit_time: visit_time.to_string(),
            },
        );
        self.submit(request).await
    }

    pub async fn mark_thread_unread(
        &self,
        command_id: &str,
        thread_id: &str,
    ) -> Result<CommandReply, CommandError> {
        let request = self.thread_request(
            command_id,
            raktar_wire::MARK_THREAD_UNREAD,
            thread_id,
            CommandPayload::MarkThreadUnread,
        );
        self.submit(request).await
    }

    pub async fn send_message(
        &self,
        command_id: &str,
        thread_id: &str,
        message_id: &str,
        text: &str,
        delivery: DeliveryChoice,
    ) -> Result<RunCommandReply, CommandError> {
        let request = RunCommandRequest {
            command_id: command_id.to_string(),
            command_name: raktar_wire::SEND_MESSAGE.to_string(),
            thread_id: trim_white_space(thread_id).to_string(),
            action: RunAction::SendMessage {
                message_id: message_id.to_string(),
                text: text.to_string(),
                delivery,
            },
        };
        self.submit_run(request).await
    }

    pub async fn stop_thread(
        &self,
        command_id: &str,
        thread_id: &str,
    ) -> Result<RunCommandReply, CommandError> {
        let request = RunCommandRequest {
            command_id: command_id.to_string(),
            command_name: raktar_wire::STOP_THREAD.to_string(),
            thread_id: trim_white_space(thread_id).to_string(),
            action: RunAction::StopThread,
        };
        self.submit_run(request).await
    }

    pub(in crate::command_task) async fn submit_run(
        &self,
        request: RunCommandRequest,
    ) -> Result<RunCommandReply, CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::SubmitRun { request, reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    pub(crate) async fn submit_provider_input(
        &self,
        input: ProviderInput,
    ) -> Result<ProviderInputReply, CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::ProviderInput { input, reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)
    }

    pub(in crate::command_task) fn thread_request(
        &self,
        command_id: &str,
        command_name: &str,
        thread_id: &str,
        payload: CommandPayload,
    ) -> CommandRequest {
        CommandRequest {
            command_id: command_id.to_string(),
            command_name: command_name.to_string(),
            target_kind: TargetKind::Thread,
            target: trim_white_space(thread_id).to_string(),
            payload,
        }
    }

    fn environment_request(
        &self,
        command_id: &str,
        command_name: &str,
        payload: CommandPayload,
    ) -> CommandRequest {
        CommandRequest {
            command_id: command_id.to_string(),
            command_name: command_name.to_string(),
            target_kind: self.environment_target.kind,
            target: self.environment_target.id.clone(),
            payload,
        }
    }

    pub async fn submit(&self, request: CommandRequest) -> Result<CommandReply, CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::Submit { request, reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    pub async fn submit_follow_up_result(
        &self,
        result: FollowUpResult,
    ) -> Result<(), CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::FollowUpResult { result, reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)
    }

    #[cfg(feature = "test-support")]
    /// Seed an in-flight turn without a stored command for worker tests.
    pub async fn seed_test_turn(
        &self,
        thread_id: &str,
        run_id: &str,
        attempt_id: &str,
    ) -> Result<(), CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::SeedTestTurn {
                thread_id: thread_id.to_string(),
                run_id: run_id.to_string(),
                attempt_id: attempt_id.to_string(),
                reply,
            })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    #[cfg(feature = "test-support")]
    /// Seed a pending approval request with no live answer path for refusal tests.
    pub async fn seed_test_unavailable_request(
        &self,
        thread_id: &str,
        request_id: &str,
    ) -> Result<(), CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::SeedTestUnavailableRequest {
                thread_id: thread_id.to_string(),
                request_id: request_id.to_string(),
                reply,
            })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    #[cfg(feature = "test-support")]
    /// End a seeded turn in the decision state for a refused worker input test.
    pub async fn finish_test_turn(
        &self,
        run_id: &str,
        attempt_id: &str,
    ) -> Result<(), CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::FinishTestTurn {
                run_id: run_id.to_string(),
                attempt_id: attempt_id.to_string(),
                reply,
            })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    #[cfg(feature = "test-support")]
    pub async fn commit_test_action_batch(
        &self,
        command_id: &str,
        thread_id: &str,
        actions: Vec<ActionRecord>,
    ) -> Result<CommitResult, CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::CommitTestActions {
                command_id: command_id.to_string(),
                thread_id: thread_id.to_string(),
                actions,
                reply,
            })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    pub fn subscribe(&self) -> broadcast::Receiver<LiveEvent> {
        self.live.subscribe()
    }

    #[cfg(feature = "test-support")]
    /// Publish one live event for the socket lag tests.
    pub fn broadcast_live_for_test(&self, live: LiveEvent) -> bool {
        self.live.send(live).is_ok()
    }

    pub async fn latest_sequence(&self) -> Result<i64, crate::store_task::StoreTaskError> {
        self.store.latest_sequence().await
    }

    pub async fn read_events(
        &self,
        filter: EventFilter,
    ) -> Result<Vec<StoredEvent>, crate::store_task::StoreTaskError> {
        self.store.read_events(filter).await
    }

    pub async fn decision_state(&self) -> Result<DecisionState, CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::DecisionState { reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)
    }
}

fn create_thread_request(
    input: &CreateThreadInput<'_>,
    thread_id: String,
    first_message: Option<FirstMessageInput>,
) -> CommandRequest {
    CommandRequest {
        command_id: input.command_id.to_string(),
        command_name: CREATE_THREAD.to_string(),
        target_kind: TargetKind::Thread,
        target: thread_id,
        payload: CommandPayload::CreateThread {
            project_id: input.project_id.to_string(),
            title: input.title.to_string(),
            provider: input.provider.to_string(),
            model: input.model.to_string(),
            permission_mode: input.permission_mode.to_string(),
            work_style: input.work_style.to_string(),
            first_message,
        },
    }
}
