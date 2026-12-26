//! View models of the boot screen, the connection view and startup errors.

use std::time::Duration;

use raktar_client::{ConnectionState, FailureReason};

use crate::launcher::MigrationReport;
use crate::local_connection::{LocalConnectionView, StartupNotice};
use crate::shell_runner::ShellSnapshot;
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
            MigrationReport::Finish => self.process_ended(),
        }
    }

    /// Clear progress on a process end or a new server start. Spec 08 B4.
    pub fn process_ended(&mut self) {
        self.started_at = None;
        self.step = None;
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

/// Content of the boot screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootContent {
    pub migration: Option<MigrationContent>,
    pub startup_notice: Option<StartupNotice>,
    pub show_starting: bool,
}

/// Content of the connection view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectionContent {
    pub state: ConnectionState,
    pub reason: Option<FailureReason>,
    pub note: Option<&'static str>,
    pub retry_visible: bool,
    pub startup_notice: Option<StartupNotice>,
}

/// What the main area of the main window shows in Slice 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainContent {
    Boot(BootContent),
    Connection(ConnectionContent),
}

/// State of the main area, driven by shell events and an injected clock value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainViewState {
    pub boot: BootView,
    pub connection: LocalConnectionView,
    readiness_seen: bool,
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
            readiness_seen: false,
        }
    }

    pub fn apply_migration(&mut self, report: MigrationReport, now: Duration) {
        self.boot.apply_migration(report, now);
    }

    pub fn apply_effects(&mut self, effects: &[SupervisionEffect]) {
        if effects.contains(&SupervisionEffect::LaunchServer) {
            self.boot.process_ended();
        }
        self.connection = self.connection.clone().apply_effects(effects);
    }

    pub fn apply_snapshot(&mut self, snapshot: ShellSnapshot) {
        self.connection = snapshot.view.apply_readiness(snapshot.server_ready);
        self.readiness_seen = snapshot.readiness_seen;
    }

    /// Clear boot progress when the server process ends.
    pub fn process_ended(&mut self) {
        self.boot.process_ended();
    }

    /// Whether the first connection is ready and the app view can show. Spec 08 B3.
    pub fn app_ready(&self) -> bool {
        self.readiness_seen && self.connection.state == ConnectionState::Connected
    }

    pub fn content(&self, now: Duration) -> MainContent {
        let startup_notice = self.connection.startup_notice;
        if self.readiness_seen {
            let connection = &self.connection;
            MainContent::Connection(ConnectionContent {
                state: connection.state,
                reason: connection.reason,
                note: connection.note(),
                retry_visible: connection.retry_available(),
                startup_notice,
            })
        } else {
            let refused = matches!(startup_notice, Some(StartupNotice::Refusal(_)));
            MainContent::Boot(BootContent {
                migration: if refused {
                    None
                } else {
                    self.boot.migration(now)
                },
                startup_notice,
                show_starting: !refused,
            })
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
            address_generation: 0,
        })
    }

    fn connecting_view(state: ConnectionState) -> LocalConnectionView {
        LocalConnectionView::initial().apply_update(ConnectionUpdate {
            state,
            failure: None,
            retry_delay: None,
            identity: Some("env-a".to_string()),
            address_generation: 0,
        })
    }

    fn snapshot(
        view: LocalConnectionView,
        server_ready: bool,
        readiness_seen: bool,
    ) -> ShellSnapshot {
        ShellSnapshot {
            view,
            server_ready,
            readiness_seen,
        }
    }

    #[test]
    fn b3_b4_boot_screen_starts_with_icon_and_no_progress() {
        let state = MainViewState::new();
        assert_eq!(
            state.content(Duration::ZERO),
            MainContent::Boot(BootContent {
                migration: None,
                startup_notice: None,
                show_starting: true,
            })
        );
    }

    #[test]
    fn b3_app_ready_waits_for_readiness_and_a_connected_session() {
        let mut state = MainViewState::new();
        assert!(!state.app_ready());
        state.apply_snapshot(snapshot(
            connecting_view(ConnectionState::Connecting),
            true,
            true,
        ));
        assert!(!state.app_ready());
        state.apply_snapshot(snapshot(
            connecting_view(ConnectionState::Connected),
            true,
            true,
        ));
        assert!(state.app_ready());
        state.apply_snapshot(snapshot(
            connecting_view(ConnectionState::Reconnecting),
            true,
            true,
        ));
        assert!(!state.app_ready());
    }

    #[test]
    fn b4_migration_reports_show_step_count_and_elapsed_time() {
        let mut state = MainViewState::new();
        state.apply_migration(MigrationReport::Start, Duration::from_secs(10));
        assert!(state.boot.is_migrating());
        assert_eq!(
            state
                .boot
                .migration(Duration::from_secs(12))
                .map(|m| m.elapsed),
            Some(Duration::from_secs(2))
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
            MainContent::Boot(BootContent {
                migration: Some(migration),
                ..
            }) => {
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
            MainContent::Boot(BootContent {
                migration: None,
                startup_notice: None,
                show_starting: true,
            })
        );
    }

    #[test]
    fn b3_e5_e7_e8_e1_startup_messages_stay_and_only_owned_state_home_is_fatal() {
        let notices = [
            (
                SupervisionEffect::ReportStartupRefusal(RefusalKind::IncompatibleDatabase),
                None,
                false,
            ),
            (
                SupervisionEffect::ReportStartupFailure(StartupFailureKind::ReadinessTimeout),
                None,
                true,
            ),
            (
                SupervisionEffect::ReportStartupFailure(StartupFailureKind::RepeatedEarlyExit),
                None,
                true,
            ),
            (
                SupervisionEffect::ReportStartupRefusal(RefusalKind::OwnedStateHome),
                Some(RefusalKind::OwnedStateHome.message()),
                false,
            ),
        ];
        for (effect, fatal, show_starting) in notices {
            let mut state = MainViewState::new();
            state.apply_effects(&[effect]);
            assert_eq!(fatal_effect_message(&[effect]), fatal);
            match state.content(Duration::from_secs(600)) {
                MainContent::Boot(content) => {
                    assert!(content.startup_notice.is_some());
                    assert_eq!(content.show_starting, show_starting);
                }
                other => panic!("expected persistent startup notice, got {other:?}"),
            }
        }
        assert_eq!(fatal_effect_message(&[]), None);
    }

    #[test]
    fn e5_refused_start_shows_only_the_message() {
        let mut state = MainViewState::new();
        state.apply_migration(MigrationReport::Start, Duration::from_secs(10));
        state.apply_migration(
            MigrationReport::Step {
                step_number: 1,
                step_count: 2,
                long_step: false,
            },
            Duration::from_secs(12),
        );
        state.apply_effects(&[SupervisionEffect::ReportStartupRefusal(
            RefusalKind::IncompatibleDatabase,
        )]);
        assert_eq!(
            state.content(Duration::from_secs(20)),
            MainContent::Boot(BootContent {
                migration: None,
                startup_notice: Some(StartupNotice::Refusal(RefusalKind::IncompatibleDatabase)),
                show_starting: false,
            })
        );
    }

    #[test]
    fn b4_process_end_clears_progress_and_new_start_counts_from_zero() {
        let mut state = MainViewState::new();
        state.apply_migration(MigrationReport::Start, Duration::from_secs(10));
        state.apply_migration(
            MigrationReport::Step {
                step_number: 1,
                step_count: 2,
                long_step: false,
            },
            Duration::from_secs(15),
        );
        state.process_ended();
        assert_eq!(
            state.content(Duration::from_secs(30)),
            MainContent::Boot(BootContent {
                migration: None,
                startup_notice: None,
                show_starting: true,
            })
        );
        state.apply_migration(MigrationReport::Start, Duration::from_secs(100));
        state.apply_migration(
            MigrationReport::Step {
                step_number: 1,
                step_count: 2,
                long_step: false,
            },
            Duration::from_secs(105),
        );
        match state.content(Duration::from_secs(120)) {
            MainContent::Boot(BootContent {
                migration: Some(migration),
                ..
            }) => assert_eq!(migration.elapsed, Duration::from_secs(20)),
            other => panic!("expected new migration progress, got {other:?}"),
        }
        state.apply_effects(&[SupervisionEffect::LaunchServer]);
        assert_eq!(
            state.content(Duration::from_secs(130)),
            MainContent::Boot(BootContent {
                migration: None,
                startup_notice: None,
                show_starting: true,
            })
        );
    }

    #[test]
    fn b3_14_b162_ready_server_shows_connection_state_note_and_retry() {
        let mut state = MainViewState::new();
        state.apply_effects(&[SupervisionEffect::ReportStartupFailure(
            StartupFailureKind::RepeatedEarlyExit,
        )]);
        assert!(state.connection.startup_notice.is_some());
        state.apply_snapshot(snapshot(failed_view(), true, true));
        assert!(state.connection.startup_notice.is_none());
        assert_eq!(
            state.content(Duration::from_secs(10)),
            MainContent::Connection(ConnectionContent {
                state: ConnectionState::Failed,
                reason: Some(FailureReason::EnvironmentMismatch),
                note: Some(crate::local_connection::LOCAL_ENVIRONMENT_MISMATCH_NOTE),
                retry_visible: true,
                startup_notice: None,
            })
        );
        for (connection_state, expected) in [
            (ConnectionState::Connecting, false),
            (ConnectionState::Reconnecting, true),
            (ConnectionState::Connected, false),
        ] {
            state.apply_snapshot(snapshot(connecting_view(connection_state), true, true));
            match state.content(Duration::ZERO) {
                MainContent::Connection(content) => {
                    assert_eq!(content.retry_visible, expected);
                }
                other => panic!("expected connection view, got {other:?}"),
            }
        }
    }

    #[test]
    fn b165_reconnecting_view_after_readiness_shows_startup_notice() {
        let mut state = MainViewState::new();
        state.apply_snapshot(snapshot(
            connecting_view(ConnectionState::Connected),
            true,
            true,
        ));
        assert!(matches!(
            state.content(Duration::ZERO),
            MainContent::Connection(_)
        ));
        state.apply_snapshot(snapshot(
            connecting_view(ConnectionState::Reconnecting),
            false,
            true,
        ));
        match state.content(Duration::ZERO) {
            MainContent::Connection(content) => {
                assert_eq!(content.state, ConnectionState::Reconnecting);
                assert!(content.startup_notice.is_none());
            }
            other => panic!("expected connection view after readiness, got {other:?}"),
        }
        state.apply_effects(&[SupervisionEffect::ReportStartupFailure(
            StartupFailureKind::RepeatedEarlyExit,
        )]);
        match state.content(Duration::ZERO) {
            MainContent::Connection(content) => {
                assert_eq!(content.state, ConnectionState::Reconnecting);
                assert_eq!(
                    content.startup_notice,
                    Some(StartupNotice::Failure(
                        StartupFailureKind::RepeatedEarlyExit
                    ))
                );
            }
            other => panic!("expected startup notice in connection view, got {other:?}"),
        }
        state.apply_snapshot(snapshot(
            connecting_view(ConnectionState::Connected),
            true,
            true,
        ));
        match state.content(Duration::ZERO) {
            MainContent::Connection(content) => assert!(content.startup_notice.is_none()),
            other => panic!("expected connection view after new readiness, got {other:?}"),
        }
    }

    #[test]
    fn n1_snapshot_with_readiness_seen_shows_reconnecting_view() {
        let mut state = MainViewState::new();
        state.apply_snapshot(snapshot(
            connecting_view(ConnectionState::Reconnecting),
            false,
            true,
        ));
        match state.content(Duration::ZERO) {
            MainContent::Connection(content) => {
                assert_eq!(content.state, ConnectionState::Reconnecting);
            }
            other => panic!("expected reconnecting connection view, got {other:?}"),
        }
    }
}
