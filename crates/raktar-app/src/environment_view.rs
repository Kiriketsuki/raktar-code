//! GPUI wiring of the local environment view data and its shortcuts.

use gpui::{Action, App, Context, KeyBinding, SharedString, Unbind};

use crate::app_lifecycle::{set_shortcut_bindings, shortcut_bindings};
use crate::environment_bindings::KeyboardBindings;
use crate::environment_data::EnvironmentViewData;
use crate::main_window::MainWindow;
use crate::new_thread::NewThread;
use crate::shortcuts::{
    Chord, Platform, chord_keybinding_text, effective_close_panel_tab_chords,
    effective_new_thread_chords, effective_sidebar_toggle_chord, effective_sidebar_toggle_chords,
    effective_work_panel_toggle_chords,
};
use crate::sidebar_view::ToggleSidebar;
use crate::work_panel_view::{ClosePanelTab, ToggleWorkPanel};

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

pub(crate) fn bind_default_shortcuts(cx: &mut App) -> Result<(), String> {
    let defaults = default_shortcuts();
    let mut bindings = Vec::new();
    collect_missing_bindings::<ToggleSidebar>(cx, &defaults.sidebar, &mut bindings)?;
    collect_missing_bindings::<NewThread>(cx, &defaults.new_thread, &mut bindings)?;
    collect_missing_bindings::<ToggleWorkPanel>(cx, &defaults.work_panel_toggle, &mut bindings)?;
    collect_missing_bindings::<ClosePanelTab>(cx, &defaults.close_panel_tab, &mut bindings)?;
    if !bindings.is_empty() {
        cx.bind_keys(bindings);
    }
    Ok(())
}

impl MainWindow {
    pub fn apply_environment_data(&mut self, data: EnvironmentViewData, cx: &mut Context<Self>) {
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

    pub(crate) fn sidebar_shortcut_chord(&self) -> Chord {
        effective_sidebar_toggle_chord(self.environment.keyboard_bindings())
    }

    fn sync_shortcuts(&mut self, cx: &mut Context<Self>) {
        let bindings = self.environment.keyboard_bindings();
        let next = AppliedShortcuts {
            sidebar: sidebar_shortcut_texts(bindings),
            new_thread: new_thread_shortcut_texts(bindings),
            work_panel_toggle: work_panel_toggle_shortcut_texts(bindings),
            close_panel_tab: close_panel_tab_shortcut_texts(bindings),
        };
        let previous = self.applied_shortcuts.clone();
        if previous == next {
            return;
        }
        let applied = rebind_shortcuts(cx, &previous, &next);
        self.applied_shortcuts = applied.clone();
        set_shortcut_bindings(cx, applied);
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

trait BoundAction: Action + Sized {
    fn new_action() -> Self;
}

impl BoundAction for ToggleSidebar {
    fn new_action() -> Self {
        ToggleSidebar
    }
}

impl BoundAction for NewThread {
    fn new_action() -> Self {
        NewThread
    }
}

impl BoundAction for ToggleWorkPanel {
    fn new_action() -> Self {
        ToggleWorkPanel
    }
}

impl BoundAction for ClosePanelTab {
    fn new_action() -> Self {
        ClosePanelTab
    }
}

fn collect_missing_bindings<A: BoundAction>(
    cx: &App,
    texts: &[String],
    bindings: &mut Vec<KeyBinding>,
) -> Result<(), String> {
    let already_bound = cx
        .key_bindings()
        .borrow()
        .bindings_for_action(&A::new_action())
        .next()
        .is_some();
    if already_bound {
        return Ok(());
    }
    for text in texts {
        bindings.push(load_action_binding::<A>(cx, text)?);
    }
    Ok(())
}

fn load_action_binding<A: BoundAction>(cx: &App, text: &str) -> Result<KeyBinding, String> {
    KeyBinding::load(text, Box::new(A::new_action()), None, false, None, cx)
        .map_err(|error| error.to_string())
}

fn load_unbind<A: BoundAction>(cx: &App, text: &str) -> Option<KeyBinding> {
    let action = Unbind(SharedString::from(<A as Action>::name_for_type()));
    KeyBinding::load(text, Box::new(action), None, false, None, cx).ok()
}

fn action_shortcut_changes<A: BoundAction>(
    cx: &App,
    previous: &[String],
    next: &[String],
) -> Option<Vec<KeyBinding>> {
    let mut bindings = Vec::new();
    for text in previous.iter().filter(|text| !next.contains(*text)) {
        bindings.push(load_unbind::<A>(cx, text)?);
    }
    for text in next.iter().filter(|text| !previous.contains(*text)) {
        bindings.push(load_action_binding::<A>(cx, text).ok()?);
    }
    Some(bindings)
}

fn rebind_shortcuts(
    cx: &mut App,
    previous: &AppliedShortcuts,
    next: &AppliedShortcuts,
) -> AppliedShortcuts {
    let mut applied = next.clone();
    let mut bindings = Vec::new();
    rebind_action::<ToggleSidebar>(
        cx,
        &previous.sidebar,
        &next.sidebar,
        &mut applied.sidebar,
        &mut bindings,
    );
    rebind_action::<NewThread>(
        cx,
        &previous.new_thread,
        &next.new_thread,
        &mut applied.new_thread,
        &mut bindings,
    );
    rebind_action::<ToggleWorkPanel>(
        cx,
        &previous.work_panel_toggle,
        &next.work_panel_toggle,
        &mut applied.work_panel_toggle,
        &mut bindings,
    );
    rebind_action::<ClosePanelTab>(
        cx,
        &previous.close_panel_tab,
        &next.close_panel_tab,
        &mut applied.close_panel_tab,
        &mut bindings,
    );
    if !bindings.is_empty() {
        cx.bind_keys(bindings);
    }
    applied
}

fn rebind_action<A: BoundAction>(
    cx: &App,
    previous: &[String],
    next: &[String],
    applied: &mut Vec<String>,
    bindings: &mut Vec<KeyBinding>,
) {
    match action_shortcut_changes::<A>(cx, previous, next) {
        Some(changes) => bindings.extend(changes),
        None => *applied = previous.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    fn shortcuts(
        new_thread: &str,
        work_panel_toggle: &str,
        close_panel_tab: &str,
    ) -> AppliedShortcuts {
        AppliedShortcuts {
            sidebar: vec!["ctrl+b".to_string()],
            new_thread: vec![new_thread.to_string()],
            work_panel_toggle: vec![work_panel_toggle.to_string()],
            close_panel_tab: vec![close_panel_tab.to_string()],
        }
    }

    #[gpui::test]
    fn b236_bad_panel_binding_keeps_other_action_changes(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let previous = shortcuts("ctrl+n", "ctrl-alt-b", "ctrl-w");
            let next = shortcuts("ctrl+k", "ctrl-alt-b", "a-b");
            let applied = rebind_shortcuts(cx, &previous, &next);
            assert_eq!(applied.new_thread, vec!["ctrl+k".to_string()]);
            assert_eq!(applied.close_panel_tab, previous.close_panel_tab);
        });
    }
}
