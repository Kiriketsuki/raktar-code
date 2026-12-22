mod support;

use std::path::PathBuf;

use agent_client_protocol::v1::schema::{
    ConfigOptionUpdate, SessionConfigOption, SessionConfigOptionCategory, SessionConfigSelectGroup,
    SessionConfigSelectOption, SessionConfigSelectOptions, SessionUpdate, StopReason,
};
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, SessionStart, TurnEnd, TurnEvent, TurnRequest, TurnStatus,
    WorkStyle,
};

use support::scripted::{ScriptOptions, run_scripted_scenario};
use support::turn::{TurnScript, run_turn_scenario};

const OVER_256_MODELS: usize = 257;
const GROUPED_MODELS: usize = 300;
const GROUP_COUNT: usize = 3;

fn scripted_folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn select_option(
    id: &str,
    name: &str,
    current: &str,
    choices: Vec<SessionConfigSelectOption>,
) -> SessionConfigOption {
    SessionConfigOption::select(
        id.to_owned(),
        name.to_owned(),
        current.to_owned(),
        SessionConfigSelectOptions::Ungrouped(choices),
    )
}

fn choice(value: &str, name: &str) -> SessionConfigSelectOption {
    SessionConfigSelectOption::new(value.to_owned(), name.to_owned())
}

fn model_option(
    id: &str,
    current: &str,
    choices: Vec<SessionConfigSelectOption>,
) -> SessionConfigOption {
    select_option(id, "Model", current, choices).category(SessionConfigOptionCategory::Model)
}

fn model_choices(count: usize, prefix: &str) -> Vec<SessionConfigSelectOption> {
    (0..count)
        .map(|index| choice(&format!("{prefix}-{index}"), &format!("Model {index}")))
        .collect()
}

fn grouped_model_choices(count: usize) -> Vec<SessionConfigSelectGroup> {
    let per_group = count / GROUP_COUNT;
    (0..GROUP_COUNT)
        .map(|group_index| {
            let options = (0..per_group)
                .map(|offset| {
                    let index = group_index * per_group + offset;
                    choice(&format!("m-{index}"), &format!("Model {index}"))
                })
                .collect();
            SessionConfigSelectGroup::new(
                format!("group-{group_index}"),
                format!("Group {group_index}"),
                options,
            )
        })
        .collect()
}

fn grouped_model_option(id: &str, current: &str) -> SessionConfigOption {
    SessionConfigOption::select(
        id.to_owned(),
        "Model",
        current.to_owned(),
        SessionConfigSelectOptions::Grouped(grouped_model_choices(GROUPED_MODELS)),
    )
    .category(SessionConfigOptionCategory::Model)
}

fn collaboration_mode_option() -> SessionConfigOption {
    select_option(
        "collab",
        "Collaboration",
        "code",
        vec![choice("code", "Code")],
    )
    .category(SessionConfigOptionCategory::Other(
        "collaboration_mode".to_owned(),
    ))
}

fn speed_option() -> SessionConfigOption {
    select_option(
        "speed",
        "Speed",
        "fast",
        vec![choice("slow", "Slow"), choice("fast", "Fast")],
    )
    .category(SessionConfigOptionCategory::Speed)
}

fn open_with(options: Vec<SessionConfigOption>) -> SessionStart {
    let folder = scripted_folder();
    let script = ScriptOptions {
        config_options: Some(options),
        ..ScriptOptions::default()
    };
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
    session
}

fn normal(model: &str) -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: model.to_owned(),
        permission_mode: raktar_provider_acp::PermissionMode::Unrestricted,
        work_style: WorkStyle::Normal,
    }
}

async fn run_turn(connection: &mut AcpConnection, model: &str) -> TurnEnd {
    connection
        .start_turn(normal(model))
        .await
        .expect("start turn");
    support::timeout::with_timeout(async {
        loop {
            let event = connection.next_turn_event().await.expect("turn event");
            if let TurnEvent::End(end) = event {
                return end;
            }
        }
    })
    .await
}

fn config_values(log: &support::scripted::ScriptLog) -> Vec<(String, String)> {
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

#[test]
// Spec 05 B163 to B167, A52. Input limits row: New conversation and Reactivate conversation: session id and model list.
fn a52_model_option_reads_first_nonblank_model_option_and_hides_model_categories() {
    let first_blank = select_option("   ", "Blank", "blank-0", vec![choice("blank-0", "Blank")])
        .category(SessionConfigOptionCategory::Model);
    let third = model_option(
        "model-third",
        "third-only",
        vec![choice("third-only", "Third")],
    );
    let script = ScriptOptions {
        config_options: Some(vec![
            first_blank,
            grouped_model_option("model", "m-0"),
            third,
            collaboration_mode_option(),
            speed_option(),
        ]),
        ..ScriptOptions::default()
    };
    let ((first_end, third_error), log) = run_turn_scenario(
        script,
        AcpOptions::default(),
        async |connection, session| {
            assert_eq!(session.models.models.len(), GROUPED_MODELS);
            for (index, model) in session.models.models.iter().enumerate() {
                assert_eq!(model.id, format!("m-{index}"));
            }
            assert_eq!(session.models.current.as_deref(), Some("m-0"));
            let config_ids: Vec<&str> = session
                .config_options
                .iter()
                .map(|option| option.id.as_str())
                .collect();
            assert_eq!(config_ids, ["speed"]);
            assert!(session.config_options.iter().all(|option| {
                option.category.as_deref() != Some("model")
                    && option.category.as_deref() != Some("collaboration_mode")
            }));
            let first_end = run_turn(connection, "m-299").await;
            let third_error = connection
                .start_turn(normal("third-only"))
                .await
                .expect_err("third model option is not the model option");
            (first_end, third_error)
        },
    );
    assert_eq!(first_end.status, TurnStatus::Completed);
    assert_eq!(
        third_error,
        AcpError::ModelNotAdvertised {
            model: "third-only".to_owned()
        }
    );
    let log = log.lock().expect("script log");
    assert_eq!(log.prompt_requests.len(), 1);
    assert_eq!(
        config_values(&log),
        vec![("model".to_owned(), "m-299".to_owned())]
    );
}

#[test]
// Spec 05 B163 to B166, A52. Input limits row: New conversation and Reactivate conversation: session id and model list.
fn a52_config_update_replaces_the_model_list() {
    let updated = vec![model_option(
        "model",
        "m-1",
        model_choices(GROUPED_MODELS + 1, "m"),
    )];
    let script = ScriptOptions {
        config_options: Some(vec![model_option(
            "model",
            "m-0",
            model_choices(GROUPED_MODELS, "m"),
        )]),
        turn: TurnScript::Updates {
            updates: vec![SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(
                updated,
            ))],
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    };
    let ((first, second), log) =
        run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
            let first = run_turn(connection, "m-299").await;
            let second = run_turn(connection, "m-300").await;
            (first, second)
        });
    assert_eq!(first.status, TurnStatus::Completed);
    assert_eq!(second.status, TurnStatus::Completed);
    let log = log.lock().expect("script log");
    assert_eq!(
        config_values(&log),
        vec![
            ("model".to_owned(), "m-299".to_owned()),
            ("model".to_owned(), "m-300".to_owned())
        ]
    );
}

#[test]
// Spec 05 B163 to B166, A52. Input limits row: New conversation and Reactivate conversation: session id and model list.
fn a52_changed_option_reply_replaces_the_model_list() {
    let script = ScriptOptions {
        config_options: Some(vec![model_option(
            "model",
            "m-0",
            model_choices(GROUPED_MODELS, "m"),
        )]),
        config_reply_options: Some(vec![model_option(
            "model",
            "m-1",
            model_choices(GROUPED_MODELS + 1, "m"),
        )]),
        ..ScriptOptions::default()
    };
    let ((first, second), log) =
        run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
            let first = run_turn(connection, "m-299").await;
            let second = run_turn(connection, "m-300").await;
            (first, second)
        });
    assert_eq!(first.status, TurnStatus::Completed);
    assert_eq!(second.status, TurnStatus::Completed);
    let log = log.lock().expect("script log");
    assert_eq!(
        config_values(&log),
        vec![
            ("model".to_owned(), "m-299".to_owned()),
            ("model".to_owned(), "m-300".to_owned())
        ]
    );
}

#[test]
// Spec 05 B163, B164, B165. Input limits row: New conversation and Reactivate conversation: session id and model list.
fn b165_model_list_keeps_65_and_257_choices_raw() {
    for count in [65, OVER_256_MODELS] {
        let session = open_with(vec![model_option(
            "model",
            &format!("m-{}", count - 1),
            model_choices(count, "m"),
        )]);
        assert_eq!(session.models.models.len(), count);
        for (index, model) in session.models.models.iter().enumerate() {
            assert_eq!(model.id, format!("m-{index}"));
            assert_eq!(model.name, format!("Model {index}"));
        }
        assert_eq!(session.models.current, Some(format!("m-{}", count - 1)));
        assert!(session.config_options.is_empty());
    }
}

#[test]
// Spec 05 B163 to B166. Input limits row: New conversation and Reactivate conversation: session id and model list.
fn b166_turn_model_check_accepts_model_past_entry_256() {
    let script = ScriptOptions {
        config_options: Some(vec![model_option(
            "model",
            "m-0",
            model_choices(OVER_256_MODELS, "m"),
        )]),
        ..ScriptOptions::default()
    };
    let (end, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        run_turn(connection, "m-256").await
    });
    assert_eq!(end.status, TurnStatus::Completed);
    let log = log.lock().expect("script log");
    assert_eq!(
        config_values(&log),
        vec![("model".to_owned(), "m-256".to_owned())]
    );
}

#[test]
// Spec 05 B163 to B166. Input limits row: New conversation and Reactivate conversation: session id and model list.
fn b166_turn_model_check_accepts_model_id_with_outer_white_space() {
    let script = ScriptOptions {
        config_options: Some(vec![model_option(
            "model",
            "other-model",
            vec![choice("  spaced-model  ", "Spaced")],
        )]),
        ..ScriptOptions::default()
    };
    let (end, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        run_turn(connection, "  spaced-model  ").await
    });
    assert_eq!(end.status, TurnStatus::Completed);
}

#[test]
// Spec 05 B167. Input limits row: New conversation and Reactivate conversation: session id and model list.
fn b167_hides_every_model_and_collaboration_mode_option() {
    let second = model_option("model-2", "a", vec![choice("a", "A")]);
    let session = open_with(vec![
        model_option("model-1", "b", vec![choice("b", "B")]),
        second,
        collaboration_mode_option(),
        speed_option(),
    ]);
    let ids: Vec<&str> = session
        .config_options
        .iter()
        .map(|option| option.id.as_str())
        .collect();
    assert_eq!(ids, ["speed"]);
    assert_eq!(session.config_options[0].category.as_deref(), Some("speed"));
}
