mod support;

use std::path::PathBuf;

use agent_client_protocol::v1::schema::{SessionMode, SessionModeState};
use raktar_provider_acp::{
    AcpConnection, AcpOptions, PermissionMode, SessionModes, SessionStart, TurnEvent, TurnRequest,
    TurnStatus, WorkStyle,
};

use support::scripted::{ScriptOptions, run_scripted_scenario};
use support::turn::run_turn_scenario;

fn scripted_folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn open_modes(modes: Option<SessionModeState>) -> SessionStart {
    let folder = scripted_folder();
    let script = ScriptOptions {
        modes,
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

fn plan_turn() -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: "model".to_owned(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::PlanOnly,
    }
}

async fn turn_end(connection: &mut AcpConnection) -> TurnStatus {
    support::timeout::with_timeout(async {
        loop {
            let event = connection.next_turn_event().await.expect("turn event");
            if let TurnEvent::End(end) = event {
                return end.status;
            }
        }
    })
    .await
}

#[test]
// Spec 05 B152, B153. Input limits row: Modes: current mode id, mode ids and mode names.
fn modes_trim_ids_and_names_and_drop_blank_modes() {
    let modes = SessionModeState::new(
        "  code  ",
        vec![
            SessionMode::new("  code  ", "  Code  "),
            SessionMode::new("   ", "Blank id"),
            SessionMode::new("plan", "   "),
            SessionMode::new("plan", "Plan"),
        ],
    );
    let session = open_modes(Some(modes));
    assert_eq!(session.modes.current.as_deref(), Some("code"));
    let ids: Vec<&str> = session
        .modes
        .available
        .iter()
        .map(|mode| mode.id.as_str())
        .collect();
    let names: Vec<&str> = session
        .modes
        .available
        .iter()
        .map(|mode| mode.name.as_str())
        .collect();
    assert_eq!(ids, ["code", "plan"]);
    assert_eq!(names, ["Code", "Plan"]);
}

#[test]
// Spec 05 B152, B153. Input limits row: Modes: current mode id, mode ids and mode names.
fn modes_blank_current_or_no_valid_mode_drops_the_mode_data() {
    let blank_current = SessionModeState::new("   ", vec![SessionMode::new("code", "Code")]);
    let session = open_modes(Some(blank_current));
    assert_eq!(session.modes, SessionModes::default());

    let no_valid_mode = SessionModeState::new(
        "code",
        vec![
            SessionMode::new("  ", "Blank id"),
            SessionMode::new("plan", "  "),
        ],
    );
    let session = open_modes(Some(no_valid_mode));
    assert_eq!(session.modes, SessionModes::default());
}

#[test]
// Spec 05 B123 to B125, B170. Input limits row: Modes: current mode id, mode ids and mode names.
fn plan_mode_as_mode_65_stays_and_plan_turn_selects_it() {
    let mut modes: Vec<SessionMode> = (0..64)
        .map(|index| SessionMode::new(format!("mode-{index}"), format!("Mode {index}")))
        .collect();
    modes.push(SessionMode::new("plan", "Plan"));
    let script = ScriptOptions {
        modes: Some(SessionModeState::new("mode-0", modes)),
        ..ScriptOptions::default()
    };
    let (status, log) = run_turn_scenario(
        script,
        AcpOptions::default(),
        async |connection, session| {
            assert_eq!(session.modes.available.len(), 65);
            assert_eq!(session.modes.available[64].id, "plan");
            connection
                .start_turn(plan_turn())
                .await
                .expect("start plan turn");
            turn_end(connection).await
        },
    );
    assert_eq!(status, TurnStatus::Completed);
    let log = log.lock().expect("script log");
    assert_eq!(log.set_mode_requests.len(), 1);
    assert_eq!(log.set_mode_requests[0].mode_id.to_string(), "plan");
}
