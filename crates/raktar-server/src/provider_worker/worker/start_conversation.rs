use std::path::Path;

use raktar_host::StartProcess;
use raktar_launch::home_folder_from_env;
use raktar_messages::FailureItem;
use raktar_provider_acp::{AcpConnection, AcpError, SessionStart};

use super::super::config::CONVERSATION_RECORD_MAX_ATTEMPTS;
use super::super::data::{ConversationStatus, ProviderInput, WorkerStatus, map_capability_report};
use super::start_retry::is_fatal_connection_error;
use super::start_support::{
    StartStepKind, acp_options, can_open_new_after_load_error, failed_start, load_error_log_text,
    resolve_agent_program,
};
use super::state::failure;
use super::{
    AgentRuntime, MSG_CONVERSATION_RECORD_FAILED, MSG_WORKER_CLOSED, PendingConversationOpen,
    TAG_AGENT_START_FAILED, TAG_CONVERSATION_RECORD_FAILED, TAG_WORKER_CLOSED, WorkerActor,
};
use crate::command_task::ProviderInputReply;
use crate::host_link::{
    HostProcess, ScrubConfig, environment_variables, log_agent_start_error_output,
};

impl WorkerActor {
    pub(super) async fn ensure_agent(&mut self, folder: &str) -> Result<(), FailureItem> {
        let needs_restart = self
            .agent
            .as_ref()
            .is_some_and(|agent| !agent.initialized || agent.connection.is_transport_closed());
        if needs_restart && let Some(runtime) = self.agent.take() {
            self.close_runtime(runtime).await;
        }
        if self.agent.is_none() {
            self.open_agent(folder).await?;
        }
        Ok(())
    }

    async fn open_agent(&mut self, folder: &str) -> Result<(), FailureItem> {
        let resolved = resolve_agent_program(&self.provider, &self.config).await;
        let program = match resolved {
            Ok(program) => program,
            Err(failure_item) => return Err(self.fail_worker(failure_item)),
        };
        let request = StartProcess {
            program: program.clone(),
            arguments: self.provider.arguments.clone(),
            environment: environment_variables(&self.provider.environment),
            remove_environment: Vec::new(),
            working_folder: folder.to_string(),
        };
        let home = home_folder_from_env(|name| std::env::var_os(name)).ok();
        let home_text = home.as_deref().and_then(|path| path.to_str());
        let scrub = ScrubConfig::from_launch(
            &self.provider.environment,
            &self.provider.arguments,
            home_text,
        );
        let process = match HostProcess::start_with_scrub(
            &self.links,
            request,
            self.config.stop_grace_ms,
            scrub,
        )
        .await
        {
            Ok(process) => process,
            Err(message) => {
                return Err(self.fail_worker(failure(TAG_AGENT_START_FAILED, &message)));
            }
        };
        let runtime = self.open_agent_connection(process, program).await?;
        // Store the runtime before initialize so a cancel or close stops the process cleanly.
        self.pending_conversation_open = None;
        self.agent = Some(runtime);
        self.initialize_agent().await
    }

    async fn open_agent_connection(
        &mut self,
        mut process: HostProcess,
        program: String,
    ) -> Result<AgentRuntime, FailureItem> {
        let Some((writer, reader)) = process.take_io() else {
            process.stop().await;
            return Err(self.fail_worker(failure(
                TAG_AGENT_START_FAILED,
                "The agent process has no input or output.",
            )));
        };
        let options = acp_options(&self.config, program);
        let connection = match AcpConnection::open(writer, reader, options).await {
            Ok(connection) => connection,
            Err(error) => {
                let exit = process.exit_code();
                if let Some(excerpt) = process.take_error_output_excerpt() {
                    log_agent_start_error_output(
                        &self.provider.id,
                        error.tag(),
                        exit.flatten(),
                        &excerpt,
                    );
                }
                process.stop().await;
                return Err(self.fail_worker(failed_start(
                    StartStepKind::OpenConversation,
                    &error,
                    exit,
                )));
            }
        };
        Ok(AgentRuntime {
            process,
            connection,
            initialized: false,
            loaded_conversation: false,
        })
    }

    async fn initialize_agent(&mut self) -> Result<(), FailureItem> {
        let result = match self.agent.as_mut() {
            Some(agent) => agent.connection.initialize().await,
            None => return Err(self.fail_worker(failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED))),
        };
        match result {
            Ok(outcome) => {
                if let Some(agent) = self.agent.as_mut() {
                    agent.initialized = true;
                }
                self.record.capability_report = outcome.capabilities;
                self.record.status = WorkerStatus::Ready;
                self.record.last_error = None;
                self.publish_worker();
                Ok(())
            }
            Err(error) => {
                let exit = match self.agent.take() {
                    Some(runtime) => self.close_failed_start_runtime(runtime, error.tag()).await,
                    None => None,
                };
                Err(self.fail_worker(failed_start(StartStepKind::OpenConversation, &error, exit)))
            }
        }
    }

    pub(super) async fn ensure_conversation(
        &mut self,
        folder: &str,
        replace_existing: bool,
    ) -> Result<(), FailureItem> {
        let native_id = self.conversation.native_conversation_id.clone();
        let loaded = self
            .agent
            .as_ref()
            .is_some_and(|agent| agent.loaded_conversation);
        if loaded && (native_id.is_some() || self.pending_conversation_open.is_some()) {
            return Ok(());
        }
        let opens_new_worker = !self.conversation_open_attempted;
        self.conversation_open_attempted = true;
        match native_id {
            Some(native) => {
                self.reactivate_conversation(&native, folder, opens_new_worker, replace_existing)
                    .await
            }
            None => self.open_new_conversation(folder, replace_existing).await,
        }
    }

    async fn reactivate_conversation(
        &mut self,
        native: &str,
        folder: &str,
        opens_new_worker: bool,
        replace_existing: bool,
    ) -> Result<(), FailureItem> {
        let Some(agent) = self.agent.as_mut() else {
            return Err(failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED));
        };
        // Disable error output before the agent receives a session to load or resume.
        agent.process.disable_error_output();
        let result = agent
            .connection
            .reactivate_session_detailed(native, Path::new(folder), opens_new_worker)
            .await;
        match result {
            Ok(start) => {
                let native = start.native_conversation_id.clone();
                self.apply_session_ready(start, native);
                self.report_capabilities().await;
                Ok(())
            }
            Err(failure) => {
                let exit = self
                    .agent
                    .as_ref()
                    .and_then(|agent| agent.process.exit_code());
                let log_text = load_error_log_text(&failure.error, failure.agent_text.as_deref());
                let error = failure.error;
                self.log_conversation_load_failed(error.tag(), &log_text);
                if can_open_new_after_load_error(&error) {
                    self.open_new_conversation(folder, replace_existing).await
                } else {
                    let step = if opens_new_worker {
                        StartStepKind::OpenConversation
                    } else {
                        StartStepKind::ResumeConversation
                    };
                    self.handle_session_error(&error, step, exit).await
                }
            }
        }
    }

    async fn open_new_conversation(
        &mut self,
        folder: &str,
        replace_existing: bool,
    ) -> Result<(), FailureItem> {
        let Some(agent) = self.agent.as_mut() else {
            return Err(failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED));
        };
        let result = agent.connection.open_session(Path::new(folder)).await;
        match result {
            Ok(start) => {
                self.pending_conversation_open = Some(PendingConversationOpen {
                    native_conversation_id: start.native_conversation_id.clone(),
                    capability_report: Some(map_capability_report(&start.capabilities)),
                    replace_existing,
                });
                self.apply_pending_session_ready(start);
                Ok(())
            }
            Err(error) => {
                let exit = self
                    .agent
                    .as_ref()
                    .and_then(|agent| agent.process.exit_code());
                self.handle_session_error(&error, StartStepKind::OpenConversation, exit)
                    .await
            }
        }
    }

    pub(super) async fn commit_pending_conversation(
        &mut self,
        run_id: &str,
    ) -> Result<(), FailureItem> {
        let Some(pending) = self.pending_conversation_open.clone() else {
            return Ok(());
        };
        let reply = self
            .send_provider_input_bounded(
                ProviderInput::ConversationOpened {
                    thread_id: self.thread_id.clone(),
                    run_id: run_id.to_string(),
                    native_conversation_id: pending.native_conversation_id.clone(),
                    capability_report: pending.capability_report,
                    replace_existing: pending.replace_existing,
                },
                CONVERSATION_RECORD_MAX_ATTEMPTS,
            )
            .await;
        self.pending_conversation_open = None;
        if reply != ProviderInputReply::Accepted {
            if let Some(agent) = self.agent.as_mut() {
                agent.loaded_conversation = false;
            }
            self.conversation.status = ConversationStatus::Error;
            self.publish_conversation();
            return Err(failure(
                TAG_CONVERSATION_RECORD_FAILED,
                MSG_CONVERSATION_RECORD_FAILED,
            ));
        }
        self.conversation.native_conversation_id = Some(pending.native_conversation_id);
        self.conversation.status = ConversationStatus::Idle;
        self.publish_conversation();
        Ok(())
    }

    async fn report_capabilities(&self) {
        self.send_provider_input(ProviderInput::CapabilitiesReported {
            thread_id: self.thread_id.clone(),
            capability_report: map_capability_report(&self.record.capability_report),
        })
        .await;
    }

    fn apply_pending_session_ready(&mut self, start: SessionStart) {
        if let Some(agent) = self.agent.as_mut() {
            agent.loaded_conversation = true;
        }
        self.record.capability_report = start.capabilities;
        self.record.last_error = None;
        if self.record.status == WorkerStatus::Ready {
            self.publish_worker();
        }
        self.conversation.status = ConversationStatus::Idle;
        self.publish_conversation();
    }

    fn apply_session_ready(&mut self, start: SessionStart, native: String) {
        self.pending_conversation_open = None;
        self.conversation.native_conversation_id = Some(native);
        self.apply_pending_session_ready(start);
    }

    async fn handle_session_error(
        &mut self,
        error: &AcpError,
        step: StartStepKind,
        exit: Option<Option<i32>>,
    ) -> Result<(), FailureItem> {
        self.conversation.status = ConversationStatus::Error;
        self.publish_conversation();
        if is_fatal_connection_error(error) {
            let exit = match self.agent.take() {
                Some(runtime) => self.close_failed_start_runtime(runtime, error.tag()).await,
                None => exit,
            };
            let failure_item = failed_start(step, error, exit);
            return Err(self.fail_worker(failure_item));
        }
        if let Some(agent) = self.agent.as_ref()
            && let Some(excerpt) = agent.process.take_error_output_excerpt()
        {
            log_agent_start_error_output(
                &self.provider.id,
                error.tag(),
                agent.process.exit_code().flatten(),
                &excerpt,
            );
        }
        Err(failed_start(step, error, exit))
    }
}
