//! View models of the boot screen, the connection view and startup errors.

use std::time::Duration;

use raktar_client::{ConnectionState, FailureReason};

use crate::launcher::MigrationReport;
use crate::local_connection::{LocalConnectionView, StartupNotice};
use crate::supervision::{RefusalKind, SupervisionEffect};

/// Migration progress shown on the boot screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MigrationStepView {
    pub step_number: u32,
    pub step_count: u32,
    pub long_step: bool,
}

/// Migration fields of the boot screen content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MigrationContent {
    pub step: Option<MigrationStepView>,
    pub elapsed: Duration,
}

/// Boot screen state. It shows the app icon and migration progress when known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BootView {
    started_at: Option<Duration>,
    step: Option<MigrationStepView>,
}

impl BootView {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn apply_migration(&mut self, report: MigrationReport, now: Duration) {
        match report {
            MigrationReport::Start => {
                self.started_at = Some(now);
                self.step = None;
            }
            MigrationReport::Step {
                step_number,
                step_count,
                long_step,
            } => {
                self.started_at.get_or_insert(now);
                self.step = Some(MigrationStepView {
                    step_number,
                    step_count,
                    long_step,
                });
            }
            MigrationReport::Finish => {
                self.started_at = None;
                self.step = None;
            }
        }
    }

    pub fn migration(&self, now: Duration) -> Option<MigrationContent> {
        self.started_at.map(|started_at| MigrationContent {
            step: self.step,
            elapsed: now.saturating_sub(started_at),
        })
    }

    pub fn is_migrating(&self) -> bool {
        self.started_at.is_some()
    }
}

/// What the main area of the main window shows in Slice 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainContent {
    Boot {
        migration: Option<MigrationContent>,
        startup_notice: Option<StartupNotice>,
    },
    Connection {
        state: ConnectionState,
        reason: Option<FailureReason>,
        note: Option<&'static str>,
        retry_visible: bool,
    },
}

/// State of the main area, driven by shell events and an injected clock value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainViewState {
    pub boot: BootView,
    pub connection: LocalConnectionView,
    pub server_ready: bool,
}

impl Default for MainViewState {
    fn default() -> Self {
        Self::new()
    }
}

impl MainViewState {
    pub fn new() -> Self {
        Self {
            boot: BootView::new(),
            connection: LocalConnectionView::initial(),
            server_ready: false,
        }
    }

    pub fn apply_migration(&mut self, report: MigrationReport, now: Duration) {
        self.boot.apply_migration(report, now);
    }

    pub fn apply_effects(&mut self, effects: &[SupervisionEffect]) {
        self.connection = self.connection.clone().apply_effects(effects);
    }

    pub fn apply_connection(&mut self, view: LocalConnectionView) {
        self.connection = view;
    }

    pub fn set_server_ready(&mut self, ready: bool) {
        self.server_ready = ready;
        self.connection = self.connection.clone().apply_readiness(ready);
    }

    pub fn content(&self, now: Duration) -> MainContent {
        if self.server_ready {
            let connection = &self.connection;
            MainContent::Connection {
                state: connection.state,
                reason: connection.reason,
                note: connection.note(),
                retry_visible: connection.retry_available(),
            }
        } else {
            MainContent::Boot {
                migration: self.boot.migration(now),
                startup_notice: self.connection.startup_notice,
            }
        }
    }
}

/// Fatal startup effects of spec 01 E1 and E9. Other startup failures keep the app open.
pub fn fatal_effect_message(effects: &[SupervisionEffect]) -> Option<&'static str> {
    effects.iter().find_map(|effect| match effect {
        SupervisionEffect::ReportStartupRefusal(RefusalKind::OwnedStateHome) => {
            Some(RefusalKind::OwnedStateHome.message())
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervision::StartupFailureKind;
    use raktar_client::{ClientError, ConnectionUpdate};

    fn failed_view() -> LocalConnectionView {
        LocalConnectionView::initial().apply_update(ConnectionUpdate {
            state: ConnectionState::Failed,
            failure: Some(ClientError::protocol_with(
                FailureReason::EnvironmentMismatch,
                "environment mismatch",
            )),
            retry_delay: None,
            identity: Some("env-a".to_string()),
        })
    }

    #[test]
    fn b3_b4_boot_screen_starts_with_icon_and_no_progress() {
        let mut state = MainViewState::new();
        assert_eq!(
            state.content(Duration::ZERO),
            MainContent::Boot {
                migration: None,
                startup_notice: None,
            }
        );
    }

    #[test]
    fn b4_migration_reports_show_step_count_and_elapsed_time() {
        let mut state = MainViewState::new();
        state.apply_migration(MigrationReport::Start, Duration::from_secs(10));
        assert!(state.boot.is_migrating());
        assert_eq!(
            state.content(Duration::from_secs(12)),
            MainContent::Boot {
                migration: Some(MigrationContent {
                    step: None,
                    elapsed: Duration::from_secs(2),
                }),
                startup_notice: None,
            }
        );
        state.apply_migration(
            MigrationReport::Step {
                step_number: 2,
                step_count: 5,
                long_step: true,
            },
            Duration::from_secs(30),
        );
        match state.content(Duration::from_secs(35)) {
            MainContent::Boot {
                migration: Some(migration),
                ..
            } => {
                assert_eq!(migration.elapsed, Duration::from_secs(25));
                assert_eq!(
                    migration.step,
                    Some(MigrationStepView {
                        step_number: 2,
                        step_count: 5,
                        long_step: true,
                    })
                );
            }
            other => panic!("expected boot screen with migration, got {other:?}"),
        }
        state.apply_migration(MigrationReport::Finish, Duration::from_secs(40));
        assert!(!state.boot.is_migrating());
        assert_eq!(
            state.content(Duration::from_secs(100)),
            MainContent::Boot {
                migration: None,
                startup_notice: None,
            }
        );
    }

    #[test]
    fn b3_e5_e7_e8_e1_startup_messages_stay_and_only_owned_state_home_is_fatal() {
        let notices = [
            (
                SupervisionEffect::ReportStartupRefusal(RefusalKind::IncompatibleDatabase),
                None,
            ),
            (
                SupervisionEffect::ReportStartupFailure(StartupFailureKind::ReadinessTimeout),
                None,
            ),
            (
                SupervisionEffect::ReportStartupFailure(StartupFailureKind::RepeatedEarlyExit),
                None,
            ),
            (
                SupervisionEffect::ReportStartupRefusal(RefusalKind::OwnedStateHome),
                Some(RefusalKind::OwnedStateHome.message()),
            ),
        ];
        for (effect, fatal) in notices {
            let mut state = MainViewState::new();
            state.apply_effects(&[effect]);
            assert_eq!(fatal_effect_message(&[effect]), fatal);
            match state.content(Duration::from_secs(600)) {
                MainContent::Boot {
                    startup_notice: Some(_),
                    ..
                } => {}
                other => panic!("expected persistent startup notice, got {other:?}"),
            }
        }
        assert_eq!(fatal_effect_message(&[]), None);
    }

    #[test]
    fn b3_14_b162_ready_server_shows_connection_state_note_and_retry() {
        let mut state = MainViewState::new();
        state.apply_effects(&[SupervisionEffect::ReportStartupFailure(
            StartupFailureKind::RepeatedEarlyExit,
        )]);
        assert!(state.connection.startup_notice.is_some());
        state.apply_connection(failed_view());
        state.set_server_ready(true);
        assert!(state.connection.startup_notice.is_none());
        assert_eq!(
            state.content(Duration::from_secs(10)),
            MainContent::Connection {
                state: ConnectionState::Failed,
                reason: Some(FailureReason::EnvironmentMismatch),
                note: Some(crate::local_connection::LOCAL_ENVIRONMENT_MISMATCH_NOTE),
                retry_visible: true,
            }
        );
        for (connection_state, expected) in [
            (ConnectionState::Connecting, false),
            (ConnectionState::Reconnecting, true),
            (ConnectionState::Connected, false),
        ] {
            state.apply_connection(
                LocalConnectionView::initial().apply_update(ConnectionUpdate {
                    state: connection_state,
                    failure: None,
                    retry_delay: None,
                    identity: None,
                }),
            );
            match state.content(Duration::ZERO) {
                MainContent::Connection { retry_visible, .. } => {
                    assert_eq!(retry_visible, expected);
                }
                other => panic!("expected connection view, got {other:?}"),
            }
        }
    }
}
