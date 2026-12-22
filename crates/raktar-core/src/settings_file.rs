use crate::DecisionState;

/// Error value while the server holds a rejected settings file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsFileRejected;

/// Refuse a settings file save while the server holds a rejected file.
pub fn settings_file_guard(state: &DecisionState) -> Result<(), SettingsFileRejected> {
    if state.settings_file_rejected() {
        Err(SettingsFileRejected)
    } else {
        Ok(())
    }
}

/// Mark the settings file rejected and restore its settings to defaults.
/// The server calls this only at its start under spec 15 B165.
pub fn reject_settings_file(state: DecisionState) -> DecisionState {
    let mut next = state;
    next.settings_file_rejected = true;
    next.display_name = None;
    next
}
