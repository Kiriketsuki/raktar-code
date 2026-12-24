use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    AgentCapabilities, AuthMethod, CancelNotification, ConfigOptionUpdate, DeleteSessionRequest,
    DeleteSessionResponse, Implementation, InitializeRequest, InitializeResponse,
    LoadSessionRequest, LoadSessionResponse, NewSessionRequest, NewSessionResponse, PromptRequest,
    RequestPermissionOutcome, RequestPermissionRequest, ResumeSessionRequest,
    ResumeSessionResponse, SessionCapabilities, SessionConfigOption, SessionConfigOptionCategory,
    SessionConfigSelectOption, SessionConfigSelectOptions, SessionDeleteCapabilities,
    SessionForkCapabilities, SessionMode, SessionModeState, SessionNotification,
    SessionResumeCapabilities, SessionUpdate, SetSessionConfigOptionRequest, SetSessionModeRequest,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Agent, ByteStreams, Client, Error, Result};
use futures::channel::oneshot;

use super::timeout::{TEST_TIMEOUT, TestTimeout, block_on_with_limit};
use super::transport::{PipeEnd, memory_pipe};
use super::turn::{self, script_prompt, script_set_config, script_set_mode};

const CLOSED_PIPE_ERROR: &str = "memory pipe closed";

pub struct ScriptOptions {
    pub agent_name: String,
    pub agent_version: String,
    pub load_session: bool,
    pub resume: bool,
    pub fork: bool,
    pub delete: bool,
    pub auth_methods: Vec<AuthMethod>,
    pub require_sign_in: bool,
    pub new_session_id: String,
    pub config_options: Option<Vec<SessionConfigOption>>,
    pub config_reply_options: Option<Vec<SessionConfigOption>>,
    pub post_new_session_config: Option<Vec<SessionConfigOption>>,
    pub pre_new_session_updates: Vec<SessionUpdate>,
    pub pre_new_session_events: Vec<(String, SessionUpdate)>,
    pub post_new_session_updates: Vec<(Duration, SessionUpdate)>,
    pub post_new_session_events: Vec<(Duration, String, SessionUpdate)>,
    pub modes: Option<SessionModeState>,
    pub replay_updates: Vec<SessionUpdate>,
    pub pre_load_events: Vec<(String, SessionUpdate)>,
    pub post_load_events: Vec<(String, SessionUpdate)>,
    pub pre_resume_events: Vec<(String, SessionUpdate)>,
    pub post_resume_events: Vec<(String, SessionUpdate)>,
    pub load_failures: usize,
    pub pre_set_config_events: Vec<(String, SessionUpdate)>,
    pub post_set_config_events: Vec<(String, SessionUpdate)>,
    pub pre_set_mode_events: Vec<(String, SessionUpdate)>,
    pub fail_set_mode: bool,
    pub turn: turn::TurnScript,
}

impl Default for ScriptOptions {
    fn default() -> Self {
        Self {
            agent_name: "scripted-agent".to_owned(),
            agent_version: "1.0.0".to_owned(),
            load_session: false,
            resume: false,
            fork: false,
            delete: false,
            auth_methods: Vec::new(),
            require_sign_in: false,
            new_session_id: "scripted-session".to_owned(),
            config_options: None,
            config_reply_options: None,
            post_new_session_config: None,
            pre_new_session_updates: Vec::new(),
            pre_new_session_events: Vec::new(),
            post_new_session_updates: Vec::new(),
            post_new_session_events: Vec::new(),
            modes: None,
            replay_updates: Vec::new(),
            pre_load_events: Vec::new(),
            post_load_events: Vec::new(),
            pre_resume_events: Vec::new(),
            post_resume_events: Vec::new(),
            load_failures: 0,
            pre_set_config_events: Vec::new(),
            post_set_config_events: Vec::new(),
            pre_set_mode_events: Vec::new(),
            fail_set_mode: false,
            turn: turn::TurnScript::default(),
        }
    }
}

#[derive(Default)]
pub struct ScriptLog {
    pub initialize_requests: Vec<InitializeRequest>,
    pub new_session_requests: Vec<NewSessionRequest>,
    pub load_requests: Vec<LoadSessionRequest>,
    pub resume_requests: Vec<ResumeSessionRequest>,
    pub delete_requests: Vec<DeleteSessionRequest>,
    pub set_config_requests: Vec<SetSessionConfigOptionRequest>,
    pub set_mode_requests: Vec<SetSessionModeRequest>,
    pub prompt_requests: Vec<PromptRequest>,
    pub request_order: Vec<&'static str>,
    pub permission_requests: Vec<RequestPermissionRequest>,
    pub permission_outcomes: Vec<RequestPermissionOutcome>,
    pub cancel_notifications: usize,
    pub agent_config_options: Option<Vec<SessionConfigOption>>,
    pub agent_modes: Option<SessionModeState>,
    pub(crate) cancel_sender: Option<oneshot::Sender<()>>,
    pub(crate) ignore_cancel: bool,
}

pub type SharedLog = Arc<Mutex<ScriptLog>>;

pub async fn run_scripted_agent(
    peer: PipeEnd,
    options: ScriptOptions,
    log: SharedLog,
) -> Result<()> {
    let shared = Arc::new((options, log));
    let init = Arc::clone(&shared);
    let new = Arc::clone(&shared);
    let load = Arc::clone(&shared);
    let resume = Arc::clone(&shared);
    let delete = Arc::clone(&shared);
    let config = Arc::clone(&shared);
    let mode = Arc::clone(&shared);
    let prompt = Arc::clone(&shared);
    let cancel = shared;

    Agent
        .v1()
        .name("raktar-scripted-agent")
        .on_receive_request(
            async move |request: InitializeRequest, responder, _cx| {
                script_initialize(request, responder, &init.0, &init.1)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: NewSessionRequest, responder, cx| {
                script_new_session(request, responder, cx, &new.0, &new.1)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: LoadSessionRequest, responder, cx| {
                script_load(request, responder, &load.0, &load.1, cx)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: ResumeSessionRequest, responder, cx| {
                script_resume(request, responder, cx, &resume.0, &resume.1)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: DeleteSessionRequest, responder, _cx| {
                script_delete(request, responder, &delete.0, &delete.1)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: SetSessionConfigOptionRequest, responder, cx| {
                script_set_config(request, responder, cx, &config.0, &config.1)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: SetSessionModeRequest, responder, cx| {
                script_set_mode(request, responder, cx, &mode.0, &mode.1)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: PromptRequest, responder, cx| {
                script_prompt(request, responder, cx, &prompt.0, &prompt.1)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_notification(
            async move |_cancel: CancelNotification, _cx| {
                let mut log = cancel.1.lock().expect("script log lock");
                log.cancel_notifications += 1;
                if !log.ignore_cancel
                    && let Some(sender) = log.cancel_sender.take()
                {
                    // The prompt task may have already stopped waiting.
                    let _ = sender.send(());
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_to(ByteStreams::new(peer.writer, peer.reader))
        .await
}

fn script_initialize(
    request: InitializeRequest,
    responder: Responder<InitializeResponse>,
    options: &ScriptOptions,
    log: &SharedLog,
) -> Result<()> {
    log.lock()
        .expect("script log lock")
        .initialize_requests
        .push(request.clone());
    let mut session = SessionCapabilities::new();
    if options.delete {
        session = session.delete(SessionDeleteCapabilities::new());
    }
    if options.resume {
        session = session.resume(SessionResumeCapabilities::new());
    }
    if options.fork {
        session = session.fork(SessionForkCapabilities::new());
    }
    let capabilities = AgentCapabilities::new()
        .load_session(options.load_session)
        .session_capabilities(session);
    responder.respond(
        InitializeResponse::new(request.protocol_version)
            .agent_capabilities(capabilities)
            .auth_methods(options.auth_methods.clone())
            .agent_info(Implementation::new(
                options.agent_name.clone(),
                options.agent_version.clone(),
            )),
    )
}

fn script_new_session(
    request: NewSessionRequest,
    responder: Responder<NewSessionResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
    log: &SharedLog,
) -> Result<()> {
    log.lock()
        .expect("script log lock")
        .new_session_requests
        .push(request);
    let config_options = options.config_options.clone();
    let modes = options.modes.clone();
    if options.require_sign_in {
        return responder.respond_with_error(Error::auth_required());
    }
    for update in &options.pre_new_session_updates {
        record_config_update(log, update);
        cx.send_notification(SessionNotification::new(
            options.new_session_id.clone(),
            update.clone(),
        ))?;
    }
    for (session_id, update) in &options.pre_new_session_events {
        if session_id == &options.new_session_id {
            record_config_update(log, update);
        }
        cx.send_notification(SessionNotification::new(session_id.clone(), update.clone()))?;
    }
    responder.respond(
        NewSessionResponse::new(options.new_session_id.clone())
            .config_options(config_options)
            .modes(modes),
    )?;
    if let Some(update) = &options.post_new_session_config {
        let notification = SessionNotification::new(
            options.new_session_id.clone(),
            SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(update.clone())),
        );
        cx.send_notification(notification)?;
    }
    let mut events: Vec<(Duration, String, SessionUpdate)> = options
        .post_new_session_updates
        .iter()
        .map(|(delay, update)| (*delay, options.new_session_id.clone(), update.clone()))
        .collect();
    events.extend(options.post_new_session_events.iter().cloned());
    schedule_post_new_session_updates(cx, events, log)?;
    Ok(())
}

fn schedule_post_new_session_updates(
    cx: ConnectionTo<Client>,
    updates: Vec<(Duration, String, SessionUpdate)>,
    log: &SharedLog,
) -> Result<()> {
    if updates.is_empty() {
        return Ok(());
    }
    let task_cx = cx.clone();
    let task_log = Arc::clone(log);
    cx.spawn(async move {
        let mut at = Duration::ZERO;
        for (delay, session_id, update) in updates {
            if delay > at {
                super::turn::wait_delay(delay - at).await?;
                at = delay;
            }
            if let SessionUpdate::ConfigOptionUpdate(update) = &update {
                task_log
                    .lock()
                    .expect("script log lock")
                    .agent_config_options = Some(update.config_options.clone());
            }
            task_cx.send_notification(SessionNotification::new(session_id.clone(), update))?;
        }
        Ok::<(), Error>(())
    })
}

fn record_config_update(log: &SharedLog, update: &SessionUpdate) {
    if let SessionUpdate::ConfigOptionUpdate(update) = update {
        log.lock().expect("script log lock").agent_config_options =
            Some(update.config_options.clone());
    }
}

fn script_load(
    request: LoadSessionRequest,
    responder: Responder<LoadSessionResponse>,
    options: &ScriptOptions,
    log: &SharedLog,
    cx: ConnectionTo<Client>,
) -> Result<()> {
    if !options.load_session {
        return responder.respond_with_error(Error::method_not_found());
    }
    let session_id = request.session_id.clone();
    let attempt = {
        let mut log = log.lock().expect("script log lock");
        log.load_requests.push(request);
        log.load_requests.len()
    };
    let config_options = options.config_options.clone();
    let modes = options.modes.clone();
    for (update_session_id, update) in &options.pre_load_events {
        cx.send_notification(SessionNotification::new(
            update_session_id.clone(),
            update.clone(),
        ))?;
    }
    if attempt <= options.load_failures {
        return responder.respond_with_error(Error::new(
            agent_client_protocol::ErrorCode::INTERNAL_ERROR,
            "scripted load failure",
        ));
    }
    if options.require_sign_in {
        return responder.respond_with_error(Error::auth_required());
    }
    for update in &options.replay_updates {
        cx.send_notification(SessionNotification::new(session_id.clone(), update.clone()))?;
    }
    responder.respond(
        LoadSessionResponse::new()
            .config_options(config_options)
            .modes(modes),
    )?;
    for (session_id, update) in &options.post_load_events {
        cx.send_notification(SessionNotification::new(session_id.clone(), update.clone()))?;
    }
    Ok(())
}

fn script_resume(
    request: ResumeSessionRequest,
    responder: Responder<ResumeSessionResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
    log: &SharedLog,
) -> Result<()> {
    if !options.resume {
        return responder.respond_with_error(Error::method_not_found());
    }
    log.lock()
        .expect("script log lock")
        .resume_requests
        .push(request);
    let config_options = options.config_options.clone();
    let modes = options.modes.clone();
    if options.require_sign_in {
        return responder.respond_with_error(Error::auth_required());
    }
    for (session_id, update) in &options.pre_resume_events {
        cx.send_notification(SessionNotification::new(session_id.clone(), update.clone()))?;
    }
    responder.respond(
        ResumeSessionResponse::new()
            .config_options(config_options)
            .modes(modes),
    )?;
    for (session_id, update) in &options.post_resume_events {
        cx.send_notification(SessionNotification::new(session_id.clone(), update.clone()))?;
    }
    Ok(())
}

fn script_delete(
    request: DeleteSessionRequest,
    responder: Responder<DeleteSessionResponse>,
    options: &ScriptOptions,
    log: &SharedLog,
) -> Result<()> {
    if !options.delete {
        return responder.respond_with_error(Error::method_not_found());
    }
    log.lock()
        .expect("script log lock")
        .delete_requests
        .push(request);
    responder.respond(DeleteSessionResponse::new())
}

pub fn flat_model_options(
    current: &str,
    models: &[(&str, &str)],
) -> Option<Vec<SessionConfigOption>> {
    use agent_client_protocol::v1::schema::{
        SessionConfigOptionCategory, SessionConfigSelectOption, SessionConfigSelectOptions,
    };
    let options = models
        .iter()
        .map(|(id, name)| SessionConfigSelectOption::new((*id).to_owned(), *name))
        .collect::<Vec<_>>();
    Some(vec![
        SessionConfigOption::select(
            "model",
            "Model",
            current.to_owned(),
            SessionConfigSelectOptions::Ungrouped(options),
        )
        .category(SessionConfigOptionCategory::Model),
    ])
}

pub fn mode_state(current: &str, modes: &[(&str, &str)]) -> SessionModeState {
    SessionModeState::new(
        current.to_owned(),
        modes
            .iter()
            .map(|(id, name)| SessionMode::new((*id).to_owned(), *name))
            .collect(),
    )
}

pub fn mode_config_option(current: &str, modes: &[(&str, &str)]) -> SessionConfigOption {
    let choices = modes
        .iter()
        .map(|(id, name)| SessionConfigSelectOption::new((*id).to_owned(), *name))
        .collect();
    SessionConfigOption::select(
        "mode",
        "Mode",
        current.to_owned(),
        SessionConfigSelectOptions::Ungrouped(choices),
    )
    .category(SessionConfigOptionCategory::Mode)
}

pub fn config_with_mode(
    base: Option<Vec<SessionConfigOption>>,
    current: &str,
    modes: &[(&str, &str)],
) -> Option<Vec<SessionConfigOption>> {
    let mut options = base.unwrap_or_default();
    options.push(mode_config_option(current, modes));
    Some(options)
}

pub type ModelChoice<'a> = (&'a str, &'a str);
pub type ModelGroup<'a> = (&'a str, &'a str, &'a [ModelChoice<'a>]);

pub fn grouped_model_options(
    current: &str,
    groups: &[ModelGroup<'_>],
) -> Option<Vec<SessionConfigOption>> {
    use agent_client_protocol::v1::schema::{
        SessionConfigOptionCategory, SessionConfigSelectGroup, SessionConfigSelectOption,
        SessionConfigSelectOptions,
    };
    let groups = groups
        .iter()
        .map(|(group_id, group_name, models)| {
            let options = models
                .iter()
                .map(|(id, name)| SessionConfigSelectOption::new((*id).to_owned(), *name))
                .collect::<Vec<_>>();
            SessionConfigSelectGroup::new((*group_id).to_owned(), *group_name, options)
        })
        .collect::<Vec<_>>();
    Some(vec![
        SessionConfigOption::select(
            "model",
            "Model",
            current.to_owned(),
            SessionConfigSelectOptions::Grouped(groups),
        )
        .category(SessionConfigOptionCategory::Model),
    ])
}

pub fn run_scripted_scenario<F, T>(
    options: ScriptOptions,
    acp_options: raktar_provider_acp::AcpOptions,
    body: F,
) -> (T, SharedLog)
where
    F: AsyncFnOnce(Result<raktar_provider_acp::AcpConnection, raktar_provider_acp::AcpError>) -> T,
{
    match run_scripted_scenario_with_limit(options, acp_options, TEST_TIMEOUT, false, body) {
        Ok(result) => result,
        Err(TestTimeout) => panic!("test timed out after {TEST_TIMEOUT:?}"),
    }
}

pub fn run_scripted_scenario_with_limit<F, T>(
    options: ScriptOptions,
    acp_options: raktar_provider_acp::AcpOptions,
    limit: Duration,
    allow_closed_pipe: bool,
    body: F,
) -> Result<(T, SharedLog), TestTimeout>
where
    F: AsyncFnOnce(Result<raktar_provider_acp::AcpConnection, raktar_provider_acp::AcpError>) -> T,
{
    let (client_pipe, agent_pipe) = memory_pipe();
    let initial_log = ScriptLog {
        agent_config_options: options.config_options.clone(),
        agent_modes: options.modes.clone(),
        ..ScriptLog::default()
    };
    let log: SharedLog = Arc::new(Mutex::new(initial_log));
    let agent_log = Arc::clone(&log);
    let agent_future = run_scripted_agent(agent_pipe, options, agent_log);
    let body_future = async move {
        let connection = raktar_provider_acp::AcpConnection::open(
            client_pipe.writer,
            client_pipe.reader,
            acp_options,
        )
        .await;
        body(connection).await
    };
    let (agent_result, body_result) =
        block_on_with_limit(futures::future::join(agent_future, body_future), limit)?;
    if let Err(error) = agent_result
        && !(allow_closed_pipe && error.to_string().contains(CLOSED_PIPE_ERROR))
    {
        panic!("scripted agent connection failed: {error}");
    }
    Ok((body_result, log))
}
