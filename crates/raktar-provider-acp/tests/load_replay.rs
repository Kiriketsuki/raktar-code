mod support;

use std::path::Path;

use agent_client_protocol::v1::schema::StopReason;
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, ActivityBody, ActivityItemChange, ActivityKind,
    PermissionMode, TurnEvent, TurnRequest, TurnStatus, WorkStyle,
};
use support::scripted::{ScriptOptions, run_scripted_scenario};
use support::turn::{TurnScript, text_chunk, thought_chunk};

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");

fn normal() -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: "default".to_owned(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::Normal,
    }
}

async fn collect_events(connection: &mut AcpConnection) -> Vec<TurnEvent> {
    support::timeout::with_timeout(async {
        let mut events = Vec::new();
        loop {
            let event = connection.next_turn_event().await.expect("turn event");
            let is_end = matches!(event, TurnEvent::End(_));
            events.push(event);
            if is_end {
                return events;
            }
        }
    })
    .await
}

fn reasoning_text(events: &[TurnEvent]) -> String {
    events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Activity(change) if change.kind == ActivityKind::Reasoning => {
                text_of(change)
            }
            _ => None,
        })
        .collect()
}

fn text_of(change: &ActivityItemChange) -> Option<&str> {
    match &change.body {
        ActivityBody::TextPart { text } => Some(text.as_str()),
        _ => None,
    }
}

#[test]
// Spec 05 B84 and A23. A thought replayed by session/load is not shown again.
fn spec05_a23_b84_loaded_session_does_not_replay_thought() {
    let script = ScriptOptions {
        load_session: true,
        replay_updates: vec![
            thought_chunk("replayed thought"),
            text_chunk("replayed message"),
        ],
        turn: TurnScript::Updates {
            updates: vec![thought_chunk("new thought")],
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    };
    let folder = Path::new(FOLDER);
    let (events, _log) = run_scripted_scenario(script, AcpOptions::default(), {
        let folder = folder.to_path_buf();
        async move |connection: Result<AcpConnection, AcpError>| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            connection
                .reactivate_session("native-load-thought", &folder, true)
                .await
                .expect("reactivate");
            connection.start_turn(normal()).await.expect("start turn");
            collect_events(&mut connection).await
        }
    });
    assert_eq!(reasoning_text(&events), "new thought");
    let end = events
        .iter()
        .find_map(|event| match event {
            TurnEvent::End(end) => Some(end),
            _ => None,
        })
        .expect("turn end");
    assert_eq!(end.status, TurnStatus::Completed);
}
