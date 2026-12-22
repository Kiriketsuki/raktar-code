mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{AuthMethod, AuthMethodAgent};
use raktar_provider_acp::{AcpError, AcpOptions, CapabilityReport};

use support::scripted::{
    ScriptOptions, flat_model_options, grouped_model_options, run_scripted_scenario,
};
use support::transport::{
    raw_close_after_first_request, raw_delete_timeout_peer, raw_malformed_response,
    raw_silent_peer, run_raw_scenario,
};

fn scripted_folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn initialize_records_agent_identity_and_client_capabilities() {
    let script = ScriptOptions {
        agent_name: "scripted-agent".to_owned(),
        agent_version: "2.4.1".to_owned(),
        ..ScriptOptions::default()
    };
    let (outcome, log) = run_scripted_scenario(script, AcpOptions::default(), async |connection| {
        let mut connection = connection.expect("connection");
        let outcome = connection.initialize().await.expect("initialize");
        connection.close().expect("close");
        outcome
    });

    assert_eq!(outcome.agent.name.as_deref(), Some("scripted-agent"));
    assert_eq!(outcome.agent.version.as_deref(), Some("2.4.1"));
    assert!(outcome.auth_methods.is_empty());
    assert_eq!(outcome.capabilities, CapabilityReport::base());

    let log = log.lock().expect("script log");
    assert_eq!(log.initialize_requests.len(), 1);
    let request = &log.initialize_requests[0];
    assert_eq!(request.protocol_version, ProtocolVersion::V1);
    assert!(!request.client_capabilities.fs.read_text_file);
    assert!(!request.client_capabilities.fs.write_text_file);
    assert!(!request.client_capabilities.terminal);
    let client_info = request.client_info.as_ref().expect("client info");
    assert_eq!(client_info.name, "raktar-code");
    assert_eq!(client_info.version, env!("CARGO_PKG_VERSION"));
}

#[test]
fn b81_e3_initialize_timeout_reports_its_own_tag() {
    let options = AcpOptions {
        initialize_timeout: Duration::from_millis(30),
        ..AcpOptions::default()
    };
    run_raw_scenario(raw_silent_peer, options, async |connection| {
        let mut connection = connection.expect("connection");
        let error = connection
            .initialize()
            .await
            .expect_err("initialize timeout");
        assert_eq!(error, AcpError::InitializeTimeout);
        assert_eq!(error.tag(), "initialize-timeout");
        connection.close().expect("close");
    });
}

#[test]
fn open_session_returns_native_id_and_models() {
    let script = ScriptOptions {
        new_session_id: "native-42".to_owned(),
        config_options: flat_model_options("model-b", &[("model-a", "Alpha"), ("model-b", "Beta")]),
        ..ScriptOptions::default()
    };
    let folder = scripted_folder();
    let (session, log) = run_scripted_scenario(script, AcpOptions::default(), {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let session = connection
                .open_session(&folder)
                .await
                .expect("open session");
            connection.close().expect("close");
            session
        }
    });

    assert_eq!(session.native_conversation_id, "native-42");
    assert_eq!(session.models.models.len(), 2);
    assert_eq!(session.models.models[0].id, "model-a");
    assert_eq!(session.models.models[0].name, "Alpha");
    assert_eq!(session.models.models[1].id, "model-b");
    assert_eq!(session.models.models[1].name, "Beta");
    assert_eq!(session.models.current.as_deref(), Some("model-b"));
    assert!(session.capabilities.sessions.model_switch);
    assert!(session.capabilities.tools.mcp_tools);

    let log = log.lock().expect("script log");
    assert_eq!(log.new_session_requests.len(), 1);
    let request = &log.new_session_requests[0];
    assert_eq!(request.cwd, folder);
    assert!(request.mcp_servers.is_empty());
    assert!(request.additional_directories.is_empty());
}

#[test]
fn b15_wait_for_model_update_sees_an_update_before_subscription() {
    let script = ScriptOptions {
        post_new_session_config: flat_model_options(
            "model-b",
            &[("model-a", "Alpha"), ("model-b", "Beta")],
        ),
        ..ScriptOptions::default()
    };
    let folder = scripted_folder();
    let ((models, elapsed), _log) = run_scripted_scenario(script, AcpOptions::default(), {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let session = connection
                .open_session(&folder)
                .await
                .expect("open session");
            assert_eq!(session.models.models.len(), 0);
            for _ in 0..10 {
                yield_to_agent().await;
            }
            std::thread::sleep(Duration::from_millis(50));
            let started = Instant::now();
            let models = connection
                .wait_for_model_update(0, Duration::from_millis(500))
                .await;
            let elapsed = started.elapsed();
            connection.close().expect("close");
            (models, elapsed)
        }
    });
    assert!(elapsed < Duration::from_millis(250));
    assert_eq!(models.models.len(), 2);
    assert_eq!(models.current.as_deref(), Some("model-b"));
}

async fn yield_to_agent() {
    let mut yielded = false;
    futures::future::poll_fn(move |cx| {
        if yielded {
            std::task::Poll::Ready(())
        } else {
            yielded = true;
            cx.waker().wake_by_ref();
            std::task::Poll::Pending
        }
    })
    .await;
}

#[test]
fn open_session_reads_grouped_model_options_in_order() {
    let script = ScriptOptions {
        config_options: grouped_model_options(
            "model-2",
            &[
                ("fast", "Fast", &[("model-1", "Fast One")]),
                ("smart", "Smart", &[("model-2", "Smart Two")]),
            ],
        ),
        ..ScriptOptions::default()
    };
    let folder = scripted_folder();
    let (session, _log) = run_scripted_scenario(script, AcpOptions::default(), {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let session = connection
                .open_session(&folder)
                .await
                .expect("open session");
            connection.close().expect("close");
            session
        }
    });

    let ids: Vec<&str> = session
        .models
        .models
        .iter()
        .map(|model| model.id.as_str())
        .collect();
    let names: Vec<&str> = session
        .models
        .models
        .iter()
        .map(|model| model.name.as_str())
        .collect();
    assert_eq!(ids, ["model-1", "model-2"]);
    assert_eq!(names, ["Fast One", "Smart Two"]);
    assert_eq!(session.models.current.as_deref(), Some("model-2"));
    assert!(session.capabilities.sessions.model_switch);
}

#[test]
fn open_session_rejects_relative_folder() {
    let (error, log) = run_scripted_scenario(
        ScriptOptions::default(),
        AcpOptions::default(),
        async |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let error = connection
                .open_session(Path::new("relative/folder"))
                .await
                .expect_err("relative folder");
            connection.close().expect("close");
            error
        },
    );

    assert_eq!(error, AcpError::InvalidFolder);
    assert_eq!(error.tag(), "invalid-folder");
    assert!(
        log.lock()
            .expect("script log")
            .new_session_requests
            .is_empty()
    );
}

#[test]
fn session_calls_require_initialize_first() {
    let folder = scripted_folder();
    let (error, _log) = run_scripted_scenario(ScriptOptions::default(), AcpOptions::default(), {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let error = connection
                .open_session(&folder)
                .await
                .expect_err("not initialized");
            connection.close().expect("close");
            error
        }
    });

    assert_eq!(error, AcpError::NotInitialized);
    assert_eq!(error.tag(), "not-initialized");
}

#[test]
fn b83_reactivate_prefers_session_load_and_updates_worker_report() {
    let script = ScriptOptions {
        load_session: true,
        config_options: flat_model_options("model-l", &[("model-l", "Loaded")]),
        ..ScriptOptions::default()
    };
    let folder = scripted_folder();
    let (session, log) = run_scripted_scenario(script, AcpOptions::default(), {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let session = connection
                .reactivate_session("native-7", &folder)
                .await
                .expect("reactivate");
            connection.close().expect("close");
            session
        }
    });

    assert_eq!(session.native_conversation_id, "native-7");
    assert_eq!(session.models.current.as_deref(), Some("model-l"));
    assert!(session.capabilities.sessions.model_switch);
    assert!(session.capabilities.conversations.snapshot_read);
    assert!(session.capabilities.checkpoints.agent_reads_snapshot);
    assert!(session.capabilities.tools.mcp_tools);

    let log = log.lock().expect("script log");
    assert_eq!(log.load_requests.len(), 1);
    assert_eq!(log.load_requests[0].session_id.to_string(), "native-7");
    assert_eq!(log.load_requests[0].cwd, folder);
    assert!(log.resume_requests.is_empty());
}

#[test]
fn b83_reactivate_uses_session_resume_when_load_is_absent() {
    let script = ScriptOptions {
        resume: true,
        config_options: flat_model_options("model-r", &[("model-r", "Resumed")]),
        ..ScriptOptions::default()
    };
    let folder = scripted_folder();
    let (session, log) = run_scripted_scenario(script, AcpOptions::default(), {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let session = connection
                .reactivate_session("native-8", &folder)
                .await
                .expect("reactivate");
            connection.close().expect("close");
            session
        }
    });

    assert_eq!(session.native_conversation_id, "native-8");
    assert_eq!(session.models.current.as_deref(), Some("model-r"));
    assert!(!session.capabilities.conversations.snapshot_read);
    assert!(!session.capabilities.checkpoints.agent_reads_snapshot);
    assert!(session.capabilities.sessions.model_switch);
    assert!(session.capabilities.tools.mcp_tools);

    let log = log.lock().expect("script log");
    assert!(log.load_requests.is_empty());
    assert_eq!(log.resume_requests.len(), 1);
    assert_eq!(log.resume_requests[0].session_id.to_string(), "native-8");
    assert_eq!(log.resume_requests[0].cwd, folder);
}

#[test]
fn b83_reactivate_fails_when_agent_offers_neither_load_nor_resume() {
    let folder = scripted_folder();
    let (error, log) = run_scripted_scenario(ScriptOptions::default(), AcpOptions::default(), {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let error = connection
                .reactivate_session("native-9", &folder)
                .await
                .expect_err("missing reactivation");
            connection.close().expect("close");
            error
        }
    });

    assert_eq!(error, AcpError::ReactivationUnsupported);
    assert_eq!(error.tag(), "reactivation-unsupported");
    let log = log.lock().expect("script log");
    assert!(log.load_requests.is_empty());
    assert!(log.resume_requests.is_empty());
}

#[test]
fn delete_session_sends_request_when_agent_advertises_deletion() {
    let script = ScriptOptions {
        delete: true,
        ..ScriptOptions::default()
    };
    let folder = scripted_folder();
    let ((), log) = run_scripted_scenario(script, AcpOptions::default(), {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection
                .open_session(&folder)
                .await
                .expect("open session");
            connection
                .delete_session("native-10")
                .await
                .expect("delete session");
            connection.close().expect("close");
        }
    });

    let log = log.lock().expect("script log");
    assert_eq!(log.delete_requests.len(), 1);
    assert_eq!(log.delete_requests[0].session_id.to_string(), "native-10");
}

#[test]
fn delete_session_is_skipped_when_agent_does_not_advertise_deletion() {
    let folder = scripted_folder();
    let ((), log) = run_scripted_scenario(ScriptOptions::default(), AcpOptions::default(), {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection
                .open_session(&folder)
                .await
                .expect("open session");
            connection
                .delete_session("native-11")
                .await
                .expect("skip delete");
            connection.close().expect("close");
        }
    });

    assert!(log.lock().expect("script log").delete_requests.is_empty());
}

#[test]
fn delete_session_rejects_empty_id() {
    let folder = scripted_folder();
    let (error, log) = run_scripted_scenario(
        ScriptOptions {
            delete: true,
            ..ScriptOptions::default()
        },
        AcpOptions::default(),
        {
            let folder = folder.clone();
            async move |connection| {
                let mut connection = connection.expect("connection");
                let _initialize = connection.initialize().await.expect("initialize");
                let _session = connection
                    .open_session(&folder)
                    .await
                    .expect("open session");
                let error = connection.delete_session("").await.expect_err("empty id");
                connection.close().expect("close");
                error
            }
        },
    );

    assert_eq!(error, AcpError::InvalidSessionId);
    assert_eq!(error.tag(), "invalid-session-id");
    assert!(log.lock().expect("script log").delete_requests.is_empty());
}

#[test]
fn delete_session_times_out_with_injected_limit() {
    let options = AcpOptions {
        delete_timeout: Duration::from_millis(20),
        ..AcpOptions::default()
    };
    let folder = scripted_folder();
    let error = run_raw_scenario(raw_delete_timeout_peer, options, {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection
                .open_session(&folder)
                .await
                .expect("open session");
            let error = connection
                .delete_session("native-12")
                .await
                .expect_err("delete timeout");
            connection.close().expect("close");
            error
        }
    });

    assert_eq!(error, AcpError::DeleteTimeout);
    assert_eq!(error.tag(), "delete-timeout");
}

#[test]
fn sign_in_requirement_returns_advertised_method_names() {
    let script = ScriptOptions {
        auth_methods: vec![AuthMethod::Agent(AuthMethodAgent::new(
            "example-login",
            "Example login",
        ))],
        require_sign_in: true,
        ..ScriptOptions::default()
    };
    let folder = scripted_folder();
    let (error, _log) = run_scripted_scenario(script, AcpOptions::default(), {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let outcome = connection.initialize().await.expect("initialize");
            assert_eq!(outcome.auth_methods, ["Example login"]);
            let error = connection
                .open_session(&folder)
                .await
                .expect_err("sign in required");
            connection.close().expect("close");
            error
        }
    });

    assert_eq!(
        error,
        AcpError::SignInRequired {
            methods: vec!["Example login".to_owned()],
        }
    );
    assert_eq!(error.tag(), "sign-in-required");
    assert_eq!(error.sign_in_methods(), ["Example login"]);
}

#[test]
fn malformed_response_frame_reports_malformed_frame() {
    run_raw_scenario(
        raw_malformed_response,
        AcpOptions::default(),
        async |connection| {
            let mut connection = connection.expect("connection");
            let error = connection.initialize().await.expect_err("malformed frame");
            assert_eq!(error, AcpError::MalformedFrame);
            assert_eq!(error.tag(), "malformed-frame");
            connection.close().expect("close");
        },
    );
}

#[test]
fn end_of_file_reports_transport_closed() {
    run_raw_scenario(
        raw_close_after_first_request,
        AcpOptions::default(),
        async |connection| {
            let mut connection = connection.expect("connection");
            let error = connection.initialize().await.expect_err("end of file");
            assert_eq!(error, AcpError::TransportClosed);
            assert_eq!(error.tag(), "transport-closed");
            connection.close().expect("close");
        },
    );
}
