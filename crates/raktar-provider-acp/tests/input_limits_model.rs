mod support;

use std::path::PathBuf;

use agent_client_protocol::v1::schema::{
    ConfigOptionUpdate, SessionConfigOption, SessionConfigOptionCategory,
    SessionConfigSelectOption, SessionConfigSelectOptions, SessionUpdate,
};
use raktar_provider_acp::{
    AcpConnection, AcpOptions, ConfigChoice, ConfigOption, ConfigOptionKind, MAX_CHOICES,
    MAX_CONFIG_LABEL_CODE_UNITS, MAX_CONFIG_OPTIONS, SessionStart, TurnEnd, TurnEvent, TurnRequest,
    TurnStatus, WorkStyle,
};

use support::scripted::{ScriptOptions, run_scripted_scenario};
use support::turn::run_turn_scenario;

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

fn valid_options(count: usize) -> Vec<SessionConfigOption> {
    (0..count)
        .map(|index| {
            select_option(
                &format!("opt-{index}"),
                &format!("Option {index}"),
                "v",
                vec![choice("v", "Value")],
            )
        })
        .collect()
}

fn model_option_count(count: usize, prefix: &str) -> SessionConfigOption {
    model_option(
        "model",
        &format!("{prefix}-{}", count - 1),
        model_choices(count, prefix),
    )
}

fn select_kind(option: &ConfigOption) -> (&str, &[ConfigChoice]) {
    match &option.kind {
        ConfigOptionKind::Select { current, choices } => (current.as_str(), choices.as_slice()),
        other => panic!("expected select option, got {other:?}"),
    }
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

fn run_load(options: Vec<SessionConfigOption>, native_id: &str) -> SessionStart {
    let folder = scripted_folder();
    let native_id = native_id.to_owned();
    let script = ScriptOptions {
        load_session: true,
        replay_updates: vec![SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(
            options,
        ))],
        ..ScriptOptions::default()
    };
    let (session, _log) = run_scripted_scenario(script, AcpOptions::default(), {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let session = connection
                .reactivate_session(&native_id, &folder)
                .await
                .expect("reactivate");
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

#[test]
// Spec 05 B152, B153. Input limits row: New conversation and Reactivate conversation: session id and model list.
fn model_option_past_the_16_option_bound_keeps_models_and_skips_config_options() {
    let mut options = valid_options(MAX_CONFIG_OPTIONS);
    options.push(model_option(
        "model",
        "model-b",
        vec![choice("model-a", "Alpha"), choice("model-b", "Beta")],
    ));
    let session = open_with(options);
    assert_eq!(session.config_options.len(), MAX_CONFIG_OPTIONS);
    let config_ids: Vec<&str> = session
        .config_options
        .iter()
        .map(|option| option.id.as_str())
        .collect();
    assert_eq!(config_ids.first().copied(), Some("opt-0"));
    assert_eq!(config_ids.last().copied(), Some("opt-15"));
    let ids: Vec<&str> = session
        .models
        .models
        .iter()
        .map(|model| model.id.as_str())
        .collect();
    assert_eq!(ids, ["model-a", "model-b"]);
    assert_eq!(session.models.current.as_deref(), Some("model-b"));
}

#[test]
// Spec 05 B152, B153. Input limits row: New conversation and Reactivate conversation: session id and model list.
fn model_option_first_does_not_count_for_the_16_option_limit() {
    let mut options = vec![model_option_count(MAX_CHOICES + 1, "m")];
    options.extend(valid_options(MAX_CONFIG_OPTIONS));
    let session = open_with(options);
    assert_eq!(session.config_options.len(), MAX_CONFIG_OPTIONS);
    let config_ids: Vec<&str> = session
        .config_options
        .iter()
        .map(|option| option.id.as_str())
        .collect();
    assert_eq!(
        config_ids,
        [
            "opt-0", "opt-1", "opt-2", "opt-3", "opt-4", "opt-5", "opt-6", "opt-7", "opt-8",
            "opt-9", "opt-10", "opt-11", "opt-12", "opt-13", "opt-14", "opt-15"
        ]
    );
    assert_eq!(session.models.models.len(), MAX_CHOICES + 1);
    assert_eq!(session.models.current, Some(format!("m-{}", MAX_CHOICES)));
}

#[test]
// Spec 05 B152, B153. Input limits row: New conversation and Reactivate conversation: session id and model list.
fn second_model_category_option_stays_under_config_option_rows() {
    let long_name = "L".repeat(MAX_CONFIG_LABEL_CODE_UNITS + 1);
    let second = select_option(
        "model-2",
        &long_name,
        "s-64",
        model_choices(MAX_CHOICES + 1, "s"),
    )
    .category(SessionConfigOptionCategory::Model);
    let session = open_with(vec![model_option_count(MAX_CHOICES + 1, "m"), second]);
    assert_eq!(session.models.models.len(), MAX_CHOICES + 1);
    assert_eq!(session.models.current.as_deref(), Some("m-64"));
    assert_eq!(session.config_options.len(), 1);
    let option = &session.config_options[0];
    assert_eq!(option.id, "model-2");
    assert_eq!(option.name.len(), MAX_CONFIG_LABEL_CODE_UNITS);
    assert_eq!(option.name, "L".repeat(MAX_CONFIG_LABEL_CODE_UNITS));
    let (_, kept) = select_kind(option);
    assert_eq!(kept.len(), MAX_CHOICES + 1);
    assert_eq!(kept[0].value, "s-0");
    assert_eq!(
        kept[MAX_CHOICES - 1].value,
        format!("s-{}", MAX_CHOICES - 1)
    );
    assert_eq!(kept.last().expect("current extra").value, "s-64");
}

#[test]
// Spec 05 B152, B153. Input limits row: New conversation and Reactivate conversation: session id and model list.
fn model_list_keeps_65_and_257_choices_without_config_option_rows() {
    for count in [MAX_CHOICES + 1, 257] {
        let session = open_with(vec![model_option_count(count, "m")]);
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
// Spec 05 B152, B153. Input limits row: New conversation and Reactivate conversation: session id and model list.
fn config_update_keeps_model_list_raw_while_config_options_follow_rows() {
    for count in [MAX_CHOICES + 1, 257] {
        let mut options = vec![model_option_count(count, "m")];
        options.extend(valid_options(MAX_CONFIG_OPTIONS));
        let session = run_load(options, "native-config-update");
        assert_eq!(session.models.models.len(), count);
        for (index, model) in session.models.models.iter().enumerate() {
            assert_eq!(model.id, format!("m-{index}"));
        }
        assert_eq!(session.models.current, Some(format!("m-{}", count - 1)));
        assert_eq!(session.config_options.len(), MAX_CONFIG_OPTIONS);
        let config_ids: Vec<&str> = session
            .config_options
            .iter()
            .map(|option| option.id.as_str())
            .collect();
        assert_eq!(config_ids.first().copied(), Some("opt-0"));
        assert_eq!(config_ids.last().copied(), Some("opt-15"));
    }
}

#[test]
// Spec 05 B152, B153. Input limits row: New conversation and Reactivate conversation: session id and model list.
fn changed_option_reply_keeps_model_list_raw() {
    let mut options = vec![model_option("model", "m-0", model_choices(257, "m"))];
    options.extend(valid_options(MAX_CONFIG_OPTIONS));
    let script = ScriptOptions {
        config_options: Some(options),
        ..ScriptOptions::default()
    };
    let (ends, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        let first = run_turn(connection, "m-256").await;
        let second = run_turn(connection, "m-128").await;
        (first, second)
    });
    assert_eq!(ends.0.status, TurnStatus::Completed);
    assert_eq!(ends.1.status, TurnStatus::Completed);
    let log = log.lock().expect("script log");
    let values: Vec<(String, String)> = log
        .set_config_requests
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
        .collect();
    assert_eq!(
        values,
        vec![
            ("model".to_owned(), "m-256".to_owned()),
            ("model".to_owned(), "m-128".to_owned())
        ]
    );
}

#[test]
// Spec 05 B19, E20. Input limits row: New conversation and Reactivate conversation: session id and model list.
fn turn_model_check_accepts_model_past_entry_256() {
    let script = ScriptOptions {
        config_options: Some(vec![model_option("model", "m-0", model_choices(257, "m"))]),
        ..ScriptOptions::default()
    };
    let (end, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        run_turn(connection, "m-256").await
    });
    assert_eq!(end.status, TurnStatus::Completed);
    let log = log.lock().expect("script log");
    assert_eq!(log.prompt_requests.len(), 1);
    let value = log.set_config_requests[0]
        .value
        .as_value_id()
        .expect("model value");
    assert_eq!(value.to_string(), "m-256");
}

#[test]
// Spec 05 B19, E20. Input limits row: New conversation and Reactivate conversation: session id and model list.
fn turn_model_check_accepts_model_id_with_outer_white_space() {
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
