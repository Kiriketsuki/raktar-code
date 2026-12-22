//! Shared connection state updated by ACP callbacks and read by driver methods.

use std::sync::{Arc, Mutex, MutexGuard};

use agent_client_protocol::v1::schema::{
    SessionConfigOption, SessionModeState, SessionNotification, SessionUpdate,
};
use futures::channel::mpsc;

use crate::error::AcpError;
use crate::session::SessionSetupData;
use crate::turn::TurnSignal;

pub(crate) struct SharedState {
    inner: Mutex<SharedInner>,
}

#[derive(Default)]
struct SharedInner {
    session_id: Option<String>,
    loading_session: bool,
    setup: SessionSetupData,
    load_mode_update: Option<String>,
    load_config_options: Option<Vec<SessionConfigOption>>,
    active_turn: Option<mpsc::UnboundedSender<TurnSignal>>,
}

impl SharedState {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(SharedInner::default()),
        })
    }

    pub(crate) fn begin_new_session(&self) {
        let mut inner = self.lock();
        inner.session_id = None;
        inner.loading_session = false;
        inner.setup = SessionSetupData::default();
        inner.load_mode_update = None;
        inner.load_config_options = None;
    }

    pub(crate) fn begin_loading(&self, session_id: String) {
        let mut inner = self.lock();
        inner.session_id = Some(session_id);
        inner.loading_session = true;
        inner.setup = SessionSetupData::default();
        inner.load_mode_update = None;
        inner.load_config_options = None;
    }

    pub(crate) fn end_loading(&self) {
        self.lock().loading_session = false;
    }

    pub(crate) fn clear_session(&self) {
        let mut inner = self.lock();
        inner.session_id = None;
        inner.setup = SessionSetupData::default();
        inner.load_mode_update = None;
        inner.load_config_options = None;
    }

    pub(crate) fn set_session_id(&self, session_id: String) {
        self.lock().session_id = Some(session_id);
    }

    pub(crate) fn setup(&self) -> SessionSetupData {
        self.lock().setup.clone()
    }

    pub(crate) fn set_current_mode(&self, mode_id: &str) {
        self.lock().setup.update_mode(mode_id);
    }

    pub(crate) fn apply_response(
        &self,
        modes: Option<&SessionModeState>,
        config_options: Option<&[SessionConfigOption]>,
    ) {
        let mut inner = self.lock();
        if let Some(modes) = modes {
            inner.setup.modes = crate::session::read_modes(Some(modes));
        }
        if let Some(options) = config_options {
            inner.setup.update_config_options(options);
        }
    }

    pub(crate) fn apply_load_response(
        &self,
        modes: Option<&SessionModeState>,
        config_options: Option<&[SessionConfigOption]>,
    ) {
        let mut inner = self.lock();
        if let Some(modes) = modes {
            inner.setup.modes = crate::session::read_modes(Some(modes));
        }
        if let Some(mode_id) = inner.load_mode_update.take() {
            inner.setup.update_mode(&mode_id);
        }
        if let Some(options) = inner.load_config_options.take() {
            inner.setup.update_config_options(&options);
        } else if let Some(options) = config_options {
            inner.setup.update_config_options(options);
        }
    }

    pub(crate) fn start_turn(&self, tx: mpsc::UnboundedSender<TurnSignal>) -> Result<(), AcpError> {
        let mut inner = self.lock();
        if inner.active_turn.is_some() {
            return Err(AcpError::TurnAlreadyActive);
        }
        inner.active_turn = Some(tx);
        Ok(())
    }

    pub(crate) fn end_turn(&self) {
        self.lock().active_turn = None;
    }

    pub(crate) fn handle_notification(&self, notification: &SessionNotification) {
        let mut inner = self.lock();
        let session_matches = inner
            .session_id
            .as_ref()
            .is_none_or(|id| *id == notification.session_id.to_string());
        if !session_matches {
            return;
        }
        match &notification.update {
            SessionUpdate::AvailableCommandsUpdate(_) => {}
            SessionUpdate::CurrentModeUpdate(update) => {
                let mode_id = update.current_mode_id.to_string();
                if inner.loading_session {
                    inner.load_mode_update = Some(mode_id);
                } else {
                    inner.setup.update_mode(&mode_id);
                }
            }
            SessionUpdate::ConfigOptionUpdate(update) => {
                if inner.loading_session {
                    inner.load_config_options = Some(update.config_options.clone());
                } else {
                    inner.setup.update_config_options(&update.config_options);
                }
            }
            _ => {
                if inner.loading_session {
                    return;
                }
                let Some(tx) = inner.active_turn.as_ref() else {
                    return;
                };
                if tx
                    .unbounded_send(TurnSignal::Update(Box::new(notification.clone())))
                    .is_err()
                {
                    // The turn receiver is closed, so no reader needs this update.
                }
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, SharedInner> {
        match self.inner.lock() {
            Ok(guard) => guard,
            // No critical section can panic, so a poisoned lock still holds valid state.
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}
