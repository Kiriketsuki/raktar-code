mod support;

use std::path::PathBuf;

use agent_client_protocol::v1::schema::{
    ConfigOptionUpdate, SessionConfigOption, SessionUpdate, StopReason,
};
use futures::FutureExt;
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, ActivityBody, PermissionMode, TurnEvent, TurnRequest,
    TurnStatus, WorkStyle,
};

use support::scripted::{ScriptOptions, SharedLog, flat_model_options, run_scripted_scenario};
use support::timeout::WAIT_PAST_TEST_TIMEOUT;
use support::turn::{TurnScript, text_chunk, try_run_turn};

const NATIVE_LOAD: &str = "native-load-wire";
const NATIVE_RESUME: &str = "native-resume-wire";
const REPLY_MODELS: &[(&str, &str)] = &[("reply", "Reply")];
const UPDATE_MODELS: &[(&str, &str)] = &[("update-a", "A"), ("update-b", "B")];
const LATER_TURN_TEXT: &str = "kept";

fn flat(current: &str, models: &[(&str, &str)]) -> Vec<SessionConfigOption> {
    flat_model_options(current, models).expect("flat model options")
}

fn config_update(current: &str, models: &[(&str, &str)]) -> SessionUpdate {
    SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(flat(current, models)))
}

fn normal_request(model: &str) -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: model.to_owned(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::Normal,
    }
}

async fn collect_later_turn(
    connection: &mut AcpConnection,
    request: TurnRequest,
) -> Vec<TurnEvent> {
    connection
        .start_turn(request)
        .await
        .expect("start later turn");
    support::timeout::with_timeout(async {
        let mut events = Vec::new();
        loop {
            let event = connection.next_turn_event().await.expect("turn event");
            let done = matches!(event, TurnEvent::End(_));
            events.push(event);
            if done {
                return events;
            }
        }
    })
    .await
}

fn assert_later_turn_delivered(events: &[TurnEvent]) {
    let end = events
        .iter()
        .find_map(|event| match event {
            TurnEvent::End(end) => Some(end),
            _ => None,
        })
        .expect("turn end");
    assert_eq!(end.status, TurnStatus::Completed);
    let delivered = events.iter().any(|event| match event {
        TurnEvent::Activity(change) => matches!(
            &change.body,
            ActivityBody::TextPart { text } if text == LATER_TURN_TEXT
        ),
        _ => false,
    });
    assert!(delivered, "update of the later turn was lost");
}

fn run_reactivate<F, T>(script: ScriptOptions, native: &'static str, body: F) -> (T, SharedLog)
where
    F: AsyncFnOnce(&mut AcpConnection) -> T,
{
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    run_scripted_scenario(script, AcpOptions::default(), async move |connection| {
        let mut connection = connection.expect("connection");
        let _initialize = connection.initialize().await.expect("initialize");
        connection
            .reactivate_session(native, &folder, false)
            .await
            .expect("reactivate");
        let result = body(&mut connection).await;
        connection.close().expect("close");
        result
    })
}

#[test]
// Spec 05 B87. A later load applies a config update sent right after the reply.
fn b87_later_load_applies_update_sent_with_reply() {
    let script = ScriptOptions {
        load_session: true,
        config_options: Some(flat("reply", REPLY_MODELS)),
        post_load_events: vec![(
            NATIVE_LOAD.to_owned(),
            config_update("update-a", UPDATE_MODELS),
        )],
        ..ScriptOptions::default()
    };
    let (result, _log) = run_reactivate(script, NATIVE_LOAD, async |connection| {
        let _models = connection
            .wait_for_model_update(WAIT_PAST_TEST_TIMEOUT)
            .await;
        let update = try_run_turn(connection, normal_request("update-a")).await;
        let reply = try_run_turn(connection, normal_request("reply")).await;
        (update, reply)
    });
    assert_eq!(
        result.0.expect("update model starts").status,
        TurnStatus::Completed
    );
    assert!(matches!(result.1, Err(AcpError::ModelNotAdvertised { .. })));
}

#[test]
// Spec 05 B181, B183. A dropped open call clears the early phase before a later turn.
fn b181_b183_dropped_open_session_clears_early_phase() {
    let script = ScriptOptions {
        config_options: Some(flat("reply", REPLY_MODELS)),
        turn: TurnScript::Updates {
            updates: vec![text_chunk(LATER_TURN_TEXT)],
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    };
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let (result, log) =
        run_scripted_scenario(script, AcpOptions::default(), async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let dropped = connection.open_session(&folder).now_or_never();
            assert!(dropped.is_none(), "open session replied before the drop");
            let session = connection
                .open_session(&folder)
                .await
                .expect("open session after drop");
            let events = collect_later_turn(&mut connection, normal_request("reply")).await;
            connection.close().expect("close");
            (session, events)
        });
    assert_eq!(result.0.models.current.as_deref(), Some("reply"));
    assert_later_turn_delivered(&result.1);
    assert_eq!(
        log.lock().expect("script log").new_session_requests.len(),
        2
    );
}

#[test]
// Spec 05 B87, B183. A dropped reactivate call clears the early phase before a later turn.
fn b87_b183_dropped_reactivate_session_clears_early_phase() {
    let script = ScriptOptions {
        load_session: true,
        config_options: Some(flat("reply", REPLY_MODELS)),
        turn: TurnScript::Updates {
            updates: vec![text_chunk(LATER_TURN_TEXT)],
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    };
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let (result, log) =
        run_scripted_scenario(script, AcpOptions::default(), async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let dropped = connection
                .reactivate_session(NATIVE_LOAD, &folder, false)
                .now_or_never();
            assert!(
                dropped.is_none(),
                "reactivate session replied before the drop"
            );
            let session = connection
                .reactivate_session(NATIVE_LOAD, &folder, false)
                .await
                .expect("reactivate session after drop");
            let events = collect_later_turn(&mut connection, normal_request("reply")).await;
            connection.close().expect("close");
            (session, events)
        });
    assert_eq!(result.0.models.current.as_deref(), Some("reply"));
    assert_later_turn_delivered(&result.1);
    assert_eq!(log.lock().expect("script log").load_requests.len(), 2);
}

#[test]
// Spec 05 B185. A later resume applies a config update sent right after the reply.
fn b185_later_resume_applies_update_sent_with_reply() {
    let script = ScriptOptions {
        resume: true,
        config_options: Some(flat("reply", REPLY_MODELS)),
        post_resume_events: vec![(
            NATIVE_RESUME.to_owned(),
            config_update("update-a", UPDATE_MODELS),
        )],
        ..ScriptOptions::default()
    };
    let (result, _log) = run_reactivate(script, NATIVE_RESUME, async |connection| {
        let _models = connection
            .wait_for_model_update(WAIT_PAST_TEST_TIMEOUT)
            .await;
        let update = try_run_turn(connection, normal_request("update-a")).await;
        let reply = try_run_turn(connection, normal_request("reply")).await;
        (update, reply)
    });
    assert_eq!(
        result.0.expect("update model starts").status,
        TurnStatus::Completed
    );
    assert!(matches!(result.1, Err(AcpError::ModelNotAdvertised { .. })));
}

#[test]
// Spec 05 B181. A new conversation keeps its update rule when reply and update come together.
fn b181_new_conversation_applies_update_sent_with_reply() {
    let script = ScriptOptions {
        config_options: Some(flat("reply", REPLY_MODELS)),
        post_new_session_config: Some(flat("update-a", UPDATE_MODELS)),
        ..ScriptOptions::default()
    };
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let (result, _log) =
        run_scripted_scenario(script, AcpOptions::default(), async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection
                .open_session(&folder)
                .await
                .expect("open session");
            let _models = connection
                .wait_for_model_update(WAIT_PAST_TEST_TIMEOUT)
                .await;
            let update = try_run_turn(&mut connection, normal_request("update-a")).await;
            let reply = try_run_turn(&mut connection, normal_request("reply")).await;
            connection.close().expect("close");
            (update, reply)
        });
    assert_eq!(
        result.0.expect("update model starts").status,
        TurnStatus::Completed
    );
    assert!(matches!(result.1, Err(AcpError::ModelNotAdvertised { .. })));
}
