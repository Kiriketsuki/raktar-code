//! GPUI wiring of the local environment view data and its shortcuts.

use gpui::{App, Context};

use crate::app_lifecycle::{set_shortcut_bindings, shortcut_bindings};
use crate::environment_bindings::KeyboardBindings;
use crate::environment_data::EnvironmentViewData;
use crate::main_window::MainWindow;
use crate::shortcuts::{
    Chord, Platform, chord_keybinding_text, effective_close_panel_tab_chords,
    effective_new_thread_chords, effective_sidebar_toggle_chord, effective_sidebar_toggle_chords,
    effective_work_panel_toggle_chords,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedShortcuts {
    pub sidebar: Vec<String>,
    pub new_thread: Vec<String>,
    pub work_panel_toggle: Vec<String>,
    pub close_panel_tab: Vec<String>,
}

pub(crate) fn default_shortcuts() -> AppliedShortcuts {
    AppliedShortcuts {
        sidebar: sidebar_shortcut_texts(None),
        new_thread: new_thread_shortcut_texts(None),
        work_panel_toggle: work_panel_toggle_shortcut_texts(None),
        close_panel_tab: close_panel_tab_shortcut_texts(None),
    }
}

pub(crate) fn initial_shortcuts(cx: &Context<MainWindow>) -> AppliedShortcuts {
    shortcut_bindings(cx).unwrap_or_else(default_shortcuts)
}

pub(crate) fn bind_default_shortcuts(_cx: &mut App) -> Result<(), String> {
    // Shortcuts dispatch through the unified condition-aware resolver in shortcut_host.
    Ok(())
}

impl MainWindow {
    pub fn apply_environment_data(&mut self, data: EnvironmentViewData, cx: &mut Context<Self>) {
        if let Some(data_identity) = data.environment_identity()
            && !crate::thread_data::thread_data_fits_identity(
                self.state.connection.identity.as_deref(),
                Some(data_identity),
            )
        {
            return;
        }
        self.welcome_gate.record_environment_data();
        if self.environment == data {
            return;
        }
        let sync_reset = should_sync_settings_reset(&self.environment, &data);
        let sync_binding_problem = should_sync_binding_problems(&self.environment, &data);
        self.environment = data;
        if sync_reset {
            self.sync_settings_reset_environment(cx);
        }
        if sync_binding_problem {
            self.sync_binding_problem_notice(cx);
        }
        self.sync_chooser_popup(cx);
        self.sync_shortcuts(cx);
        cx.notify();
    }

    pub(crate) fn sidebar_shortcut_chord(&self) -> Option<Chord> {
        effective_sidebar_toggle_chord(self.environment.keyboard_bindings())
    }

    pub(crate) fn sync_shortcuts(&mut self, cx: &mut Context<Self>) {
        let bindings = self.environment.keyboard_bindings();
        let next = AppliedShortcuts {
            sidebar: sidebar_shortcut_texts(bindings),
            new_thread: new_thread_shortcut_texts(bindings),
            work_panel_toggle: work_panel_toggle_shortcut_texts(bindings),
            close_panel_tab: close_panel_tab_shortcut_texts(bindings),
        };
        if self.applied_shortcuts == next {
            return;
        }
        self.applied_shortcuts = next.clone();
        set_shortcut_bindings(cx, next);
    }
}

fn should_sync_settings_reset(previous: &EnvironmentViewData, next: &EnvironmentViewData) -> bool {
    match (previous, next) {
        (EnvironmentViewData::Live(prev_parts), EnvironmentViewData::Live(next_parts)) => {
            prev_parts.server_settings != next_parts.server_settings
        }
        (_, EnvironmentViewData::Live(_)) => true,
        (_, EnvironmentViewData::NotReadYet | EnvironmentViewData::NotLive(_)) => false,
    }
}

fn should_sync_binding_problems(
    previous: &EnvironmentViewData,
    next: &EnvironmentViewData,
) -> bool {
    match (previous, next) {
        (EnvironmentViewData::Live(prev_parts), EnvironmentViewData::Live(next_parts)) => {
            prev_parts.keyboard_bindings.problems != next_parts.keyboard_bindings.problems
        }
        (_, EnvironmentViewData::Live(_)) => true,
        (_, EnvironmentViewData::NotReadYet | EnvironmentViewData::NotLive(_)) => false,
    }
}

fn sidebar_shortcut_texts(bindings: Option<&KeyboardBindings>) -> Vec<String> {
    shortcut_texts(effective_sidebar_toggle_chords(bindings))
}

fn new_thread_shortcut_texts(bindings: Option<&KeyboardBindings>) -> Vec<String> {
    shortcut_texts(effective_new_thread_chords(bindings))
}

fn work_panel_toggle_shortcut_texts(bindings: Option<&KeyboardBindings>) -> Vec<String> {
    shortcut_texts(effective_work_panel_toggle_chords(bindings))
}

fn close_panel_tab_shortcut_texts(bindings: Option<&KeyboardBindings>) -> Vec<String> {
    shortcut_texts(effective_close_panel_tab_chords(bindings))
}

fn shortcut_texts(chords: Vec<Chord>) -> Vec<String> {
    let mut texts = Vec::new();
    for chord in chords {
        let text = chord_keybinding_text(&chord, Platform::current());
        if !texts.contains(&text) {
            texts.push(text);
        }
    }
    texts
}
