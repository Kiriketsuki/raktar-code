mod support;

use raktar_provider_acp::{
    AcpError, AcpOptions, PermissionMode, TurnRequest, TurnStatus, WorkStyle,
};
use support::scripted::{ScriptOptions, mode_state};
use support::turn::{run_one_turn, run_turn_scenario};

fn request(work_style: WorkStyle) -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: "default".to_owned(),
        permission_mode: PermissionMode::Unrestricted,
        work_style,
    }
}

#[test]
// Spec 05 B121, B122 and B128. Spec 05 A38.
fn spec05_a38_b128_live_worker_setup_error_fails_turn_without_prompt() {
    let script = ScriptOptions {
        modes: Some(mode_state("code", &[("code", "Code"), ("plan", "Plan")])),
        fail_set_mode: true,
        ..ScriptOptions::default()
    };
    let (result, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        let first = run_one_turn(connection, request(WorkStyle::Normal)).await;
        let error = connection
            .start_turn(request(WorkStyle::PlanOnly))
            .await
            .expect_err("mode setup failure");
        (first, error)
    });
    let (first, error) = result;
    assert_eq!(first.status, TurnStatus::Completed);
    assert_eq!(error, AcpError::RejectedRequest);
    let log = log.lock().expect("script log");
    assert_eq!(log.prompt_requests.len(), 1);
    assert_eq!(log.request_order, vec!["prompt"]);
}
