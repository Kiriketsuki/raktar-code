use std::time::Duration;

use raktar_client::CatalogPhase;

use super::*;

const ZERO: Duration = Duration::ZERO;

fn empty_report() -> WelcomeStartupReport {
    WelcomeStartupReport {
        start_folder: "/work".to_string(),
        startup_project: None,
        startup_project_created: None,
        startup_thread: None,
        startup_thread_created: None,
    }
}

fn permutations_of_three() -> Vec<[usize; 3]> {
    let mut out = Vec::new();
    for first in 0..3 {
        for second in 0..3 {
            for third in 0..3 {
                if first != second && second != third && first != third {
                    out.push([first, second, third]);
                }
            }
        }
    }
    out
}

fn apply_connection_fact(
    model: WelcomeGateModel,
    connection: u64,
    fact: usize,
) -> WelcomeGateModel {
    match fact {
        0 => model.apply(
            WelcomeEvent::Catalog {
                connection,
                phase: CatalogPhase::Live,
                projects: Vec::new(),
                threads: Vec::new(),
            },
            ZERO,
        ),
        1 => model.apply(
            WelcomeEvent::EnvironmentLive {
                connection,
                live: true,
            },
            ZERO,
        ),
        2 => model.apply(
            WelcomeEvent::StartupReport {
                connection,
                report: Some(empty_report()),
            },
            ZERO,
        ),
        _ => model,
    }
}

#[test]
fn e14_reload_forgets_old_connection_facts_in_every_order() {
    for order in permutations_of_three() {
        let four = Duration::from_secs(4);
        let mut model = WelcomeGateModel::new()
            .apply(WelcomeEvent::LocalSettings(LocalSettingsState::Ready), ZERO);
        model = apply_connection_fact(model, 0, order[0]);
        model = apply_connection_fact(model, 0, order[1]);
        assert_eq!(model.output(four), WelcomeOutput::RecoveryReload);
        model = model
            .apply(WelcomeEvent::Reload, four)
            .apply(WelcomeEvent::LocalSettings(LocalSettingsState::Ready), four);
        model = apply_connection_fact(model, 0, order[2]);
        assert_eq!(model.output(four), WelcomeOutput::Pending);
        for (index, fact) in order.into_iter().enumerate() {
            model = apply_connection_fact(model, 1, fact);
            if index < 2 {
                assert_eq!(model.output(four), WelcomeOutput::Pending);
            }
        }
        assert!(matches!(model.output(four), WelcomeOutput::Gate(_)));
    }
}
