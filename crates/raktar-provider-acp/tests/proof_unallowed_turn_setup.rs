mod support;

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    AgentCapabilities, ConfigOptionUpdate, CurrentModeUpdate, Implementation, InitializeRequest,
    InitializeResponse, NewSessionRequest, NewSessionResponse, PromptRequest, PromptResponse,
    SessionUpdate, SetSessionModeRequest, SetSessionModeResponse, StopReason,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Agent, ByteStreams, Client, Error, ErrorCode, Result as AcpResult};
use futures::channel::oneshot;
use futures::future::Either;
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, PermissionMode, TurnEnd, TurnEvent, TurnRequest,
    TurnStatus, WorkStyle,
};
use support::scripted::{
    ScriptOptions, SharedLog, config_with_mode, flat_model_options, mode_state,
};
use support::timeout::{TEST_TIMEOUT, TestTimeout, block_on_with_limit, timed, with_timeout};
use support::transport::{PipeEnd, memory_pipe};
use support::turn::{TurnScript, run_turn_scenario};

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");
const DEFAULT_MODEL: &str = "default";
const MODEL_A: &str = "model-a";
const MODEL_A_NAME: &str = "Alpha";
const MODE_CODE: &str = "code";
const MODE_CODE_NAME: &str = "Code";
const MODE_PLAN: &str = "plan";
const MODE_PLAN_NAME: &str = "Plan";
const MODE_SAFE: &str = "safe";
const MODE_SAFE_NAME: &str = "Safe";
const MODE_OPTION_ID: &str = "mode";
const PROOF_SESSION_ID: &str = "proof-session";
const PROOF_AGENT_NAME: &str = "proof-agent";
const PROOF_AGENT_VERSION: &str = "1.0.0";
const HELLO_MESSAGE: &str = "Hello";
const SHORT_SETUP_TIMEOUT: Duration = Duration::from_millis(60);
const HOLD_PAST_SETUP_TIMEOUT: Duration = Duration::from_millis(180);
const EXPECTED_TURN_COUNT: usize = 3;
const EXPECTED_PROMPT_AFTER_HOLD: usize = 1;
const PROMPT_COUNT_NONE: usize = 0;
const THREE_MODES: [(&str, &str); 3] = [
    (MODE_CODE, MODE_CODE_NAME),
    (MODE_PLAN, MODE_PLAN_NAME),
    (MODE_SAFE, MODE_SAFE_NAME),
];
const TWO_MODES: [(&str, &str); 2] = [(MODE_CODE, MODE_CODE_NAME), (MODE_PLAN, MODE_PLAN_NAME)];
const REQ_INITIALIZE: &str = "initialize";
const REQ_SESSION_NEW: &str = "session/new";
const REQ_SET_MODE: &str = "session/set_mode";
const REQ_PROMPT: &str = "session/prompt";

fn turn_request(permission_mode: PermissionMode, work_style: WorkStyle) -> TurnRequest {
    TurnRequest {
        message: HELLO_MESSAGE.to_owned(),
        model: MODEL_A.to_owned(),
        permission_mode,
        work_style,
    }
}

fn plan_turn_request(model: &str) -> TurnRequest {
    TurnRequest {
        message: HELLO_MESSAGE.to_owned(),
        model: model.to_owned(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::PlanOnly,
    }
}

async fn collect_turn_end(connection: &mut AcpConnection) -> TurnEnd {
    with_timeout(async {
        loop {
            let event = connection.next_turn_event().await.expect("turn event");
            if let TurnEvent::End(end) = event {
                return end;
            }
        }
    })
    .await
}

async fn run_turn(connection: &mut AcpConnection, request: TurnRequest) -> TurnEnd {
    connection.start_turn(request).await.expect("start turn");
    collect_turn_end(connection).await
}

fn mode_values(log: &SharedLog) -> Vec<String> {
    let log = log.lock().expect("script log");
    log.set_mode_requests
        .iter()
        .map(|request| request.mode_id.to_string())
        .collect()
}

fn config_values(log: &SharedLog) -> Vec<(String, String)> {
    let log = log.lock().expect("script log");
    log.set_config_requests
        .iter()
        .map(|request| {
            (
                request.config_id.to_string(),
                request
                    .value
                    .as_value_id()
                    .map(|value| value.to_string())
                    .unwrap_or_default(),
            )
        })
        .collect()
}

fn prompt_count(log: &SharedLog) -> usize {
    log.lock().expect("script log").prompt_requests.len()
}

async fn run_three_mode_turns(connection: &mut AcpConnection) -> Vec<TurnEnd> {
    // Turn three changes permission mode so setup evaluates kept mode.
    vec![
        run_turn(
            connection,
            turn_request(PermissionMode::Unrestricted, WorkStyle::PlanOnly),
        )
        .await,
        run_turn(
            connection,
            turn_request(PermissionMode::Unrestricted, WorkStyle::Normal),
        )
        .await,
        run_turn(
            connection,
            turn_request(PermissionMode::AskFirst, WorkStyle::Normal),
        )
        .await,
    ]
}

fn check_session_mode_forgets_kept_mode() {
    let script = ScriptOptions {
        config_options: flat_model_options(MODEL_A, &[(MODEL_A, MODEL_A_NAME)]),
        modes: Some(mode_state(MODE_CODE, &THREE_MODES)),
        turn: TurnScript::Updates {
            updates: vec![SessionUpdate::CurrentModeUpdate(CurrentModeUpdate::new(
                MODE_SAFE,
            ))],
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    };
    let (ends, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        run_three_mode_turns(connection).await
    });
    assert!(ends.iter().all(|end| end.status == TurnStatus::Completed));
    assert_eq!(
        mode_values(&log),
        vec![MODE_PLAN.to_owned(), MODE_CODE.to_owned()]
    );
    assert!(config_values(&log).is_empty());
    assert_eq!(prompt_count(&log), EXPECTED_TURN_COUNT);
}

fn check_config_option_forgets_kept_mode() {
    let safe_options = config_with_mode(
        flat_model_options(MODEL_A, &[(MODEL_A, MODEL_A_NAME)]),
        MODE_SAFE,
        &THREE_MODES,
    )
    .expect("safe config options");
    let script = ScriptOptions {
        config_options: config_with_mode(
            flat_model_options(MODEL_A, &[(MODEL_A, MODEL_A_NAME)]),
            MODE_CODE,
            &THREE_MODES,
        ),
        turn: TurnScript::Updates {
            updates: vec![SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(
                safe_options,
            ))],
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    };
    let (ends, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        run_three_mode_turns(connection).await
    });
    assert!(ends.iter().all(|end| end.status == TurnStatus::Completed));
    assert_eq!(
        config_values(&log),
        vec![
            (MODE_OPTION_ID.to_owned(), MODE_PLAN.to_owned()),
            (MODE_OPTION_ID.to_owned(), MODE_CODE.to_owned()),
        ]
    );
    assert!(mode_values(&log).is_empty());
    assert_eq!(prompt_count(&log), EXPECTED_TURN_COUNT);
}

#[test]
// Spec 05 B125 and A37: Normal work restores the kept mode and forgets it.
fn spec05_a37_03_normal_turn_restores_and_forgets_kept_mode() {
    check_session_mode_forgets_kept_mode();
    check_config_option_forgets_kept_mode();
}

struct HoldState {
    set_mode_seen: Option<oneshot::Sender<()>>,
    release_mode: Option<oneshot::Receiver<()>>,
    prompt_count: AtomicUsize,
    request_order: Vec<&'static str>,
}

type SharedHold = Arc<Mutex<HoldState>>;

fn record_request(state: &SharedHold, name: &'static str) {
    state.lock().expect("hold state").request_order.push(name);
}

fn recorded_order(state: &SharedHold) -> Vec<&'static str> {
    state.lock().expect("hold state").request_order.clone()
}

fn short_setup_options() -> AcpOptions {
    AcpOptions {
        initialize_timeout: SHORT_SETUP_TIMEOUT,
        new_session_timeout: SHORT_SETUP_TIMEOUT,
        load_session_timeout: SHORT_SETUP_TIMEOUT,
        resume_session_timeout: SHORT_SETUP_TIMEOUT,
        delete_timeout: SHORT_SETUP_TIMEOUT,
        close_session_timeout: SHORT_SETUP_TIMEOUT,
        stop_confirmation_timeout: SHORT_SETUP_TIMEOUT,
        cancelled_stop_wait: SHORT_SETUP_TIMEOUT,
        agent_program: None,
    }
}

fn hold_initialize(
    request: InitializeRequest,
    responder: Responder<InitializeResponse>,
    state: &SharedHold,
) -> AcpResult<()> {
    record_request(state, REQ_INITIALIZE);
    responder.respond(
        InitializeResponse::new(request.protocol_version)
            .agent_capabilities(AgentCapabilities::new())
            .agent_info(Implementation::new(PROOF_AGENT_NAME, PROOF_AGENT_VERSION)),
    )
}

fn hold_new_session(
    _request: NewSessionRequest,
    responder: Responder<NewSessionResponse>,
    state: &SharedHold,
) -> AcpResult<()> {
    record_request(state, REQ_SESSION_NEW);
    responder.respond(
        NewSessionResponse::new(PROOF_SESSION_ID.to_owned())
            .modes(Some(mode_state(MODE_CODE, &TWO_MODES))),
    )
}

async fn reply_mode_after_release(
    responder: Responder<SetSessionModeResponse>,
    receiver: Option<oneshot::Receiver<()>>,
) -> AcpResult<()> {
    if let Some(receiver) = receiver {
        receiver
            .await
            .map_err(|error| Error::new(ErrorCode::INTERNAL_ERROR, error.to_string()))?;
    }
    responder.respond(SetSessionModeResponse::new())
}

fn hold_set_mode(
    _request: SetSessionModeRequest,
    responder: Responder<SetSessionModeResponse>,
    cx: ConnectionTo<Client>,
    state: &SharedHold,
) -> AcpResult<()> {
    let (seen, release) = {
        let mut guard = state.lock().expect("hold state");
        guard.request_order.push(REQ_SET_MODE);
        (guard.set_mode_seen.take(), guard.release_mode.take())
    };
    if let Some(sender) = seen {
        sender
            .send(())
            .map_err(|_| Error::new(ErrorCode::INTERNAL_ERROR, "set_mode signal dropped"))?;
    }
    // Spawn the wait so a wrongly sent prompt arrives while mode waits.
    cx.spawn(reply_mode_after_release(responder, release))
}

fn hold_prompt(
    _request: PromptRequest,
    responder: Responder<PromptResponse>,
    state: &SharedHold,
) -> AcpResult<()> {
    {
        let mut guard = state.lock().expect("hold state");
        guard.prompt_count.fetch_add(1, Ordering::SeqCst);
        guard.request_order.push(REQ_PROMPT);
    }
    responder.respond(PromptResponse::new(StopReason::EndTurn))
}

async fn run_hold_agent(peer: PipeEnd, state: SharedHold) -> AcpResult<()> {
    let init_state = Arc::clone(&state);
    let new_state = Arc::clone(&state);
    let mode_state_ref = Arc::clone(&state);
    let prompt_state = state;
    Agent
        .v1()
        .name(PROOF_AGENT_NAME)
        .on_receive_request(
            async move |request: InitializeRequest, responder, _cx| {
                hold_initialize(request, responder, &init_state)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: NewSessionRequest, responder, _cx| {
                hold_new_session(request, responder, &new_state)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: SetSessionModeRequest, responder, cx| {
                hold_set_mode(request, responder, cx, &mode_state_ref)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: PromptRequest, responder, _cx| {
                hold_prompt(request, responder, &prompt_state)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_to(ByteStreams::new(peer.writer, peer.reader))
        .await
}

async fn wait_for_mode_and_hold<F>(
    start_future: &mut Pin<&mut F>,
    set_mode_seen_rx: oneshot::Receiver<()>,
    state: &SharedHold,
) where
    F: Future<Output = std::result::Result<(), AcpError>>,
{
    let arrived = with_timeout(futures::future::select(
        start_future.as_mut(),
        set_mode_seen_rx,
    ))
    .await;
    match arrived {
        Either::Left((result, _)) => {
            panic!("start_turn finished before set_mode arrived: {result:?}");
        }
        Either::Right((Ok(()), _)) => {}
        Either::Right((Err(_), _)) => panic!("set_mode arrival signal dropped"),
    }
    let held = timed(start_future.as_mut(), HOLD_PAST_SETUP_TIMEOUT).await;
    assert!(
        held.is_err(),
        "setup finished or timed out before set_mode reply"
    );
    let prompts = state
        .lock()
        .expect("hold state")
        .prompt_count
        .load(Ordering::SeqCst);
    assert_eq!(prompts, PROMPT_COUNT_NONE);
    assert_eq!(
        recorded_order(state),
        vec![REQ_INITIALIZE, REQ_SESSION_NEW, REQ_SET_MODE]
    );
}

async fn run_hold_client(
    client_pipe: PipeEnd,
    set_mode_seen_rx: oneshot::Receiver<()>,
    release_mode_tx: oneshot::Sender<()>,
    state: SharedHold,
) {
    let mut connection = AcpConnection::open(
        client_pipe.writer,
        client_pipe.reader,
        short_setup_options(),
    )
    .await
    .expect("open connection");
    let _init = connection.initialize().await.expect("initialize");
    let _session = connection
        .open_session(Path::new(FOLDER))
        .await
        .expect("open session");
    {
        let start_future = connection.start_turn(plan_turn_request(DEFAULT_MODEL));
        futures::pin_mut!(start_future);
        wait_for_mode_and_hold(&mut start_future, set_mode_seen_rx, &state).await;
        release_mode_tx.send(()).expect("release set_mode reply");
        with_timeout(start_future)
            .await
            .expect("start turn after mode reply");
    }
    let end = collect_turn_end(&mut connection).await;
    assert_eq!(end.status, TurnStatus::Completed);
    connection.close().expect("close");
}

#[test]
// Spec 05 B126, B128 and A38: setup waits past short timeouts before sending prompt.
fn spec05_a38_01_setup_holds_prompt_until_mode_reply_finishes() {
    let (client_pipe, agent_pipe) = memory_pipe();
    let (set_mode_seen_tx, set_mode_seen_rx) = oneshot::channel();
    let (release_mode_tx, release_mode_rx) = oneshot::channel();
    let state = Arc::new(Mutex::new(HoldState {
        set_mode_seen: Some(set_mode_seen_tx),
        release_mode: Some(release_mode_rx),
        prompt_count: AtomicUsize::new(PROMPT_COUNT_NONE),
        request_order: Vec::new(),
    }));
    let agent_future = run_hold_agent(agent_pipe, Arc::clone(&state));
    let body_future = run_hold_client(
        client_pipe,
        set_mode_seen_rx,
        release_mode_tx,
        Arc::clone(&state),
    );
    match block_on_with_limit(
        futures::future::join(agent_future, body_future),
        TEST_TIMEOUT,
    ) {
        Ok((Err(error), ())) => panic!("proof agent failed: {error}"),
        Ok((Ok(()), ())) => {}
        Err(TestTimeout) => panic!("test timed out after {TEST_TIMEOUT:?}"),
    }
    let prompts = state
        .lock()
        .expect("hold state")
        .prompt_count
        .load(Ordering::SeqCst);
    assert_eq!(prompts, EXPECTED_PROMPT_AFTER_HOLD);
    assert_eq!(
        recorded_order(&state),
        vec![REQ_INITIALIZE, REQ_SESSION_NEW, REQ_SET_MODE, REQ_PROMPT]
    );
}
