//! GPUI wiring of the local environment view data and its sidebar shortcut.

use gpui::{Action, App, Context, KeyBinding, SharedString, Unbind};

use crate::environment_data::EnvironmentViewData;
use crate::main_window::{AppRuntime, MainWindow};
use crate::shortcuts::{
    Chord, Platform, chord_keybinding_text, effective_sidebar_toggle_chord,
    effective_sidebar_toggle_chords,
};
use crate::sidebar_view::ToggleSidebar;

pub(crate) fn default_sidebar_shortcut_text() -> String {
    chord_keybinding_text(&effective_sidebar_toggle_chord(None), Platform::current())
}

pub(crate) fn initial_sidebar_shortcuts(cx: &Context<MainWindow>) -> Vec<String> {
    cx.try_global::<AppRuntime>()
        .map(|runtime| runtime.sidebar_shortcuts.clone())
        .unwrap_or_else(|| vec![default_sidebar_shortcut_text()])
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

    fn sidebar_shortcut_chords(&self) -> Vec<Chord> {
        effective_sidebar_toggle_chords(self.environment.keyboard_bindings())
    }

    fn sync_sidebar_shortcut(&mut self, cx: &mut Context<Self>) {
        let mut next = Vec::new();
        for chord in self.sidebar_shortcut_chords() {
            let text = chord_keybinding_text(&chord, Platform::current());
            if !next.contains(&text) {
                next.push(text);
            }
        }
        let previous = self.applied_sidebar_shortcuts.clone();
        if previous == next {
            return;
        }
        let applied = rebind_sidebar_shortcuts(cx, &previous, &next).or_else(|| {
            rebind_sidebar_shortcuts(cx, &previous, &[default_sidebar_shortcut_text()])
        });
        if let Some(applied) = applied {
            self.applied_sidebar_shortcuts = applied.clone();
            if cx.has_global::<AppRuntime>() {
                cx.global_mut::<AppRuntime>().sidebar_shortcuts = applied;
            }
        }
    }
}

fn rebind_sidebar_shortcuts(
    cx: &mut App,
    previous: &[String],
    next: &[String],
) -> Option<Vec<String>> {
    let mut bindings = Vec::new();
    for text in previous.iter().filter(|text| !next.contains(*text)) {
        bindings.push(load_unbind(cx, text)?);
    }
    for text in next.iter().filter(|text| !previous.contains(*text)) {
        bindings.push(load_sidebar_binding(cx, text)?);
    }
    if !bindings.is_empty() {
        cx.bind_keys(bindings);
    }
    Some(next.to_vec())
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
