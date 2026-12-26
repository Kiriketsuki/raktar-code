mod by_hand;
mod child_proc;
mod options;
mod options_parse_extra;
mod options_parse_stderr;
mod options_parse_values;
mod permissions;
mod plan_scripts;
mod prompt_error;
mod real_shape;
mod session_calls;
mod stderr_script;
mod stream_scripts;
mod transport_faults;
mod turn_scripts;
mod two_approvals;
mod updates;

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    AgentCapabilities, AuthMethod, AuthMethodAgent, CancelNotification, CloseSessionRequest,
    ConfigOptionUpdate, DeleteSessionRequest, Implementation, InitializeRequest,
    InitializeResponse, LoadSessionRequest, NewSessionRequest, NewSessionResponse, PromptRequest,
    PromptResponse, ResumeSessionRequest, SessionCapabilities, SessionCloseCapabilities,
    SessionDeleteCapabilities, SessionForkCapabilities, SessionNotification,
    SessionResumeCapabilities, SessionUpdate, SetSessionConfigOptionRequest, SetSessionModeRequest,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Agent, Client, ConnectTo, Error, ErrorCode, Result, Stdio};

use options::{ScriptOptions, TurnScript};
use session_calls::{
    append_line, handle_close_session, handle_delete_session, handle_load_session,
    handle_resume_session, handle_set_config, handle_set_mode, record_prompt_markers,
    wait_for_handshake, wait_for_prompt, wait_for_session_call,
};
use turn_scripts::{dispatch_turn_script, handle_exit_permission_prompt, handle_exit_prompt};
pub(crate) use updates::{log_request, message_chunk, send_updates};

const SESSION_ID: &str = "scripted-session";
static SESSION_ID_VALUE: OnceLock<String> = OnceLock::new();
const TOOL_CALL_ID: &str = "scripted-tool";
const ALLOW_OPTION_ID: &str = "allow-once";
const REJECT_OPTION_ID: &str = "reject-once";
const SIGN_IN_METHOD_ID: &str = "sign-in";
const ENV_MISMATCH_MESSAGE: &str = "scripted environment mismatch";
const SIGN_IN_EXIT_DELAY: Duration = Duration::from_millis(50);
const AGENT_STACK_SIZE: usize = 8 * 1024 * 1024;

pub(crate) static CANCEL_RECEIVED: AtomicBool = AtomicBool::new(false);
static PROMPT_COUNT: AtomicUsize = AtomicUsize::new(0);

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if child_proc::is_sleep_child_mode(&args) {
        return child_proc::run_sleep_child();
    }
    let options =
        ScriptOptions::from_args(args).map_err(|message| Error::invalid_params().data(message))?;
    let _ = SESSION_ID_VALUE.set(
        options
            .session_id
            .clone()
            .unwrap_or_else(|| SESSION_ID.to_owned()),
    );
    if let Some(path) = &options.run_counter {
        append_line(path, "run\n")
            .map_err(|_| Error::invalid_params().data("run counter failed"))?;
    }
    if let Some(path) = &options.pid_file {
        write_pid_file(path).map_err(|_| Error::invalid_params().data("pid file failed"))?;
    }
    stderr_script::maybe_fail_on_start(&options)?;
    stderr_script::maybe_flood_stderr(&options)?;
    run_agent(options)
}

fn run_agent(options: ScriptOptions) -> Result<()> {
    std::thread::Builder::new()
        .stack_size(AGENT_STACK_SIZE)
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| Error::invalid_params().data("runtime start failed"))?;
            runtime.block_on(async move {
                let ignore_stop = options.ignore_stop;
                let disconnect_marker = options.disconnect_marker.clone();
                #[cfg(unix)]
                let _terminate = options
                    .install_ignore_stop_handler()
                    .map_err(|_| Error::invalid_params().data("signal handler failed"))?;
                let result = build_agent(options).connect_to(Stdio::new()).await;
                if let Some(path) = disconnect_marker.as_deref()
                    && std::fs::write(path, b"disconnected").is_err()
                {
                    return Err(Error::invalid_params().data("disconnect marker failed"));
                }
                if ignore_stop || transport_faults::should_hold_after_disconnect() {
                    child_proc::hold_ignoring_stop().await;
                }
                result
            })
        })
        .map_err(|_| Error::invalid_params().data("agent thread start failed"))?
        .join()
        .map_err(|_| Error::invalid_params().data("agent thread ended"))?
}

fn write_pid_file(path: &str) -> Result<(), std::io::Error> {
    std::fs::write(path, std::process::id().to_string())
}

fn current_session_id() -> &'static str {
    SESSION_ID_VALUE
        .get()
        .map(String::as_str)
        .unwrap_or(SESSION_ID)
}

macro_rules! on_requests {
    ($builder:expr, $options:expr, $(($request:ty => $handler:ident)),+ $(,)?) => {{
        let builder = $builder;
        let options = $options;
        $(
            let handler_options = options.clone();
            let builder = builder.on_receive_request(
                async move |request: $request, responder, cx| {
                    $handler(request, responder, cx, &handler_options).await
                },
                agent_client_protocol::on_receive_request!(),
            );
        )+
        builder
    }};
}

fn build_agent(options: ScriptOptions) -> impl ConnectTo<Client> {
    let dispatch_options = options.clone();
    let cancel_options = options.clone();
    let agent = Agent
        .v1()
        .name("raktar-fake-agent")
        .on_receive_dispatch(
            async move |dispatch, cx| {
                let handled =
                    stream_scripts::maybe_handle_version_2_initialize(dispatch, &dispatch_options)
                        .await?;
                match handled {
                    agent_client_protocol::Handled::Yes => Ok(agent_client_protocol::Handled::Yes),
                    agent_client_protocol::Handled::No { message, .. } => {
                        real_shape::handle_dispatch(message, cx, &dispatch_options).await
                    }
                }
            },
            agent_client_protocol::on_receive_dispatch!(),
        )
        .on_receive_notification(
            async move |_notification: CancelNotification, _cx| {
                log_request(&cancel_options, "session/cancel");
                CANCEL_RECEIVED.store(true, Ordering::SeqCst);
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        );
    on_requests!(
        agent,
        options,
        (InitializeRequest => handle_initialize),
        (NewSessionRequest => handle_new_session),
        (LoadSessionRequest => handle_load_session),
        (ResumeSessionRequest => handle_resume_session),
        (CloseSessionRequest => handle_close_session),
        (DeleteSessionRequest => handle_delete_session),
        (SetSessionConfigOptionRequest => handle_set_config),
        (SetSessionModeRequest => handle_set_mode),
        (PromptRequest => handle_prompt),
    )
}

async fn handle_initialize(
    initialize: InitializeRequest,
    responder: Responder<InitializeResponse>,
    _cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    log_request(options, "initialize");
    wait_for_handshake(options).await?;
    for (name, expected) in &options.require_env {
        if std::env::var(name).ok().as_deref() != Some(expected.as_str()) {
            return responder
                .respond_with_error(Error::invalid_params().data(ENV_MISMATCH_MESSAGE));
        }
    }
    if options.strict_ready_check && !ready_check_capabilities_ok(&initialize) {
        return responder.respond_with_error(
            Error::invalid_params().data("ready check capabilities are wrong"),
        );
    }
    let auth_methods = match &options.sign_in_method {
        Some(name) => vec![AuthMethod::Agent(AuthMethodAgent::new(
            SIGN_IN_METHOD_ID,
            name.clone(),
        ))],
        None => Vec::new(),
    };
    responder.respond(
        InitializeResponse::new(initialize.protocol_version)
            .agent_capabilities(agent_capabilities(options))
            .auth_methods(auth_methods)
            .agent_info(Implementation::new(
                "raktar-fake-agent",
                env!("CARGO_PKG_VERSION"),
            )),
    )
}

fn agent_capabilities(options: &ScriptOptions) -> AgentCapabilities {
    let mut session = SessionCapabilities::new();
    if options.delete_session {
        session = session.delete(SessionDeleteCapabilities::new());
    }
    if options.resume_session {
        session = session.resume(SessionResumeCapabilities::new());
    }
    if options.close_session {
        session = session.close(SessionCloseCapabilities::new());
    }
    if options.fork_session {
        session = session.fork(SessionForkCapabilities::new());
    }
    AgentCapabilities::new()
        .load_session(options.load_session || options.by_hand.is_some())
        .session_capabilities(session)
}

async fn handle_new_session(
    request: NewSessionRequest,
    responder: Responder<NewSessionResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    log_request(options, "session/new");
    if let Some(path) = &options.new_session_pid_log {
        append_line(path, &format!("{}\n", std::process::id()))
            .map_err(|_| Error::invalid_params().data("new session pid log failed"))?;
    }
    wait_for_session_call(options).await?;
    let Some(responder) = reject_new_session_if_configured(&request, responder, &cx, options)?
    else {
        return Ok(());
    };
    if let Some(folder) = &options.by_hand {
        return by_hand::handle_new_session(&request, responder, folder);
    }
    if options.early_model_update {
        send_model_update(&cx, options)?;
    }
    responder.respond(
        NewSessionResponse::new(current_session_id())
            .config_options(options.model_config_options())
            .modes(options.session_modes()),
    )?;
    if options.early_model_update {
        return Ok(());
    }
    schedule_model_update(cx, options)
}

fn reject_new_session_if_configured(
    request: &NewSessionRequest,
    responder: Responder<NewSessionResponse>,
    cx: &ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<Option<Responder<NewSessionResponse>>> {
    if options.sign_in_method.is_some() {
        responder.respond_with_error(Error::auth_required())?;
        if let Some(code) = options.exit_on_sign_in {
            cx.spawn(async move {
                tokio::time::sleep(SIGN_IN_EXIT_DELAY).await;
                std::process::exit(code);
            })?;
        }
        return Ok(None);
    }
    if options.fail_session {
        responder.respond_with_error(Error::new(
            ErrorCode::INTERNAL_ERROR,
            "scripted session failure",
        ))?;
        return Ok(None);
    }
    if options.strict_ready_check && !request.mcp_servers.is_empty() {
        responder
            .respond_with_error(Error::invalid_params().data("ready check passed a tool server"))?;
        return Ok(None);
    }
    Ok(Some(responder))
}

fn ready_check_capabilities_ok(initialize: &InitializeRequest) -> bool {
    let capabilities = &initialize.client_capabilities;
    !capabilities.fs.read_text_file && !capabilities.fs.write_text_file && !capabilities.terminal
}

fn schedule_model_update(cx: ConnectionTo<Client>, options: &ScriptOptions) -> Result<()> {
    let Some(config_options) = options.update_model_config_options() else {
        return Ok(());
    };
    let delay = options.model_update_delay.unwrap_or_default();
    let session_id = options
        .update_session_id
        .clone()
        .unwrap_or_else(|| current_session_id().to_owned());
    let task_cx = cx.clone();
    cx.spawn(async move {
        tokio::time::sleep(delay).await;
        let update = SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(config_options));
        task_cx.send_notification(SessionNotification::new(session_id, update))
    })
}

fn send_model_update(cx: &ConnectionTo<Client>, options: &ScriptOptions) -> Result<()> {
    let Some(config_options) = options.update_model_config_options() else {
        return Ok(());
    };
    let session_id = options
        .update_session_id
        .clone()
        .unwrap_or_else(|| current_session_id().to_owned());
    let update = SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(config_options));
    cx.send_notification(SessionNotification::new(session_id, update))
}

async fn handle_prompt(
    request: PromptRequest,
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    log_request(options, "session/prompt");
    if let Some(pid_file) = &options.child_pid_file {
        child_proc::ensure_child_spawned(pid_file)?;
    }
    record_prompt_markers(options)?;
    let count = next_prompt_count(options);
    CANCEL_RECEIVED.store(false, Ordering::SeqCst);
    wait_for_prompt(options).await?;
    if options.exit_on_prompt.is_none() || options.exit_on_prompt == Some(count) {
        stderr_script::maybe_exit_with_stderr_file(
            options,
            options.stderr_on_prompt_file.as_deref(),
        )?;
    }
    stderr_script::maybe_flood_stderr(options)?;
    if options.exit_on_prompt == Some(count) {
        if options.turn_script == TurnScript::ExitPermission {
            return handle_exit_permission_prompt(responder, cx, options);
        }
        return handle_exit_prompt(responder, cx);
    }
    if let Some(folder) = &options.by_hand {
        return by_hand::handle_prompt(request, responder, cx, options, folder);
    }
    if count == 1
        && let Some(config_options) =
            ScriptOptions::config_options_for(&options.remove_model_on_prompt)
    {
        let update = SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(config_options));
        send_updates(&cx, &[update])?;
    }
    if options.turn_script == TurnScript::TwoApprovals {
        return two_approvals::handle_two_approvals_prompt(&request, count, responder, cx, options);
    }
    dispatch_turn_script(responder, cx, options)
}

fn next_prompt_count(options: &ScriptOptions) -> usize {
    let Some(path) = &options.prompt_counter else {
        return PROMPT_COUNT.fetch_add(1, Ordering::SeqCst) + 1;
    };
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        use std::io::Write as _;
        let _ = writeln!(file, "prompt");
    }
    std::fs::read_to_string(path)
        .map(|text| text.lines().count().max(1))
        .unwrap_or(1)
}
