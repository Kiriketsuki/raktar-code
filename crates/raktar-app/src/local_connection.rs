//! Local connection view state of spec 14 B154 to B165.

use std::collections::BTreeMap;

use raktar_client::{ConnectionState, ConnectionUpdate, FailureReason};

use crate::local_state::{Draft, SavedThreadTexts};
use crate::supervision::{RefusalKind, StartupFailureKind, SupervisionEffect};

/// Note shown for a local connection environment mismatch. Spec 14 B162.
pub const LOCAL_ENVIRONMENT_MISMATCH_NOTE: &str =
    "Another environment answers at the local address. Restart the app.";

/// Startup notice of the desktop shell for spec 01 E5, E7 and E8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupNotice {
    Failure(StartupFailureKind),
    Refusal(RefusalKind),
}

impl StartupNotice {
    pub fn message(self) -> &'static str {
        match self {
            Self::Failure(kind) => kind.message(),
            Self::Refusal(kind) => kind.message(),
        }
    }
}

/// Cached views, query data, drafts and saved texts that belong to one environment identity.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IdentityCache {
    pub cached_views: BTreeMap<String, String>,
    pub query_data: BTreeMap<String, String>,
    pub drafts: BTreeMap<String, Draft>,
    pub thread_texts: SavedThreadTexts,
}

/// State that the GPUI view shows for the local connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalConnectionView {
    pub state: ConnectionState,
    pub reason: Option<FailureReason>,
    pub identity: Option<String>,
    pub startup_notice: Option<StartupNotice>,
    pub caches: BTreeMap<String, IdentityCache>,
}

impl LocalConnectionView {
    /// State before the first readiness report of the run. Spec 14 B165.
    pub fn initial() -> Self {
        Self {
            state: ConnectionState::Connecting,
            reason: None,
            identity: None,
            startup_notice: None,
            caches: BTreeMap::new(),
        }
    }

    /// Apply one connection update and keep only the current identity cache.
    pub fn apply_update(self, update: ConnectionUpdate) -> Self {
        let next_identity = update.identity.clone().or(self.identity.clone());
        let mut caches = self.caches;
        if let (Some(old), Some(new)) = (self.identity.as_deref(), next_identity.as_deref())
            && old != new
        {
            caches.remove(old);
        }
        Self {
            state: update.state,
            reason: update.failure.as_ref().and_then(|error| error.reason()),
            identity: next_identity,
            startup_notice: self.startup_notice,
            caches,
        }
    }

    /// Apply shell supervision effects. A startup notice keeps the connection state.
    pub fn apply_effects(self, effects: &[SupervisionEffect]) -> Self {
        let mut startup_notice = self.startup_notice;
        for effect in effects {
            match effect {
                SupervisionEffect::ReportStartupFailure(kind) => {
                    startup_notice = Some(StartupNotice::Failure(*kind));
                }
                SupervisionEffect::ReportStartupRefusal(kind) => {
                    startup_notice = Some(StartupNotice::Refusal(*kind));
                }
                SupervisionEffect::LaunchServer | SupervisionEffect::StopServer { .. } => {}
            }
        }
        Self {
            startup_notice,
            ..self
        }
    }

    /// A ready server clears the startup notice of B165.
    pub fn apply_readiness(self, ready: bool) -> Self {
        if ready && self.startup_notice.is_some() {
            Self {
                startup_notice: None,
                ..self
            }
        } else {
            self
        }
    }

    /// The person can retry while the connection reconnects or fails. Spec 14 B7.
    pub fn retry_available(&self) -> bool {
        matches!(
            self.state,
            ConnectionState::Reconnecting | ConnectionState::Failed
        )
    }

    /// Note for the person. It comes from the typed reason, never from message text.
    pub fn note(&self) -> Option<&'static str> {
        if self.reason == Some(FailureReason::EnvironmentMismatch) {
            Some(LOCAL_ENVIRONMENT_MISMATCH_NOTE)
        } else {
            None
        }
    }

    /// Cache entry for one identity, created empty when absent.
    pub fn cache_mut(&mut self, identity: &str) -> &mut IdentityCache {
        self.caches.entry(identity.to_string()).or_default()
    }
}
