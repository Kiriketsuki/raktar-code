mod support;

use std::path::Path;
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    ConfigOptionUpdate, CurrentModeUpdate, SessionConfigOption, SessionModeState, SessionUpdate,
    StopReason,
};
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, PermissionMode, TurnEnd, TurnEvent, TurnRequest,
    TurnStatus, WorkStyle,
};
use support::scripted::{
    ScriptOptions, SharedLog, config_with_mode, flat_model_options, mode_state,
    run_scripted_scenario,
};
use support::timeout::WAIT_PAST_TEST_TIMEOUT;
use support::turn::{TurnScript, run_turn_scenario};

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");

fn request(model: &str, permission_mode: PermissionMode, work_style: WorkStyle) -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: model.to_owned(),
        permission_mode,
        work_style,
    }
}

fn normal(model: &str, permission_mode: PermissionMode) -> TurnRequest {
    request(model, permission_mode, WorkStyle::Normal)
}

fn plan_only(model: &str, permission_mode: PermissionMode) -> TurnRequest {
    request(model, permission_mode, WorkStyle::PlanOnly)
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

async fn run_turn(connection: &mut AcpConnection, request: TurnRequest) -> TurnEnd {
    connection.start_turn(request).await.expect("start turn");
    let events = collect_events(connection).await;
    events
        .into_iter()
        .find_map(|event| match event {
            TurnEvent::End(end) => Some(end),
            _ => None,
        })
        .expect("turn end")
}

fn update_script(updates: Vec<SessionUpdate>) -> TurnScript {
    TurnScript::Updates {
        updates,
        stop_reason: StopReason::EndTurn,
    }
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

fn mode_values(log: &SharedLog) -> Vec<String> {
    let log = log.lock().expect("script log");
    log.set_mode_requests
        .iter()
        .map(|request| request.mode_id.to_string())
        .collect()
}

fn prompt_count(log: &SharedLog) -> usize {
    log.lock().expect("script log").prompt_requests.len()
}

fn model_options() -> Option<Vec<SessionConfigOption>> {
    flat_model_options("model-a", &[("model-a", "Alpha"), ("model-b", "Beta")])
}

fn model_and_plan_modes() -> (Option<Vec<SessionConfigOption>>, SessionModeState) {
    (
        model_options(),
        mode_state("code", &[("code", "Code"), ("plan", "Plan")]),
    )
}

fn mode_config_options(current: &str) -> Option<Vec<SessionConfigOption>> {
    config_with_mode(
        flat_model_options("model-a", &[("model-a", "Alpha")]),
        current,
        &[("code", "Code"), ("plan", "Plan")],
    )
}

#[test]
// Spec 05 B19, B20, B121, B122 and B125. Spec 05 A37.
fn b121_b122_b125_a37_plan_only_then_normal_restores_the_kept_mode() {
    let (config_options, modes) = model_and_plan_modes();
    let script = ScriptOptions {
        config_options,
        modes: Some(modes),
        ..ScriptOptions::default()
    };
    let (ends, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        vec![
            run_turn(
                connection,
                plan_only("model-b", PermissionMode::Unrestricted),
            )
            .await,
            run_turn(connection, normal("model-b", PermissionMode::Unrestricted)).await,
            run_turn(
                connection,
                plan_only("model-b", PermissionMode::Unrestricted),
            )
            .await,
            run_turn(connection, normal("model-b", PermissionMode::Unrestricted)).await,
        ]
    });
    assert!(ends.iter().all(|end| end.status == TurnStatus::Completed));
    assert_eq!(
        config_values(&log),
        vec![("model".to_owned(), "model-b".to_owned())]
    );
    assert_eq!(
        mode_values(&log),
        vec![
            "plan".to_owned(),
            "code".to_owned(),
            "plan".to_owned(),
            "code".to_owned()
        ]
    );
    assert_eq!(prompt_count(&log), 4);
}

#[test]
// Spec 05 B121 and B122. Spec 05 A36.
fn b121_b122_a36_same_settings_make_no_setup_calls() {
    let (config_options, modes) = model_and_plan_modes();
    let script = ScriptOptions {
        config_options,
        modes: Some(modes),
        ..ScriptOptions::default()
    };
    let (ends, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        vec![
            run_turn(
                connection,
                plan_only("model-b", PermissionMode::Unrestricted),
            )
            .await,
            run_turn(
                connection,
                plan_only("model-b", PermissionMode::Unrestricted),
            )
            .await,
        ]
    });
    assert!(ends.iter().all(|end| end.status == TurnStatus::Completed));
    assert_eq!(
        config_values(&log),
        vec![("model".to_owned(), "model-b".to_owned())]
    );
    assert_eq!(mode_values(&log), vec!["plan".to_owned()]);
    assert_eq!(prompt_count(&log), 2);
}

#[test]
// Spec 05 B121 and B122. Spec 05 A36.
fn b121_b122_a36_agent_mode_change_stays_until_a_turn_setting_changes() {
    let (config_options, modes) = model_and_plan_modes();
    let script = ScriptOptions {
        config_options,
        modes: Some(modes),
        turn: update_script(vec![SessionUpdate::CurrentModeUpdate(
            CurrentModeUpdate::new("code"),
        )]),
        ..ScriptOptions::default()
    };
    let (ends, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        vec![
            run_turn(
                connection,
                plan_only("model-b", PermissionMode::Unrestricted),
            )
            .await,
            run_turn(
                connection,
                plan_only("model-b", PermissionMode::Unrestricted),
            )
            .await,
            run_turn(connection, plan_only("model-b", PermissionMode::AskFirst)).await,
        ]
    });
    assert!(ends.iter().all(|end| end.status == TurnStatus::Completed));
    assert_eq!(
        config_values(&log),
        vec![("model".to_owned(), "model-b".to_owned())]
    );
    assert_eq!(
        mode_values(&log),
        vec!["plan".to_owned(), "plan".to_owned()]
    );
    assert_eq!(prompt_count(&log), 3);
}

fn assert_first_turn_setup(end: &TurnEnd, log: &SharedLog) {
    assert_eq!(end.status, TurnStatus::Completed);
    assert_eq!(
        config_values(log),
        vec![("model".to_owned(), "model-b".to_owned())]
    );
    assert_eq!(mode_values(log), vec!["plan".to_owned()]);
    assert_eq!(prompt_count(log), 1);
}

#[test]
// Spec 05 B20, B121 and B122. Spec 05 A36.
fn b121_a36_first_turn_after_open_runs_the_setup() {
    let (config_options, modes) = model_and_plan_modes();
    let open_script = ScriptOptions {
        config_options,
        modes: Some(modes),
        ..ScriptOptions::default()
    };
    let (end, log) =
        run_turn_scenario(open_script, AcpOptions::default(), async |connection, _| {
            run_turn(
                connection,
                plan_only("model-b", PermissionMode::Unrestricted),
            )
            .await
        });
    assert_first_turn_setup(&end, &log);
}

#[test]
// Spec 05 B166, F1. A config update does not drop the answer to a changed option.
fn b166_config_update_before_option_change_keeps_the_answer() {
    let moved = flat_model_options("model-b", &[("model-a", "Alpha"), ("model-b", "Beta")])
        .expect("moved model options");
    let initial = flat_model_options("model-a", &[("model-a", "Alpha")]).expect("initial options");
    let script = ScriptOptions {
        config_options: Some(initial),
        post_new_session_updates: vec![(
            Duration::ZERO,
            SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(moved)),
        )],
        ..ScriptOptions::default()
    };
    let (ends, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        let models = connection
            .wait_for_model_update(WAIT_PAST_TEST_TIMEOUT)
            .await;
        assert_eq!(models.current.as_deref(), Some("model-b"));
        vec![
            run_turn(connection, normal("model-a", PermissionMode::Unrestricted)).await,
            run_turn(connection, normal("model-b", PermissionMode::Unrestricted)).await,
        ]
    });
    assert!(ends.iter().all(|end| end.status == TurnStatus::Completed));
    assert_eq!(
        config_values(&log),
        vec![
            ("model".to_owned(), "model-a".to_owned()),
            ("model".to_owned(), "model-b".to_owned())
        ]
    );
    assert_eq!(prompt_count(&log), 2);
}

#[test]
// Spec 05 B121 and B122. Spec 05 A36.
fn b121_a36_first_turn_after_load_runs_the_setup() {
    let (config_options, modes) = model_and_plan_modes();
    let load_script = ScriptOptions {
        load_session: true,
        config_options,
        modes: Some(modes),
        ..ScriptOptions::default()
    };
    let (end, log) =
        run_scripted_scenario(load_script, AcpOptions::default(), async |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection
                .reactivate_session("native-setup-load", Path::new(FOLDER), true)
                .await
                .expect("load");
            let end = run_turn(
                &mut connection,
                plan_only("model-b", PermissionMode::Unrestricted),
            )
            .await;
            connection.close().expect("close");
            end
        });
    assert_first_turn_setup(&end, &log);
}

#[test]
// Spec 05 B121 and B122. Spec 05 A36.
fn b121_a36_first_turn_after_resume_runs_the_setup() {
    let (config_options, modes) = model_and_plan_modes();
    let resume_script = ScriptOptions {
        resume: true,
        config_options,
        modes: Some(modes),
        ..ScriptOptions::default()
    };
    let (end, log) =
        run_scripted_scenario(resume_script, AcpOptions::default(), async |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection
                .reactivate_session("native-setup-resume", Path::new(FOLDER), true)
                .await
                .expect("resume");
            let end = run_turn(
                &mut connection,
                plan_only("model-b", PermissionMode::Unrestricted),
            )
            .await;
            connection.close().expect("close");
            end
        });
    assert_first_turn_setup(&end, &log);
}

fn run_plan_turn_with_modes(current: &str, modes: &[(&str, &str)]) -> (TurnEnd, SharedLog) {
    let script = ScriptOptions {
        config_options: flat_model_options("model-a", &[("model-a", "Alpha")]),
        modes: Some(mode_state(current, modes)),
        ..ScriptOptions::default()
    };
    run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        run_turn(
            connection,
            plan_only("model-a", PermissionMode::Unrestricted),
        )
        .await
    })
}

#[test]
// Spec 05 B20, B123 and B124. Spec 05 A37.
fn b123_a37_plan_mode_ids_and_case_rules() {
    for (current, modes, expected) in [
        (
            "code",
            vec![("code", "Code"), ("architect", "Architect")],
            vec!["architect".to_owned()],
        ),
        (
            "code",
            vec![("code", "Code"), ("team#plan", "Team plan")],
            vec!["team#plan".to_owned()],
        ),
        (
            "code",
            vec![("code", "Code"), ("team#architect", "Team architect")],
            vec!["team#architect".to_owned()],
        ),
        ("code", vec![("code", "Code"), ("Plan", "Plan")], Vec::new()),
        (
            "code",
            vec![("code", "Code"), ("custom", "Plan")],
            Vec::new(),
        ),
    ] {
        let (end, log) = run_plan_turn_with_modes(current, &modes);
        assert_eq!(end.status, TurnStatus::Completed);
        assert_eq!(mode_values(&log), expected);
        assert_eq!(prompt_count(&log), 1);
    }

    let script = ScriptOptions {
        config_options: flat_model_options("model-a", &[("model-a", "Alpha")]),
        ..ScriptOptions::default()
    };
    let (end, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        run_turn(
            connection,
            plan_only("model-a", PermissionMode::Unrestricted),
        )
        .await
    });
    assert_eq!(end.status, TurnStatus::Completed);
    assert!(mode_values(&log).is_empty());
    assert_eq!(prompt_count(&log), 1);
}

#[test]
// Spec 05 B20, B124 and B125. Spec 05 A37.
fn b124_a37_mode_config_option_uses_set_config_option() {
    let config_options = mode_config_options("code");
    let script = ScriptOptions {
        config_options,
        modes: Some(mode_state("code", &[("code", "Code"), ("plan", "Plan")])),
        ..ScriptOptions::default()
    };
    let (ends, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        vec![
            run_turn(
                connection,
                plan_only("model-a", PermissionMode::Unrestricted),
            )
            .await,
            run_turn(connection, normal("model-a", PermissionMode::Unrestricted)).await,
        ]
    });
    assert!(ends.iter().all(|end| end.status == TurnStatus::Completed));
    assert_eq!(
        config_values(&log),
        vec![
            ("mode".to_owned(), "plan".to_owned()),
            ("mode".to_owned(), "code".to_owned())
        ]
    );
    assert!(mode_values(&log).is_empty());
    assert_eq!(prompt_count(&log), 2);
}

#[test]
// Spec 05 B122, B124 and B125. Spec 05 A36.
fn b122_a36_agent_config_option_mode_change_stays() {
    let updated = mode_config_options("code").expect("mode options");
    let script = ScriptOptions {
        config_options: mode_config_options("code"),
        modes: Some(mode_state("code", &[("code", "Code"), ("plan", "Plan")])),
        turn: update_script(vec![SessionUpdate::ConfigOptionUpdate(
            ConfigOptionUpdate::new(updated),
        )]),
        ..ScriptOptions::default()
    };
    let (ends, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        vec![
            run_turn(
                connection,
                plan_only("model-a", PermissionMode::Unrestricted),
            )
            .await,
            run_turn(
                connection,
                plan_only("model-a", PermissionMode::Unrestricted),
            )
            .await,
            run_turn(connection, plan_only("model-a", PermissionMode::AskFirst)).await,
        ]
    });
    assert!(ends.iter().all(|end| end.status == TurnStatus::Completed));
    assert_eq!(
        config_values(&log),
        vec![
            ("mode".to_owned(), "plan".to_owned()),
            ("mode".to_owned(), "plan".to_owned())
        ]
    );
    assert!(mode_values(&log).is_empty());
    assert_eq!(prompt_count(&log), 3);
}

#[test]
// Spec 05 E20. Spec 06 B28.
fn e20_b28_default_and_auto_models_skip_the_model_call() {
    let script = ScriptOptions {
        config_options: flat_model_options("model-a", &[("model-a", "Alpha")]),
        ..ScriptOptions::default()
    };
    let (end, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        run_turn(connection, normal("default", PermissionMode::Unrestricted)).await
    });
    assert_eq!(end.status, TurnStatus::Completed);
    assert!(config_values(&log).is_empty());
    assert_eq!(prompt_count(&log), 1);

    let script = ScriptOptions {
        config_options: flat_model_options("model-a", &[("model-a", "Alpha")]),
        modes: Some(mode_state("code", &[("code", "Code"), ("plan", "Plan")])),
        ..ScriptOptions::default()
    };
    let (end, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        run_turn(
            connection,
            plan_only("default", PermissionMode::Unrestricted),
        )
        .await
    });
    assert_eq!(end.status, TurnStatus::Completed);
    assert!(config_values(&log).is_empty());
    assert_eq!(mode_values(&log), vec!["plan".to_owned()]);
    assert_eq!(prompt_count(&log), 1);

    let script = ScriptOptions {
        config_options: flat_model_options("model-a", &[("model-a", "Alpha")]),
        ..ScriptOptions::default()
    };
    let (end, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        run_turn(connection, normal("auto", PermissionMode::Unrestricted)).await
    });
    assert_eq!(end.status, TurnStatus::Completed);
    assert!(config_values(&log).is_empty());
    assert_eq!(prompt_count(&log), 1);
}

#[test]
// Spec 05 E20. Spec 05 A36.
fn e20_a36_removed_model_fails_each_later_turn() {
    let remaining = flat_model_options("model-a", &[("model-a", "Alpha")]).expect("model options");
    let script = ScriptOptions {
        config_options: model_options(),
        turn: update_script(vec![SessionUpdate::ConfigOptionUpdate(
            ConfigOptionUpdate::new(remaining),
        )]),
        ..ScriptOptions::default()
    };
    let (result, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        let first = run_turn(connection, normal("model-b", PermissionMode::Unrestricted)).await;
        let error = connection
            .start_turn(normal("model-b", PermissionMode::Unrestricted))
            .await
            .expect_err("model removed from list");
        (first, error)
    });
    let (first, error) = result;
    assert_eq!(first.status, TurnStatus::Completed);
    assert_eq!(
        error,
        AcpError::ModelNotAdvertised {
            model: "model-b".to_owned()
        }
    );
    assert_eq!(error.tag(), "model-not-advertised");
    assert!(error.message().contains("model-b"));
    assert!(error.message().contains("another model"));
    assert_eq!(
        config_values(&log),
        vec![("model".to_owned(), "model-b".to_owned())]
    );
    assert_eq!(prompt_count(&log), 1);
}

#[test]
// Spec 05 B122 and E20. Spec 05 A36.
fn b122_a36_copilot_cli_sends_the_model_in_each_setup() {
    let (config_options, modes) = model_and_plan_modes();
    let script = ScriptOptions {
        config_options,
        modes: Some(modes),
        ..ScriptOptions::default()
    };
    let options = AcpOptions {
        agent_program: Some("C:\\Tools\\Copilot.EXE".to_owned()),
        ..AcpOptions::default()
    };
    let (ends, log) = run_turn_scenario(script, options, async |connection, _| {
        vec![
            run_turn(connection, normal("model-a", PermissionMode::Unrestricted)).await,
            run_turn(connection, normal("model-a", PermissionMode::Unrestricted)).await,
            run_turn(
                connection,
                plan_only("model-a", PermissionMode::Unrestricted),
            )
            .await,
        ]
    });
    assert!(ends.iter().all(|end| end.status == TurnStatus::Completed));
    assert_eq!(
        config_values(&log),
        vec![
            ("model".to_owned(), "model-a".to_owned()),
            ("model".to_owned(), "model-a".to_owned())
        ]
    );
    assert_eq!(mode_values(&log), vec!["plan".to_owned()]);
    assert_eq!(prompt_count(&log), 3);

    let script = ScriptOptions {
        config_options: flat_model_options("model-a", &[("model-a", "Alpha")]),
        ..ScriptOptions::default()
    };
    let options = AcpOptions {
        agent_program: Some("other-agent.exe".to_owned()),
        ..AcpOptions::default()
    };
    let (end, log) = run_turn_scenario(script, options, async |connection, _| {
        run_turn(connection, normal("model-a", PermissionMode::Unrestricted)).await
    });
    assert_eq!(end.status, TurnStatus::Completed);
    assert!(config_values(&log).is_empty());
    assert_eq!(prompt_count(&log), 1);
}

#[test]
// Spec 05 B125. Spec 05 A37.
fn b125_a37_new_worker_starts_with_no_kept_mode() {
    let script = ScriptOptions {
        config_options: flat_model_options("model-a", &[("model-a", "Alpha")]),
        modes: Some(mode_state("plan", &[("code", "Code"), ("plan", "Plan")])),
        ..ScriptOptions::default()
    };
    let (end, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        run_turn(connection, normal("model-a", PermissionMode::Unrestricted)).await
    });
    assert_eq!(end.status, TurnStatus::Completed);
    assert!(mode_values(&log).is_empty());
    assert_eq!(prompt_count(&log), 1);
}
