use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

const FOREGROUND_FAILED: &str = "could not pass the foreground right";

/// Lets the running app bring its window to the front for a second start.
#[allow(unsafe_code)]
pub fn allow_foreground(process_id: u32) -> Result<(), &'static str> {
    // SAFETY: AllowSetForegroundWindow takes a process id by value and returns a BOOL.
    // It owns no memory and needs no handle that this crate must close.
    let allowed = unsafe { AllowSetForegroundWindow(process_id) };
    if allowed == 0 {
        Err(FOREGROUND_FAILED)
    } else {
        Ok(())
    }
}
