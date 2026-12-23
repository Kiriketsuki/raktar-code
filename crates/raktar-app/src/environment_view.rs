//! GPUI wiring of the local environment view data and its sidebar shortcut.
use crate::environment_data::EnvironmentViewData;
use crate::main_window::MainWindow;
use crate::shortcuts::{Chord, Platform, chord_keybinding_text, effective_sidebar_toggle_chord};
use crate::sidebar_view::ToggleSidebar;
use gpui::{Action, App, Context, KeyBinding, SharedString, Unbind};
pub(crate) fn default_sidebar_shortcut_text() -> String {
    chord_keybinding_text(&effective_sidebar_toggle_chord(None), Platform::current())
}
impl MainWindow {
    pub fn apply_environment_data(&mut self, data: EnvironmentViewData, cx: &mut Context<Self>) {
        if self.environment == data {
            return;
        }
        self.environment = data;
        self.sync_sidebar_shortcut(cx);
        cx.notify();
    }
    pub(crate) fn sidebar_shortcut_chord(&self) -> Chord {
        effective_sidebar_toggle_chord(self.environment.keyboard_bindings())
    }
    fn sync_sidebar_shortcut(&mut self, cx: &mut Context<Self>) {
        let chord = self.sidebar_shortcut_chord();
        let next_text = chord_keybinding_text(&chord, Platform::current());
        let previous = self.applied_sidebar_shortcut.clone();
        if previous.as_deref() == Some(next_text.as_str()) {
            return;
        }
        let default_text = default_sidebar_shortcut_text();
        let applied = rebind_sidebar_shortcut(cx, previous.as_deref(), &next_text)
            .or_else(|| rebind_sidebar_shortcut(cx, previous.as_deref(), &default_text));
        if let Some(applied) = applied {
            self.applied_sidebar_shortcut = Some(applied);
        }
    }
}
fn rebind_sidebar_shortcut(cx: &mut App, previous: Option<&str>, next: &str) -> Option<String> {
    if previous == Some(next) {
        return Some(next.to_string());
    }
    let binding = load_sidebar_binding(cx, next)?;
    let mut bindings = Vec::new();
    if let Some(previous) = previous {
        bindings.push(load_unbind(cx, previous)?);
    }
    bindings.push(binding);
    cx.bind_keys(bindings);
    Some(next.to_string())
}
fn load_sidebar_binding(cx: &App, text: &str) -> Option<KeyBinding> {
    KeyBinding::load(text, Box::new(ToggleSidebar), None, false, None, cx).ok()
}
fn load_unbind(cx: &App, previous: &str) -> Option<KeyBinding> {
    let action = Unbind(SharedString::from(
        <ToggleSidebar as Action>::name_for_type(),
    ));
    KeyBinding::load(previous, Box::new(action), None, false, None, cx).ok()
}
