//! Pure standing connection notice of spec 08 B3 and spec 14 B7, B8, B130, B162.

use std::time::Duration;

use raktar_client::ConnectionState;

use crate::local_connection::LocalConnectionView;
use crate::notices::NoticeKind;
use crate::texts;

pub const CONNECTION_NOTICE_DELAY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionNotice {
    pub kind: NoticeKind,
    pub state: ConnectionState,
    pub state_text: &'static str,
    pub reason_text: Option<&'static str>,
    pub note: Option<&'static str>,
    pub startup_message: Option<&'static str>,
    pub retry_visible: bool,
}

impl ConnectionNotice {
    pub fn label(&self) -> String {
        let mut label = self.state_text.to_string();
        if let Some(reason) = self.reason_text {
            label.push_str(". ");
            label.push_str(reason);
        }
        if let Some(note) = self.note {
            label.push_str(". ");
            label.push_str(note);
        }
        if let Some(message) = self.startup_message {
            label.push_str(". ");
            label.push_str(message);
        }
        label
    }

    /// Return the copyable reason for an error connection notice. Spec 08 B72.
    pub fn copy_reason(&self) -> Option<String> {
        if self.kind != NoticeKind::Error {
            return None;
        }
        let parts: Vec<&str> = [self.reason_text, self.note, self.startup_message]
            .into_iter()
            .flatten()
            .collect();
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(". "))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConnectionNoticeModel {
    away_since: Option<Duration>,
}

impl ConnectionNoticeModel {
    pub fn new() -> Self {
        Self { away_since: None }
    }

    pub fn observe(
        mut self,
        view: &LocalConnectionView,
        now: Duration,
    ) -> (Self, Option<ConnectionNotice>) {
        if view.state == ConnectionState::Connected {
            self.away_since = None;
            return (self, None);
        }
        let away_since = *self.away_since.get_or_insert(now);
        let away_for = now.saturating_sub(away_since);
        let immediate = view.startup_notice.is_some() || view.state == ConnectionState::Failed;
        if !immediate && away_for < CONNECTION_NOTICE_DELAY {
            return (self, None);
        }
        let kind = if view.state == ConnectionState::Failed || view.startup_notice.is_some() {
            NoticeKind::Error
        } else {
            NoticeKind::Warning
        };
        let notice = ConnectionNotice {
            kind,
            state: view.state,
            state_text: texts::connection_state_text(view.state),
            reason_text: view.reason.map(texts::failure_reason_text),
            note: view.note(),
            startup_message: view.startup_notice.map(|notice| notice.message()),
            retry_visible: view.retry_available(),
        };
        (self, Some(notice))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_connection::LOCAL_ENVIRONMENT_MISMATCH_NOTE;
    use crate::supervision::{StartupFailureKind, SupervisionEffect};
    use raktar_client::{ClientError, ConnectionUpdate, FailureReason};

    fn update(state: ConnectionState, failure: Option<ClientError>) -> LocalConnectionView {
        LocalConnectionView::initial().apply_update(ConnectionUpdate {
            state,
            failure,
            retry_delay: None,
            identity: Some("env-a".to_string()),
            address_generation: 0,
        })
    }

    fn connected() -> LocalConnectionView {
        update(ConnectionState::Connected, None)
    }

    fn reconnecting() -> LocalConnectionView {
        update(
            ConnectionState::Reconnecting,
            Some(ClientError::transport(
                FailureReason::ConnectionBreak,
                "connection break",
            )),
        )
    }

    fn failed_mismatch() -> LocalConnectionView {
        update(
            ConnectionState::Failed,
            Some(ClientError::protocol_with(
                FailureReason::EnvironmentMismatch,
                "environment mismatch",
            )),
        )
    }

    #[test]
    fn o1_r1_3_connected_drop_for_one_second_and_connected_shows_nothing() {
        let model = ConnectionNoticeModel::new();
        let (model, notice) = model.observe(&connected(), Duration::from_secs(0));
        assert!(notice.is_none());
        let (model, notice) = model.observe(&reconnecting(), Duration::from_secs(1));
        assert!(notice.is_none());
        let (model, notice) = model.observe(&reconnecting(), Duration::from_secs(2));
        assert!(notice.is_none());
        let (model, notice) = model.observe(&connected(), Duration::from_secs(2));
        assert!(notice.is_none());
        let (_, notice) = model.observe(&connected(), Duration::from_secs(5));
        assert!(notice.is_none());
    }

    #[test]
    fn o1_b130_connected_drop_for_three_seconds_shows_after_two_and_clears_on_connect() {
        let model = ConnectionNoticeModel::new();
        let (model, notice) = model.observe(&connected(), Duration::from_secs(0));
        assert!(notice.is_none());
        let (model, notice) = model.observe(&reconnecting(), Duration::from_secs(1));
        assert!(notice.is_none());
        let (model, notice) = model.observe(&reconnecting(), Duration::from_secs(2));
        assert!(notice.is_none());
        let (model, notice) = model.observe(&reconnecting(), Duration::from_secs(3));
        let notice = notice.expect("standing notice after two seconds");
        assert_eq!(notice.state, ConnectionState::Reconnecting);
        assert_eq!(notice.state_text, "Reconnecting");
        assert_eq!(notice.reason_text, Some("connection break"));
        assert!(notice.retry_visible);
        let label = notice.label();
        assert!(label.contains("Reconnecting"));
        assert!(label.contains("connection break"));
        let (_, notice) = model.observe(&connected(), Duration::from_secs(4));
        assert!(notice.is_none());
    }

    #[test]
    fn o1_e7_e8_startup_message_shows_at_once_after_connected() {
        let model = ConnectionNoticeModel::new();
        let (model, notice) = model.observe(&connected(), Duration::from_secs(0));
        assert!(notice.is_none());
        let view = reconnecting().apply_effects(&[SupervisionEffect::ReportStartupFailure(
            StartupFailureKind::RepeatedEarlyExit,
        )]);
        let (_, notice) = model.observe(&view, Duration::from_secs(1));
        let notice = notice.expect("startup notice");
        assert!(notice.retry_visible);
        assert_eq!(
            notice.startup_message,
            Some(StartupFailureKind::RepeatedEarlyExit.message())
        );
        assert!(
            notice
                .label()
                .contains(StartupFailureKind::RepeatedEarlyExit.message())
        );
    }

    #[test]
    fn o1_b7_b162_failed_mismatch_shows_note_and_retry_at_once() {
        let model = ConnectionNoticeModel::new();
        let (model, notice) = model.observe(&connected(), Duration::from_secs(0));
        assert!(notice.is_none());
        let (_, notice) = model.observe(&failed_mismatch(), Duration::from_secs(1));
        let notice = notice.expect("failed notice at once");
        assert_eq!(notice.state, ConnectionState::Failed);
        assert_eq!(notice.state_text, "Failed");
        assert_eq!(notice.reason_text, Some("environment mismatch"));
        assert_eq!(notice.note, Some(LOCAL_ENVIRONMENT_MISMATCH_NOTE));
        assert!(notice.retry_visible);
        assert!(notice.label().contains(LOCAL_ENVIRONMENT_MISMATCH_NOTE));
        assert_eq!(
            notice.copy_reason().as_deref(),
            Some(format!("environment mismatch. {LOCAL_ENVIRONMENT_MISMATCH_NOTE}").as_str())
        );
    }

    #[test]
    fn b72_connection_notice_copy_reason_only_for_error_with_reason() {
        let model = ConnectionNoticeModel::new();
        let (model, _) = model.observe(&reconnecting(), Duration::from_secs(0));
        let (_, warn) = model.observe(&reconnecting(), Duration::from_secs(3));
        assert_eq!(warn.expect("warn").copy_reason(), None);
        let failed_plain = update(ConnectionState::Failed, None);
        let (_, plain) =
            ConnectionNoticeModel::new().observe(&failed_plain, Duration::from_secs(1));
        assert_eq!(plain.expect("plain").copy_reason(), None);
        let (_, mismatch) =
            ConnectionNoticeModel::new().observe(&failed_mismatch(), Duration::from_secs(1));
        assert!(
            mismatch
                .expect("mismatch")
                .copy_reason()
                .is_some_and(|reason| reason.contains("environment mismatch"))
        );
    }
}
