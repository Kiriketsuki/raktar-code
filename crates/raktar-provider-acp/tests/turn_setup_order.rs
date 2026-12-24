mod support;

use raktar_provider_acp::{AcpOptions, PermissionMode, TurnRequest, TurnStatus, WorkStyle};
use support::scripted::{ScriptOptions, flat_model_options, mode_state};
use support::turn::{run_one_turn, run_turn_scenario};

fn plan_request() -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: "model-b".to_owned(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::PlanOnly,
    }
}

#[test]
// Spec 05 B121 and B122. Spec 05 A36.
fn spec05_a36_b121_setup_runs_before_prompt() {
    let script = ScriptOptions {
        config_options: flat_model_options("model-a", &[("model-a", "Alpha"), ("model-b", "Beta")]),
        modes: Some(mode_state("code", &[("code", "Code"), ("plan", "Plan")])),
        ..ScriptOptions::default()
    };
    let (end, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        run_one_turn(connection, plan_request()).await
    });
    assert_eq!(end.status, TurnStatus::Completed);
    let log = log.lock().expect("script log");
    assert_eq!(log.request_order, vec!["set_config", "set_mode", "prompt"]);
}
