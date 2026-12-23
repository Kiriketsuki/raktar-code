mod support;

use std::time::Duration;

use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, MAX_AGENT_LINE_BYTES, PermissionMode, TurnEvent,
    TurnRequest, TurnStatus, WorkStyle,
};

use support::read_path::{
    SessionCallFailure, initialize_reply, raw_failing_session_call_peer, raw_initialize_peer,
    raw_oversize_update_peer, version_one_reply_of_length,
};
use support::transport::run_raw_scenario;

const INITIALIZE_TIMEOUT: Duration = Duration::from_millis(50);

fn folder() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn run_initialize(
    result: &'static str,
    session_id: Option<String>,
    body: impl AsyncFnOnce(Result<AcpConnection, AcpError>),
) {
    run_raw_scenario(
        move |peer| raw_initialize_peer(peer, move |id| initialize_reply(id, result), session_id),
        AcpOptions::default(),
        body,
    );
}

fn run_initialize_and_open_session(result: &'static str) {
    let folder = folder();
    run_initialize(
        result,
        Some("native-v1".to_owned()),
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _outcome = connection.initialize().await.expect("initialize");
            let session = connection
                .open_session(&folder)
                .await
                .expect("open session");
            assert_eq!(session.native_conversation_id, "native-v1");
            connection.close().expect("close");
        },
    );
}

#[test]
fn b88_b90_number_2_in_version_1_form_opens_a_session() {
    run_initialize_and_open_session(
        r#"{"protocolVersion":2,"agentCapabilities":{},"agentInfo":{"name":"raw-agent","version":"1.0.0"}}"#,
    );
}

#[test]
fn b88_b90_number_1_passes_unchanged() {
    run_initialize(
        r#"{"protocolVersion":1,"agentCapabilities":{},"agentInfo":{"name":"raw-agent","version":"1.0.0"}}"#,
        None,
        async |connection| {
            let mut connection = connection.expect("connection");
            let outcome = connection.initialize().await.expect("initialize");
            assert_eq!(outcome.agent.name.as_deref(), Some("raw-agent"));
            connection.close().expect("close");
        },
    );
}

#[test]
fn b89_b92_version_2_mark_fails_start_with_its_own_tag() {
    run_initialize(
        r#"{"protocolVersion":2,"agentCapabilities":{},"info":{"name":"raw-agent","version":"1.0.0"}}"#,
        None,
        async |connection| {
            let mut connection = connection.expect("connection");
            let error = connection.initialize().await.expect_err("version 2 mark");
            assert_eq!(error.tag(), "protocol-version-2");
            let close_error = connection.close().expect_err("close");
            assert_eq!(close_error.tag(), "protocol-version-2");
        },
    );
}

#[test]
fn b89_version_2_mark_beats_agent_info() {
    run_initialize(
        r#"{"protocolVersion":2,"agentCapabilities":{},"info":{"name":"raw-agent","version":"1.0.0"},"agentInfo":{"name":"raw-agent","version":"1.0.0"}}"#,
        None,
        async |connection| {
            let mut connection = connection.expect("connection");
            let error = connection
                .initialize()
                .await
                .expect_err("version 2 mark with agent info");
            assert_eq!(error.tag(), "protocol-version-2");
            let close_error = connection.close().expect_err("close");
            assert_eq!(close_error.tag(), "protocol-version-2");
        },
    );
}

#[test]
fn b89_info_with_another_shape_is_not_a_version_2_mark() {
    run_initialize_and_open_session(
        r#"{"protocolVersion":2,"agentCapabilities":{},"info":{"name":"raw-agent","version":1},"agentInfo":{"name":"raw-agent","version":"1.0.0"}}"#,
    );
}

#[test]
fn b89_capabilities_is_not_a_version_2_mark() {
    run_initialize_and_open_session(
        r#"{"protocolVersion":2,"agentCapabilities":{},"capabilities":{},"agentInfo":{"name":"raw-agent","version":"1.0.0"}}"#,
    );
}

#[test]
fn b91_non_integer_protocol_version_fails_start() {
    run_initialize(
        r#"{"protocolVersion":"1","agentCapabilities":{},"agentInfo":{"name":"raw-agent","version":"1.0.0"}}"#,
        None,
        async |connection| {
            let mut connection = connection.expect("connection");
            let error = connection
                .initialize()
                .await
                .expect_err("non-integer protocol version");
            assert_eq!(error, AcpError::MalformedFrame);
            assert_eq!(error.tag(), "malformed-frame");
            let close_error = connection.close().expect_err("close");
            assert_eq!(close_error.tag(), "malformed-frame");
        },
    );
}

#[test]
fn b112_line_at_the_bound_passes() {
    assert_eq!(MAX_AGENT_LINE_BYTES, 16_777_216);
    run_raw_scenario(
        |peer| {
            raw_initialize_peer(
                peer,
                |id| version_one_reply_of_length(id, MAX_AGENT_LINE_BYTES),
                None,
            )
        },
        AcpOptions::default(),
        async |connection| {
            let mut connection = connection.expect("connection");
            let outcome = connection.initialize().await.expect("initialize at bound");
            assert_eq!(outcome.agent.version.as_deref(), Some("1.0.0"));
            connection.close().expect("close");
        },
    );
}

#[test]
fn b112_crlf_line_at_the_bound_passes_through_open() {
    run_raw_scenario(
        |peer| {
            raw_initialize_peer(
                peer,
                |id| {
                    format!(
                        "{}\r",
                        version_one_reply_of_length(id, MAX_AGENT_LINE_BYTES)
                    )
                },
                None,
            )
        },
        AcpOptions::default(),
        async |connection| {
            let mut connection = connection.expect("connection");
            let outcome = connection
                .initialize()
                .await
                .expect("initialize at bound with crlf");
            assert_eq!(outcome.agent.version.as_deref(), Some("1.0.0"));
            connection.close().expect("close");
        },
    );
}

#[test]
fn b112_b113_e18_crlf_line_over_bound_fails_through_open() {
    run_raw_scenario(
        |peer| {
            raw_initialize_peer(
                peer,
                |id| {
                    format!(
                        "{}\r\r",
                        version_one_reply_of_length(id, MAX_AGENT_LINE_BYTES)
                    )
                },
                None,
            )
        },
        AcpOptions::default(),
        async |connection| {
            let mut connection = connection.expect("connection");
            let error = connection
                .initialize()
                .await
                .expect_err("crlf line over bound");
            assert_eq!(error, AcpError::TransportClosed);
            assert_eq!(error.tag(), "transport-closed");
            let close_error = connection.close().expect_err("close");
            assert_eq!(close_error.tag(), "transport-closed");
        },
    );
}

#[test]
fn b112_b113_e18_line_one_byte_over_bound_fails_start_with_transport_error() {
    run_raw_scenario(
        |peer| {
            raw_initialize_peer(
                peer,
                |id| version_one_reply_of_length(id, MAX_AGENT_LINE_BYTES + 1),
                None,
            )
        },
        AcpOptions::default(),
        async |connection| {
            let mut connection = connection.expect("connection");
            let error = connection.initialize().await.expect_err("over bound");
            assert_eq!(error, AcpError::TransportClosed);
            assert_eq!(error.tag(), "transport-closed");
            let close_error = connection.close().expect_err("close");
            assert_eq!(close_error.tag(), "transport-closed");
        },
    );
}

#[test]
fn b112_b113_e18_line_over_bound_fails_running_turn_with_transport_error() {
    let folder = folder();
    let update_line = "b".repeat(MAX_AGENT_LINE_BYTES + 1);
    run_raw_scenario(
        move |peer| raw_oversize_update_peer(peer, update_line),
        AcpOptions::default(),
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection.open_session(&folder).await.expect("session");
            connection
                .start_turn(TurnRequest {
                    message: "Hello".to_owned(),
                    model: "model".to_owned(),
                    permission_mode: PermissionMode::Unrestricted,
                    work_style: WorkStyle::Normal,
                })
                .await
                .expect("start turn");
            let end = loop {
                let event = connection.next_turn_event().await.expect("turn event");
                if let TurnEvent::End(end) = event {
                    break end;
                }
            };
            assert_eq!(end.status, TurnStatus::Failed);
            let error = end.error_item.expect("error item");
            match &error.body {
                raktar_provider_acp::ActivityBody::Error { tag, .. } => {
                    assert_eq!(tag, "transport-closed");
                }
                other => panic!("expected error body, got {other:?}"),
            }
            let close_error = connection.close().expect_err("close");
            assert_eq!(close_error.tag(), "transport-closed");
        },
    );
}

#[test]
fn non_json_line_is_skipped_and_caller_limit_ends_the_wait() {
    let options = AcpOptions {
        initialize_timeout: INITIALIZE_TIMEOUT,
        ..AcpOptions::default()
    };
    run_raw_scenario(
        |peer| raw_initialize_peer(peer, |_| "not a json line".to_owned(), None),
        options,
        async |connection| {
            let mut connection = connection.expect("connection");
            let error = connection.initialize().await.expect_err("non json line");
            assert_eq!(error, AcpError::InitializeTimeout);
            assert_eq!(error.tag(), "initialize-timeout");
            connection.close().expect("close");
        },
    );
}

#[test]
// Spec 05 B112, B113, E18. An over-bound line for session/new reports a closed transport.
fn b112_b113_e18_line_over_bound_on_session_new_reports_transport_closed() {
    let folder = folder();
    run_raw_scenario(
        |peer| {
            raw_failing_session_call_peer(
                peer,
                false,
                SessionCallFailure::Line("a".repeat(MAX_AGENT_LINE_BYTES + 1)),
            )
        },
        AcpOptions::default(),
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _outcome = connection.initialize().await.expect("initialize");
            let error = connection
                .open_session(&folder)
                .await
                .expect_err("over bound session new reply");
            assert_eq!(error, AcpError::TransportClosed);
            assert_eq!(error.tag(), "transport-closed");
            let close_error = connection.close().expect_err("close");
            assert_eq!(close_error.tag(), "transport-closed");
        },
    );
}

#[test]
// Spec 05 B112, B113, E18. An over-bound line for session/load reports a closed transport.
fn b112_b113_e18_line_over_bound_on_session_load_reports_transport_closed() {
    let folder = folder();
    run_raw_scenario(
        |peer| {
            raw_failing_session_call_peer(
                peer,
                true,
                SessionCallFailure::Line("a".repeat(MAX_AGENT_LINE_BYTES + 1)),
            )
        },
        AcpOptions::default(),
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _outcome = connection.initialize().await.expect("initialize");
            let error = connection
                .reactivate_session("native-load", &folder, false)
                .await
                .expect_err("over bound session load reply");
            assert_eq!(error, AcpError::TransportClosed);
            assert_eq!(error.tag(), "transport-closed");
            let close_error = connection.close().expect_err("close");
            assert_eq!(close_error.tag(), "transport-closed");
        },
    );
}

#[test]
// Spec 05 E4, E18. Agent output close during session/new reports a closed transport.
fn e4_e18_output_close_during_session_new_reports_transport_closed() {
    let folder = folder();
    run_raw_scenario(
        |peer| raw_failing_session_call_peer(peer, false, SessionCallFailure::Close),
        AcpOptions::default(),
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _outcome = connection.initialize().await.expect("initialize");
            let error = connection
                .open_session(&folder)
                .await
                .expect_err("output close during session new");
            assert_eq!(error, AcpError::TransportClosed);
            assert_eq!(error.tag(), "transport-closed");
            connection.close().expect("close");
        },
    );
}

#[test]
// Spec 05 E4, E18. Agent output close during session/load reports a closed transport.
fn e4_e18_output_close_during_session_load_reports_transport_closed() {
    let folder = folder();
    run_raw_scenario(
        |peer| raw_failing_session_call_peer(peer, true, SessionCallFailure::Close),
        AcpOptions::default(),
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _outcome = connection.initialize().await.expect("initialize");
            let error = connection
                .reactivate_session("native-load", &folder, false)
                .await
                .expect_err("output close during session load");
            assert_eq!(error, AcpError::TransportClosed);
            assert_eq!(error.tag(), "transport-closed");
            connection.close().expect("close");
        },
    );
}
