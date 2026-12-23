use std::fs;
use std::sync::Arc;

use crate::common::rig::{Rig, TestClock};
use crate::common::{WAIT_TIMEOUT, unique_name};
use raktar_core::LOCAL_PROVIDER_ID;
use raktar_messages::{LocalAgentEnvironmentVariable, LocalAgentSettings, to_text};
use raktar_server::command_task::SettingsSaveOutcome;
use raktar_server::environment_parts::local_agent_settings;
use raktar_server::state_home;
use raktar_server::value_records::{read_value_record, value_record_path};
use raktar_store::{EventFilter, Store};
use serde_json::json;

use super::BASE_SECONDS;
use super::support::{
    expect_frame, files_containing, helper_settings, open_socket, plain_settings, session_token,
    stored_events, stored_replies, subscribe_environment,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b189_b190_b191_b196_b162_sensitive_value_redacts_surfaces() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("sensitive-a53", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let session = session_token(rig.port);
    let mut client = open_socket(rig.port, &session);
    subscribe_environment(&mut client);
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.payload["local_agent_settings"], json!([]));
    let secret = format!("LONG-SECRET-VALUE-{}", unique_name("text"));
    let mut settings = helper_settings(&rig.home.path.join("report.txt"));
    settings.environment.push(LocalAgentEnvironmentVariable {
        name: "SECRET".to_string(),
        value: secret.clone(),
        sensitive: true,
        redacted: false,
    });
    let outcome = tokio::time::timeout(
        WAIT_TIMEOUT,
        rig.system
            .handle()
            .save_local_agent_settings("cmd-secret", settings.clone()),
    )
    .await
    .expect("save timeout")
    .expect("save outcome");
    let saved = match outcome {
        SettingsSaveOutcome::Saved(saved) => saved,
        other => panic!("save must be accepted: {other:?}"),
    };
    assert_eq!(saved.environment[1].name, "SECRET");
    assert_eq!(saved.environment[1].value, "");
    assert!(saved.environment[1].sensitive);
    assert!(saved.environment[1].redacted);
    assert!(!to_text(&saved).expect("saved text").contains(&secret));
    let update = expect_frame(&mut client);
    assert_eq!(update.kind, raktar_wire::EnvelopeKind::Update);
    assert_eq!(update.payload["part"], "local_agent_settings");
    assert_eq!(
        update.payload["value"][0]["environment_variables"][1],
        json!({"name": "SECRET", "sensitive": true, "redacted": true})
    );
    assert!(!update.payload.to_string().contains(&secret));
    let mut fresh_client = open_socket(rig.port, &session);
    subscribe_environment(&mut fresh_client);
    let fresh = expect_frame(&mut fresh_client);
    assert_eq!(
        fresh.payload["local_agent_settings"][0]["environment_variables"][1],
        json!({"name": "SECRET", "sensitive": true, "redacted": true})
    );
    assert!(!fresh.payload.to_string().contains(&secret));
    let view = local_agent_settings(&rig.system.store_handle())
        .await
        .expect("settings view");
    assert_eq!(view[0].environment_variables[1].value, None);
    assert!(view[0].environment_variables[1].sensitive);
    assert!(view[0].environment_variables[1].redacted);
    let events = rig
        .system
        .handle()
        .read_events(EventFilter::default())
        .await
        .expect("events");
    for event in &events {
        assert!(!event.payload.to_string().contains(&secret));
    }
    let records = rig
        .system
        .store_handle()
        .read_command_records()
        .await
        .expect("records");
    for record in &records {
        if let Some(reply) = &record.reply_text {
            assert!(!reply.contains(&secret));
        }
    }
    let value_path = value_record_path(&rig.home.path, LOCAL_PROVIDER_ID, "SECRET");
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, "SECRET").expect("read"),
        Some(secret.clone())
    );
    assert_eq!(fs::read_to_string(&value_path).expect("value file"), secret);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&value_path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
    assert_eq!(files_containing(&rig.home.path, &secret), vec![value_path]);
    let repeat = rig
        .system
        .handle()
        .save_local_agent_settings("cmd-secret", settings)
        .await
        .expect("repeat save");
    assert_eq!(repeat, SettingsSaveOutcome::Saved(saved));
    let events_after = rig
        .system
        .handle()
        .read_events(EventFilter::default())
        .await
        .expect("events");
    assert_eq!(events_after.len(), events.len());
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a54_b192_b193_b194_save_rules_delete_and_replace_value_records() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("sensitive-a54", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let handle = rig.system.handle();
    let mut settings = plain_settings("agent", &[]);
    settings.environment.push(LocalAgentEnvironmentVariable {
        name: "PRIMARY".to_string(),
        value: "plain-old".to_string(),
        sensitive: false,
        redacted: false,
    });
    handle
        .save_local_agent_settings("cmd-plain", settings.clone())
        .await
        .expect("plain save");
    settings.environment[0].sensitive = true;
    settings.environment[0].value = "first-secret".to_string();
    settings.environment[0].redacted = false;
    handle
        .save_local_agent_settings("cmd-first", settings.clone())
        .await
        .expect("first secret");
    {
        let store = Store::open(state_home::database_path(&rig.home.path)).expect("store");
        assert!(
            !stored_events(&store)
                .iter()
                .any(|(_, text)| text.contains("plain-old"))
        );
        assert!(!stored_replies(&store).iter().any(|(_, reply)| {
            reply
                .as_deref()
                .is_some_and(|text| text.contains("plain-old"))
        }));
    }
    let mut second = settings.clone();
    second.environment[0].value = "second-secret".to_string();
    handle
        .save_local_agent_settings("cmd-replace", second)
        .await
        .expect("replace");
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, "PRIMARY").expect("read"),
        Some("second-secret".to_string())
    );
    let mut redacted_request = settings.clone();
    redacted_request.environment[0].value = "ignored-beside-flag".to_string();
    redacted_request.environment[0].redacted = true;
    handle
        .save_local_agent_settings("cmd-redacted", redacted_request)
        .await
        .expect("redacted save");
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, "PRIMARY").expect("read"),
        Some("second-secret".to_string())
    );
    let base = LocalAgentSettings {
        enabled: true,
        display_name: None,
        executable: "agent".to_string(),
        arguments: Vec::new(),
        environment: vec![LocalAgentEnvironmentVariable {
            name: "PRIMARY".to_string(),
            value: String::new(),
            sensitive: true,
            redacted: true,
        }],
    };
    let step_values = [
        "step-remove-value",
        "step-plain-value",
        "step-rename-value",
        "step-empty-value",
    ];
    for (index, step_value) in step_values.iter().copied().enumerate() {
        let mut with_second = base.clone();
        with_second.environment.push(LocalAgentEnvironmentVariable {
            name: "SECOND".to_string(),
            value: step_value.to_string(),
            sensitive: true,
            redacted: false,
        });
        handle
            .save_local_agent_settings(&format!("cmd-step-{}-save", index + 1), with_second)
            .await
            .expect("step save");
        let next = match index {
            0 => base.clone(),
            1 => {
                let mut next = base.clone();
                next.environment.push(LocalAgentEnvironmentVariable {
                    name: "SECOND".to_string(),
                    value: String::new(),
                    sensitive: false,
                    redacted: true,
                });
                next
            }
            2 => {
                let mut next = base.clone();
                next.environment.push(LocalAgentEnvironmentVariable {
                    name: "RENAMED".to_string(),
                    value: String::new(),
                    sensitive: true,
                    redacted: true,
                });
                next
            }
            _ => {
                let mut next = base.clone();
                next.environment.push(LocalAgentEnvironmentVariable {
                    name: "SECOND".to_string(),
                    value: String::new(),
                    sensitive: true,
                    redacted: false,
                });
                next
            }
        };
        let outcome = handle
            .save_local_agent_settings(&format!("cmd-step-{}", index + 1), next)
            .await
            .expect("step removal");
        let saved = match outcome {
            SettingsSaveOutcome::Saved(saved) => saved,
            other => panic!("step save must pass: {other:?}"),
        };
        assert!(!to_text(&saved).expect("saved").contains(step_value));
        assert_eq!(
            read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, "SECOND").expect("read"),
            None,
            "step {index} must delete SECOND"
        );
        let hits = files_containing(&rig.home.path, step_value);
        assert!(hits.is_empty(), "step {index} left value: {hits:?}");
        let store = Store::open(state_home::database_path(&rig.home.path)).expect("store");
        assert!(
            !stored_events(&store)
                .iter()
                .any(|(_, text)| text.contains(step_value))
        );
        assert!(!stored_replies(&store).iter().any(|(_, reply)| {
            reply
                .as_deref()
                .is_some_and(|text| text.contains(step_value))
        }));
    }
    let mut final_settings = base;
    final_settings.environment[0].value = "final-secret".to_string();
    final_settings.environment[0].redacted = false;
    handle
        .save_local_agent_settings("cmd-final", final_settings)
        .await
        .expect("final save");
    let Rig {
        home,
        mut server,
        mut system,
        ..
    } = rig;
    server.shutdown().await;
    system.shutdown().await;
    for old in ["plain-old", "first-secret", "second-secret"]
        .into_iter()
        .chain(step_values.into_iter())
    {
        let hits = files_containing(&home.path, old);
        assert!(hits.is_empty(), "old value {old} remains: {hits:?}");
    }
    let final_hits = files_containing(&home.path, "final-secret");
    let expected = value_record_path(&home.path, LOCAL_PROVIDER_ID, "PRIMARY");
    assert_eq!(final_hits, vec![expected]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a56_b197_save_plain_then_sensitive_redacts_older_event_and_reply() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("sensitive-a56-b197", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let handle = rig.system.handle();
    let mut settings = plain_settings("agent", &[]);
    settings.environment.push(LocalAgentEnvironmentVariable {
        name: "PLAIN".to_string(),
        value: "plain-value-x".to_string(),
        sensitive: false,
        redacted: false,
    });
    handle
        .save_local_agent_settings("cmd-plain", settings.clone())
        .await
        .expect("plain save");
    let before_store = Store::open(state_home::database_path(&rig.home.path)).expect("store");
    let before_events = before_store
        .read_events(&EventFilter::default())
        .expect("events");
    assert_eq!(before_events.len(), 1);
    let before_event = &before_events[0];
    let before_event_fields = (
        before_event.seq,
        before_event.event_id.clone(),
        before_event.stream_position,
        before_event.event_type.clone(),
        before_event.occurred_at,
    );
    let before_reply = before_store
        .command_record("cmd-plain")
        .expect("record")
        .expect("stored reply");
    settings.environment[0].sensitive = true;
    settings.environment[0].value = "sensitive-value-y".to_string();
    handle
        .save_local_agent_settings("cmd-sensitive", settings)
        .await
        .expect("sensitive save");
    let store = Store::open(state_home::database_path(&rig.home.path)).expect("store");
    let after_events = store.read_events(&EventFilter::default()).expect("events");
    assert_eq!(after_events.len(), before_events.len() + 1);
    let after_event = after_events
        .iter()
        .find(|event| event.seq == before_event.seq)
        .expect("old event stays");
    assert_eq!(
        (
            after_event.seq,
            after_event.event_id.clone(),
            after_event.stream_position,
            after_event.event_type.clone(),
            after_event.occurred_at,
        ),
        before_event_fields
    );
    for event in &after_events {
        assert!(!event.payload.contains("plain-value-x"));
        assert!(!event.payload.contains("sensitive-value-y"));
    }
    let after_reply = store
        .command_record("cmd-plain")
        .expect("record")
        .expect("stored reply");
    assert_eq!(after_reply.command_id, before_reply.command_id);
    assert_eq!(after_reply.outcome_sequence, before_reply.outcome_sequence);
    assert_eq!(after_reply.accepted_at, before_reply.accepted_at);
    assert_eq!(after_reply.command_name, before_reply.command_name);
    for record in store.command_records().expect("records") {
        if let Some(reply) = &record.reply_text {
            assert!(!reply.contains("plain-value-x"));
            assert!(!reply.contains("sensitive-value-y"));
        }
    }
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, "PLAIN").expect("read"),
        Some("sensitive-value-y".to_string())
    );
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn f3_b197_three_save_plain_remove_sensitive_redacts_old_copies() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("sensitive-f3-b197", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let handle = rig.system.handle();
    let mut plain = plain_settings("agent", &[]);
    plain.environment.push(LocalAgentEnvironmentVariable {
        name: "PLAIN".to_string(),
        value: "old-plain-value".to_string(),
        sensitive: false,
        redacted: false,
    });
    handle
        .save_local_agent_settings("cmd-f3-plain", plain)
        .await
        .expect("plain save");
    handle
        .save_local_agent_settings("cmd-f3-remove", plain_settings("agent", &[]))
        .await
        .expect("remove plain save");
    let mut sensitive = plain_settings("agent", &[]);
    sensitive.environment.push(LocalAgentEnvironmentVariable {
        name: "PLAIN".to_string(),
        value: "new-sensitive-value".to_string(),
        sensitive: true,
        redacted: false,
    });
    handle
        .save_local_agent_settings("cmd-f3-sensitive", sensitive)
        .await
        .expect("sensitive save");
    let store = Store::open(state_home::database_path(&rig.home.path)).expect("store");
    for event in store.read_events(&EventFilter::default()).expect("events") {
        assert!(!event.payload.contains("old-plain-value"));
        assert!(!event.payload.contains("new-sensitive-value"));
    }
    for record in store.command_records().expect("records") {
        if let Some(reply) = &record.reply_text {
            assert!(!reply.contains("old-plain-value"));
            assert!(!reply.contains("new-sensitive-value"));
        }
    }
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, "PLAIN").expect("read"),
        Some("new-sensitive-value".to_string())
    );
    rig.shutdown().await;
}
