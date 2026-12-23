//! Early session update data held before a session reply.

use agent_client_protocol::v1::schema::SessionConfigOption;

pub(crate) enum EarlyUpdateKind {
    Config(Vec<SessionConfigOption>),
    Mode(String),
}

pub(crate) struct EarlyUpdate {
    pub(crate) session_id: String,
    pub(crate) kind: EarlyUpdateKind,
}

impl EarlyUpdate {
    pub(crate) fn same_kind(&self, kind: &EarlyUpdateKind) -> bool {
        matches!(
            (&self.kind, kind),
            (EarlyUpdateKind::Config(_), EarlyUpdateKind::Config(_))
                | (EarlyUpdateKind::Mode(_), EarlyUpdateKind::Mode(_))
        )
    }
}
