mod support;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use agent_client_protocol::on_receive_request;
use agent_client_protocol::v1::schema::{
    AgentCapabilities, DeleteSessionRequest, DeleteSessionResponse, Implementation,
    InitializeRequest, InitializeResponse, LoadSessionRequest, LoadSessionResponse,
    NewSessionRequest, NewSessionResponse, PromptRequest, PromptResponse, SessionCapabilities,
    SessionCloseCapabilities, SessionConfigOption, SessionConfigOptionCategory,
    SessionConfigSelectOption, SessionConfigSelectOptions, SessionDeleteCapabilities,
    SessionForkCapabilities, SessionModeState, StopReason,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Agent, ByteStreams, Client, Error, ErrorCode, Result as AcpResult};
use futures::channel::oneshot;
use futures::future::Either;
use raktar_provider_acp::{
    AcpConnection, AcpOptions, ActivityBody, CANCELLED_STOP_WAIT, ConfigOptionKind,
    INITIALIZE_TIMEOUT, InitializeOutcome, PermissionMode, SESSION_LOAD_TIMEOUT,
    SESSION_NEW_TIMEOUT, SESSION_RESUME_TIMEOUT, SessionStart, TurnEnd, TurnEvent, TurnRequest,
    TurnStatus, WorkStyle,
};
use support::scripted::{ScriptOptions, config_with_mode, flat_model_options, mode_state};
use support::timeout::{TEST_TIMEOUT, TestTimeout, block_on_with_limit, timed, with_timeout};
use support::transport::{PipeEnd, memory_pipe, run_raw_scenario};
use support::turn::{raw_cancelled_exit_peer, run_turn_scenario};

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");
const AGENT_NAME: &str = "open-steps-agent";
const AGENT_VERSION: &str = "3.1.4";
const DELAY_THREAD_NAME: &str = "open-steps-delay";
const DEFAULT_MODEL: &str = "default";
const MODEL_A: &str = "model-a";
const MODEL_B: &str = "model-b";
const MODE_CODE: &str = "code";
const MODE_PLAN: &str = "plan";
const SPEED_ID: &str = "speed";
const SPEED_FAST: &str = "fast";
const SESSION_NEW_ID: &str = "open-steps-new";
const SESSION_LOAD_ID: &str = "open-steps-load";
const DELETE_CHECK_ID: &str = "open-steps-delete";
const HELLO_MESSAGE: &str = "Hello";
const TAG_TRANSPORT_CLOSED: &str = "transport-closed";
const CANCEL_WAIT_LIMIT: Duration = Duration::from_millis(150);
// Allow operating system timer granularity below the requested wait.
const CANCEL_WAIT_MIN: Duration = Duration::from_millis(130);
const CANCEL_WAIT_UPPER_BOUND: Duration = Duration::from_secs(2);
const CANCEL_EXIT_WAIT: Duration = Duration::from_secs(10);
const STARTUP_CALL_TIMEOUT: Duration = Duration::from_millis(3_000);
const STARTUP_CALL_DELAY: Duration = Duration::from_millis(1_600);
const SHORT_TIMEOUT: Duration = Duration::from_millis(60);
const PROMPT_HOLD: Duration = Duration::from_millis(200);
const TWO_MODES: [(&str, &str); 2] = [(MODE_CODE, "Code"), (MODE_PLAN, "Plan")];
const TWO_MODELS: [(&str, &str); 2] = [(MODEL_A, "Alpha"), (MODEL_B, "Beta")];

#[derive(Default)]
struct AgentConfig {
    init_delay: Option<Duration>,
    new_session_delay: Option<Duration>,
    load_session_delay: Option<Duration>,
    advertise_load: bool,
    advertise_session_caps: bool,
    load_config: Option<Vec<SessionConfigOption>>,
    load_modes: Option<SessionModeState>,
    stop_reason: Option<StopReason>,
}

#[derive(Default)]
struct AgentState {
    config: AgentConfig,
    prompt_sent_at: Option<Instant>,
    prompt_seen: Option<oneshot::Sender<()>>,
    release_prompt: Option<oneshot::Receiver<()>>,
    delete_ids: Vec<String>,
}

type SharedAgentState = Arc<Mutex<AgentState>>;

fn new_agent_state(config: AgentConfig) -> SharedAgentState {
    Arc::new(Mutex::new(AgentState {
        config,
        ..AgentState::default()
    }))
}

async fn init_and_open(connection: &mut AcpConnection) {
    connection.initialize().await.expect("initialize");
    connection
        .open_session(Path::new(FOLDER))
        .await
        .expect("open session");
}

fn turn_request(model: &str, work_style: WorkStyle) -> TurnRequest {
    TurnRequest {
        message: HELLO_MESSAGE.to_owned(),
        model: model.to_owned(),
        permission_mode: PermissionMode::Unrestricted,
        work_style,
    }
}

fn short_options() -> AcpOptions {
    AcpOptions {
        initialize_timeout: SHORT_TIMEOUT,
        new_session_timeout: SHORT_TIMEOUT,
        load_session_timeout: SHORT_TIMEOUT,
        resume_session_timeout: SHORT_TIMEOUT,
        delete_timeout: SHORT_TIMEOUT,
        close_session_timeout: SHORT_TIMEOUT,
        stop_confirmation_timeout: SHORT_TIMEOUT,
        cancelled_stop_wait: SHORT_TIMEOUT,
        agent_program: None,
    }
}

fn startup_options() -> AcpOptions {
    AcpOptions {
        initialize_timeout: STARTUP_CALL_TIMEOUT,
        new_session_timeout: STARTUP_CALL_TIMEOUT,
        load_session_timeout: STARTUP_CALL_TIMEOUT,
        ..AcpOptions::default()
    }
}

fn speed_and_model_config() -> Vec<SessionConfigOption> {
    let mut options = flat_model_options(MODEL_B, &TWO_MODELS).expect("model options");
    let choices = vec![
        SessionConfigSelectOption::new("slow", "Slow"),
        SessionConfigSelectOption::new(SPEED_FAST, "Fast"),
    ];
    let speed = SessionConfigOption::select(
        SPEED_ID,
        "Speed",
        SPEED_FAST,
        SessionConfigSelectOptions::Ungrouped(choices),
    )
    .category(SessionConfigOptionCategory::Speed);
    options.push(speed);
    options
}

async fn wait_delay(delay: Duration) -> AcpResult<()> {
    let (sender, receiver) = oneshot::channel();
    std::thread::Builder::new()
        .name(DELAY_THREAD_NAME.to_owned())
        .spawn(move || {
            std::thread::sleep(delay);
            if sender.send(()).is_err() {
                // The waiting request may have already ended.
            }
        })
        .map_err(Error::into_internal_error)?;
    receiver.await.map_err(Error::into_internal_error)
}

fn respond_after<F>(cx: ConnectionTo<Client>, delay: Option<Duration>, send: F) -> AcpResult<()>
where
    F: FnOnce() -> AcpResult<()> + Send + 'static,
{
    let Some(delay) = delay else {
        return send();
    };
    cx.spawn(async move {
        wait_delay(delay).await?;
        send()
    })
}

fn build_init_response(request: &InitializeRequest, config: &AgentConfig) -> InitializeResponse {
    let mut session = SessionCapabilities::new();
    if config.advertise_session_caps {
        session = session
            .fork(SessionForkCapabilities::new())
            .close(SessionCloseCapabilities::new())
            .delete(SessionDeleteCapabilities::new());
    }
    let capabilities = AgentCapabilities::new()
        .load_session(config.advertise_load)
        .session_capabilities(session);
    InitializeResponse::new(request.protocol_version)
        .agent_capabilities(capabilities)
        .agent_info(Implementation::new(AGENT_NAME, AGENT_VERSION))
}

fn handle_init(
    req: InitializeRequest,
    r: Responder<InitializeResponse>,
    cx: ConnectionTo<Client>,
    state: &SharedAgentState,
) -> AcpResult<()> {
    let (delay, resp) = {
        let g = state.lock().expect("agent state");
        (g.config.init_delay, build_init_response(&req, &g.config))
    };
    respond_after(cx, delay, move || r.respond(resp))
}

fn handle_prompt(
    _req: PromptRequest,
    r: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    state: &SharedAgentState,
) -> AcpResult<()> {
    let (seen, release, stop_reason) = {
        let mut g = state.lock().expect("agent state");
        (
            g.prompt_seen.take(),
            g.release_prompt.take(),
            g.config.stop_reason.unwrap_or(StopReason::EndTurn),
        )
    };
    if let Some(sender) = seen {
        sender
            .send(())
            .map_err(|_| Error::new(ErrorCode::INTERNAL_ERROR, "prompt signal dropped"))?;
    }
    let Some(release) = release else {
        state.lock().expect("agent state").prompt_sent_at = Some(Instant::now());
        return r.respond(PromptResponse::new(stop_reason));
    };
    cx.spawn(async move {
        release.await.map_err(Error::into_internal_error)?;
        r.respond(PromptResponse::new(stop_reason))
    })
}

fn load_reply(state: &SharedAgentState) -> (Option<Duration>, LoadSessionResponse) {
    let g = state.lock().expect("agent state");
    let resp = LoadSessionResponse::new()
        .config_options(g.config.load_config.clone())
        .modes(g.config.load_modes.clone());
    (g.config.load_session_delay, resp)
}

async fn run_custom_agent(peer: PipeEnd, state: SharedAgentState) -> AcpResult<()> {
    let [init, new_s, load, del] = std::array::from_fn(|_| Arc::clone(&state));
    Agent
        .v1()
        .name(AGENT_NAME)
        .on_receive_request(
            async move |req: InitializeRequest, r, cx| handle_init(req, r, cx, &init),
            on_receive_request!(),
        )
        .on_receive_request(
            async move |_req: NewSessionRequest, r, cx| {
                let d = new_s.lock().expect("agent state").config.new_session_delay;
                respond_after(cx, d, move || {
                    r.respond(NewSessionResponse::new(SESSION_NEW_ID))
                })
            },
            on_receive_request!(),
        )
        .on_receive_request(
            async move |_req: LoadSessionRequest, r, cx| {
                let (d, resp) = load_reply(&load);
                respond_after(cx, d, move || r.respond(resp))
            },
            on_receive_request!(),
        )
        .on_receive_request(
            async move |req: DeleteSessionRequest, r, _cx| {
                del.lock()
                    .expect("agent state")
                    .delete_ids
                    .push(req.session_id.to_string());
                r.respond(DeleteSessionResponse::new())
            },
            on_receive_request!(),
        )
        .on_receive_request(
            async move |req: PromptRequest, r, cx| handle_prompt(req, r, cx, &state),
            on_receive_request!(),
        )
        .connect_to(ByteStreams::new(peer.writer, peer.reader))
        .await
}

fn run_with_agent<F, T>(state: SharedAgentState, acp_options: AcpOptions, body: F) -> T
where
    F: AsyncFnOnce(AcpConnection) -> T,
{
    let (client_pipe, agent_pipe) = memory_pipe();
    let agent_future = run_custom_agent(agent_pipe, state);
    let body_future = async move {
        let connection = AcpConnection::open(client_pipe.writer, client_pipe.reader, acp_options)
            .await
            .expect("open connection");
        body(connection).await
    };
    match block_on_with_limit(
        futures::future::join(agent_future, body_future),
        TEST_TIMEOUT,
    ) {
        Ok((Ok(()), result)) => result,
        Ok((Err(error), _)) => panic!("custom agent failed: {error}"),
        Err(TestTimeout) => panic!("test timed out after {TEST_TIMEOUT:?}"),
    }
}

async fn collect_turn_end(connection: &mut AcpConnection) -> TurnEnd {
    with_timeout(async {
        loop {
            if let TurnEvent::End(end) = connection.next_turn_event().await.expect("turn event") {
                return end;
            }
        }
    })
    .await
}

fn assert_plan_only_skipped(script: ScriptOptions) {
    let (end, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection
            .start_turn(turn_request(MODEL_B, WorkStyle::PlanOnly))
            .await
            .expect("start turn");
        collect_turn_end(connection).await
    });
    assert_eq!(end.status, TurnStatus::Completed);
    let guard = log.lock().expect("script log");
    let configs: Vec<(String, String)> = guard
        .set_config_requests
        .iter()
        .map(|req| {
            let value = req.value.as_value_id().map(|id| id.to_string());
            (req.config_id.to_string(), value.unwrap_or_default())
        })
        .collect();
    assert_eq!(configs, vec![("model".to_owned(), MODEL_B.to_owned())]);
    assert!(guard.set_mode_requests.is_empty());
    assert_eq!(guard.prompt_requests.len(), 1);
}

#[test]
// Spec 05 A8 and E8. Cancelled stop wait defaults to three seconds.
fn spec05_a8_e8_cancelled_stop_wait_default_is_three_seconds() {
    assert_eq!(CANCELLED_STOP_WAIT, Duration::from_secs(3));
    assert_eq!(
        AcpOptions::default().cancelled_stop_wait,
        CANCELLED_STOP_WAIT
    );
}

#[test]
// Spec 05 A8 and E8. Cancelled without stop waits for the configured limit.
fn spec05_a8_e8_cancelled_without_stop_waits_for_limit() {
    let state = new_agent_state(AgentConfig {
        stop_reason: Some(StopReason::Cancelled),
        ..AgentConfig::default()
    });
    let options = AcpOptions {
        cancelled_stop_wait: CANCEL_WAIT_LIMIT,
        ..AcpOptions::default()
    };
    let (end, elapsed) = run_with_agent(Arc::clone(&state), options, async |mut conn| {
        init_and_open(&mut conn).await;
        conn.start_turn(turn_request(DEFAULT_MODEL, WorkStyle::Normal))
            .await
            .expect("start turn");
        let end = collect_turn_end(&mut conn).await;
        let sent_at = state
            .lock()
            .expect("agent state")
            .prompt_sent_at
            .expect("prompt sent timestamp");
        let elapsed = sent_at.elapsed();
        conn.close().expect("close");
        (end, elapsed)
    });
    assert_eq!(end.status, TurnStatus::Cancelled);
    assert!(end.error_item.is_none());
    assert!(elapsed >= CANCEL_WAIT_MIN, "ended early after {elapsed:?}");
    assert!(
        elapsed < CANCEL_WAIT_UPPER_BOUND,
        "ended late after {elapsed:?}"
    );
}

#[test]
// Spec 05 A8 and E8. Transport close during cancelled wait fails the turn.
fn spec05_a8_e8_exit_during_cancelled_wait_fails_transport_closed() {
    let options = AcpOptions {
        cancelled_stop_wait: CANCEL_EXIT_WAIT,
        ..AcpOptions::default()
    };
    let end = run_raw_scenario(raw_cancelled_exit_peer, options, async |connection| {
        let mut conn: AcpConnection = connection.expect("connection");
        init_and_open(&mut conn).await;
        conn.start_turn(turn_request(DEFAULT_MODEL, WorkStyle::Normal))
            .await
            .expect("start turn");
        let end = collect_turn_end(&mut conn).await;
        conn.close().expect("close");
        end
    });
    assert_eq!(end.status, TurnStatus::Failed);
    match &end.error_item.expect("error item").body {
        ActivityBody::Error { tag, .. } => assert_eq!(tag, TAG_TRANSPORT_CLOSED),
        other => panic!("expected error body, got {other:?}"),
    }
}

#[test]
// Spec 05 A22 and B81. Each startup timeout constant is ninety seconds.
fn spec05_a22_b81_startup_timeout_defaults_are_ninety_seconds() {
    let ninety = Duration::from_secs(90);
    let options = AcpOptions::default();
    for value in [
        INITIALIZE_TIMEOUT,
        SESSION_NEW_TIMEOUT,
        SESSION_LOAD_TIMEOUT,
        SESSION_RESUME_TIMEOUT,
        options.initialize_timeout,
        options.new_session_timeout,
        options.load_session_timeout,
        options.resume_session_timeout,
    ] {
        assert_eq!(value, ninety);
    }
}

fn run_startup_check(config: AgentConfig, use_load: bool) -> String {
    let state = new_agent_state(config);
    run_with_agent(state, startup_options(), async |mut connection| {
        let _init = connection.initialize().await.expect("initialize");
        let session = if use_load {
            connection
                .reactivate_session(SESSION_LOAD_ID, Path::new(FOLDER), true)
                .await
                .expect("reactivate session")
        } else {
            connection
                .open_session(Path::new(FOLDER))
                .await
                .expect("open session")
        };
        connection.close().expect("close");
        session.native_conversation_id
    })
}

#[test]
// Spec 05 A22 and B81. Initialize and session/new use separate timeouts.
fn spec05_a22_b81_startup_has_no_shared_timeout_on_new() {
    let config = AgentConfig {
        init_delay: Some(STARTUP_CALL_DELAY),
        new_session_delay: Some(STARTUP_CALL_DELAY),
        ..AgentConfig::default()
    };
    assert_eq!(run_startup_check(config, false), SESSION_NEW_ID);
}

#[test]
// Spec 05 A22 and B81. Initialize and session/load use separate timeouts.
fn spec05_a22_b81_startup_has_no_shared_timeout_on_load() {
    let config = AgentConfig {
        init_delay: Some(STARTUP_CALL_DELAY),
        load_session_delay: Some(STARTUP_CALL_DELAY),
        advertise_load: true,
        ..AgentConfig::default()
    };
    assert_eq!(run_startup_check(config, true), SESSION_LOAD_ID);
}

#[test]
// Spec 05 A36. Plan only sends no mode call when session mode is plan.
fn spec05_a36_plan_only_skips_mode_call_when_session_mode_is_plan() {
    assert_plan_only_skipped(ScriptOptions {
        config_options: flat_model_options(MODEL_A, &TWO_MODELS),
        modes: Some(mode_state(MODE_PLAN, &TWO_MODES)),
        ..ScriptOptions::default()
    });
}

#[test]
// Spec 05 A36. Plan only sends no mode call when config mode is plan.
fn spec05_a36_plan_only_skips_mode_call_when_config_mode_is_plan() {
    assert_plan_only_skipped(ScriptOptions {
        config_options: config_with_mode(
            flat_model_options(MODEL_A, &TWO_MODELS),
            MODE_PLAN,
            &TWO_MODES,
        ),
        ..ScriptOptions::default()
    });
}

async fn hold_and_finish_prompt(
    connection: &mut AcpConnection,
    seen_rx: oneshot::Receiver<()>,
    release_tx: oneshot::Sender<()>,
) -> TurnEnd {
    connection
        .start_turn(turn_request(DEFAULT_MODEL, WorkStyle::Normal))
        .await
        .expect("start turn");
    let end_future = connection.next_turn_event();
    futures::pin_mut!(end_future);
    match with_timeout(futures::future::select(end_future.as_mut(), seen_rx)).await {
        Either::Left((event, _)) => panic!("turn ended before prompt arrived: {event:?}"),
        Either::Right((Ok(()), _)) => {}
        Either::Right((Err(_), _)) => panic!("prompt arrival signal dropped"),
    }
    let held = timed(end_future.as_mut(), PROMPT_HOLD).await;
    assert!(held.is_err(), "prompt failed or ended before reply release");
    release_tx.send(()).expect("release prompt reply");
    match with_timeout(end_future)
        .await
        .expect("turn end after release")
    {
        TurnEvent::End(end) => end,
        other => panic!("expected turn end event, got {other:?}"),
    }
}

#[test]
// Spec 05 A49. Waiting for the session/prompt reply has no time limit.
fn spec05_a49_prompt_wait_has_no_time_limit() {
    let (seen_tx, seen_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    let state = Arc::new(Mutex::new(AgentState {
        prompt_seen: Some(seen_tx),
        release_prompt: Some(release_rx),
        ..AgentState::default()
    }));
    let end = run_with_agent(state, short_options(), async |mut conn| {
        init_and_open(&mut conn).await;
        let end = hold_and_finish_prompt(&mut conn, seen_rx, release_tx).await;
        conn.close().expect("close");
        end
    });
    assert_eq!(end.status, TurnStatus::Completed);
    assert!(end.error_item.is_none());
}

fn assert_kept_replies(
    init: &InitializeOutcome,
    session: &SessionStart,
    close_after_load: bool,
    delete_ids: &[String],
) {
    assert_eq!(init.agent.name.as_deref(), Some(AGENT_NAME));
    assert_eq!(init.agent.version.as_deref(), Some(AGENT_VERSION));
    assert!(close_after_load);
    for caps in [&init.capabilities, &session.capabilities] {
        assert!(caps.conversations.snapshot_read);
        assert!(caps.checkpoints.agent_reads_snapshot);
        assert!(caps.conversations.fork);
    }
    assert_eq!(session.native_conversation_id, SESSION_LOAD_ID);
    assert_eq!(session.models.current.as_deref(), Some(MODEL_B));
    assert_eq!(session.models.models.len(), 2);
    assert_eq!(session.modes.current.as_deref(), Some(MODE_PLAN));
    assert_eq!(session.modes.available.len(), 2);
    assert_eq!(session.config_options.len(), 1);
    assert_eq!(session.config_options[0].id, SPEED_ID);
    match &session.config_options[0].kind {
        ConfigOptionKind::Select { current, .. } => assert_eq!(current, SPEED_FAST),
        other => panic!("expected select config option, got {other:?}"),
    }
    assert_eq!(delete_ids, [DELETE_CHECK_ID]);
}

#[test]
// Spec 05 A23 and B85. Load keeps both initialize and load replies.
fn spec05_a23_b85_load_keeps_initialize_and_load_replies() {
    let state = new_agent_state(AgentConfig {
        advertise_load: true,
        advertise_session_caps: true,
        load_config: Some(speed_and_model_config()),
        load_modes: Some(mode_state(MODE_PLAN, &TWO_MODES)),
        ..AgentConfig::default()
    });
    let (init, session, close_after_load) = run_with_agent(
        Arc::clone(&state),
        AcpOptions::default(),
        async |mut connection| {
            let init = connection.initialize().await.expect("initialize");
            let session = connection
                .reactivate_session(SESSION_LOAD_ID, Path::new(FOLDER), true)
                .await
                .expect("reactivate session");
            let close_after_load = connection.supports_close();
            connection
                .delete_session(DELETE_CHECK_ID)
                .await
                .expect("delete session");
            connection.close().expect("close");
            (init, session, close_after_load)
        },
    );
    let delete_ids = state.lock().expect("agent state").delete_ids.clone();
    assert_kept_replies(&init, &session, close_after_load, &delete_ids);
}
