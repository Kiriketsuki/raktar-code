mod support;

use agent_client_protocol::v1::schema::{
    Diff, PermissionOptionKind, SessionUpdate, StopReason, ToolCallContent, ToolCallId,
    ToolCallLocation, ToolCallUpdate, ToolCallUpdateFields, ToolKind,
};
use raktar_provider_acp::{
    AcpConnection, AcpOptions, ApprovalDecision, ApprovalRequest, ChangedPaths, PermissionMode,
    TurnEvent, TurnRequest, WorkStyle,
};
use support::turn::{
    PermissionScript, TurnScript, permission_option, run_turn_scenario, text_chunk,
};

fn normal() -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: "model".to_owned(),
        permission_mode: PermissionMode::AskFirst,
        work_style: WorkStyle::Normal,
    }
}

fn absolute_path(parts: &[&str]) -> String {
    let mut path = std::env::temp_dir();
    for part in parts {
        path.push(part);
    }
    path.to_string_lossy().into_owned()
}

fn permission_script(
    locations: Vec<String>,
    diff_paths: Vec<String>,
    raw_input: Option<serde_json::Value>,
    before: Vec<SessionUpdate>,
) -> support::scripted::ScriptOptions {
    support::scripted::ScriptOptions {
        turn: TurnScript::Permission {
            before,
            permission: PermissionScript {
                title: "Run tool".to_owned(),
                kind: ToolKind::Edit,
                locations,
                diff_paths,
                raw_input,
                options: vec![permission_option(
                    "allow-1",
                    PermissionOptionKind::AllowOnce,
                )],
            },
            after: vec![text_chunk("after")],
            stop_reason: StopReason::EndTurn,
        },
        ..support::scripted::ScriptOptions::default()
    }
}

async fn start_and_collect(connection: &mut AcpConnection) -> Vec<TurnEvent> {
    connection.start_turn(normal()).await.expect("start turn");
    let mut events = Vec::new();
    let mut answered = false;
    loop {
        let event = connection.next_turn_event().await.expect("turn event");
        if let TurnEvent::ApprovalRequest(request) = &event
            && !answered
        {
            connection
                .answer_approval(&request.request_id, ApprovalDecision::Approve)
                .expect("answer approval");
            answered = true;
        }
        let is_end = matches!(event, TurnEvent::End(_));
        events.push(event);
        if is_end {
            return events;
        }
    }
}

fn approval_request(events: &[TurnEvent]) -> &ApprovalRequest {
    events
        .iter()
        .find_map(|event| match event {
            TurnEvent::ApprovalRequest(request) => Some(request),
            _ => None,
        })
        .expect("approval request event")
}

fn known_paths(events: &[TurnEvent]) -> Vec<String> {
    match &approval_request(events).changed_paths {
        ChangedPaths::Known(paths) => paths.clone(),
        ChangedPaths::Unknown => panic!("changed paths must be known"),
    }
}

#[test]
fn b30_changed_paths_include_locations_and_diffs() {
    let inside = absolute_path(&["workspace", "inside.txt"]);
    let diff_path = absolute_path(&["outside", "diff.txt"]);
    let script = permission_script(
        vec![inside.clone()],
        vec![diff_path.clone()],
        None,
        Vec::new(),
    );
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        start_and_collect(connection).await
    });
    let paths = known_paths(&events);
    assert!(paths.contains(&inside));
    assert!(paths.contains(&diff_path));
}

#[test]
fn b30_changed_paths_include_input_path_fields() {
    let inside = absolute_path(&["workspace", "inside.txt"]);
    let input_path = absolute_path(&["outside", "input.txt"]);
    let script = permission_script(
        vec![inside.clone()],
        Vec::new(),
        Some(serde_json::json!({ "file_path": input_path })),
        Vec::new(),
    );
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        start_and_collect(connection).await
    });
    let paths = known_paths(&events);
    assert!(paths.contains(&inside));
    assert!(paths.contains(&input_path));
}

#[test]
fn b30_changed_paths_include_earlier_updates() {
    let inside = absolute_path(&["workspace", "inside.txt"]);
    let earlier_location = absolute_path(&["outside", "earlier-location.txt"]);
    let earlier_diff = absolute_path(&["outside", "earlier-diff.txt"]);
    let before = vec![
        SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            ToolCallId::new("scripted-tool"),
            ToolCallUpdateFields::new()
                .locations(vec![ToolCallLocation::new(earlier_location.as_str())]),
        )),
        SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            ToolCallId::new("scripted-tool"),
            ToolCallUpdateFields::new().content(vec![ToolCallContent::Diff(Diff::new(
                earlier_diff.as_str(),
                "earlier diff",
            ))]),
        )),
    ];
    let script = permission_script(vec![inside.clone()], Vec::new(), None, before);
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        start_and_collect(connection).await
    });
    let paths = known_paths(&events);
    assert!(paths.contains(&inside));
    assert!(paths.contains(&earlier_location));
    assert!(paths.contains(&earlier_diff));
}

#[test]
fn b30_changed_paths_keep_relative_paths() {
    let relative = "src/lib.rs".to_owned();
    let script = permission_script(vec![relative.clone()], Vec::new(), None, Vec::new());
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        start_and_collect(connection).await
    });
    assert_eq!(known_paths(&events), vec![relative]);
}

#[test]
// Spec 05 B190 and A68.
fn b190_changed_paths_read_only_top_level_primary_input_fields() {
    let inside = absolute_path(&["workspace", "inside.txt"]);
    let fields = [
        "path",
        "filePath",
        "file_path",
        "relativePath",
        "filename",
        "fileName",
        "newPath",
        "oldPath",
    ];
    let expected: Vec<String> = fields
        .iter()
        .map(|field| {
            if *field == "path" {
                inside.clone()
            } else {
                absolute_path(&["outside", &format!("{field}.txt")])
            }
        })
        .collect();
    let mut raw_input = serde_json::Map::new();
    for (field, path) in fields.iter().zip(&expected) {
        raw_input.insert((*field).to_owned(), serde_json::Value::String(path.clone()));
    }
    let script = permission_script(
        Vec::new(),
        Vec::new(),
        Some(serde_json::Value::Object(raw_input)),
        Vec::new(),
    );
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        start_and_collect(connection).await
    });
    let paths = known_paths(&events);
    for (field, path) in fields.iter().zip(&expected) {
        if matches!(*field, "path" | "filePath" | "file_path") {
            assert!(paths.contains(path), "missing path {path}");
        } else {
            assert!(!paths.contains(path), "guard path {field} counts");
        }
    }
}

#[test]
// Spec 05 B191 and A68.
fn b191_blank_or_nul_location_counts_as_unknown() {
    let inside = absolute_path(&["workspace", "inside.txt"]);
    let nul_path = format!("{inside}\0");
    for location in [String::new(), nul_path] {
        let script = permission_script(vec![location], Vec::new(), None, Vec::new());
        let (events, _log) =
            run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
                start_and_collect(connection).await
            });
        assert_eq!(
            approval_request(&events).changed_paths,
            ChangedPaths::Unknown
        );
    }
}

#[test]
// Spec 05 B191, spec 12 B3 and the differential run D.
fn d_unknown_path_forms_set_mark_and_keep_text() {
    let mut forms = vec![
        "~/outside.txt".to_owned(),
        "https://example.com/file.txt".to_owned(),
        "C:relative.txt".to_owned(),
    ];
    if cfg!(windows) {
        let mut colon = absolute_path(&["workspace", "file.txt"]);
        colon.push_str(":hidden");
        forms.push(colon);
    } else {
        forms.push("sub\\file.txt".to_owned());
    }
    for path in forms {
        let script = permission_script(vec![path.clone()], Vec::new(), None, Vec::new());
        let (events, _log) =
            run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
                start_and_collect(connection).await
            });
        let request = approval_request(&events);
        assert_eq!(request.changed_paths, ChangedPaths::Unknown, "form {path}");
        assert!(request.paths_unknown, "form {path}");
        assert!(request.readable_paths.contains(&path), "form {path}");
    }
    let nul = format!("{}\0hidden", absolute_path(&["workspace", "file.txt"]));
    let script = permission_script(vec![nul.clone()], Vec::new(), None, Vec::new());
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        start_and_collect(connection).await
    });
    let request = approval_request(&events);
    assert_eq!(request.changed_paths, ChangedPaths::Unknown);
    assert!(request.paths_unknown);
    let expected = nul.replace('\0', "\u{FFFD}");
    assert!(request.readable_paths.contains(&expected), "nul path");
}
