//! GPUI wiring of the local environment view data and its shortcuts.

use gpui::{Action, App, Context, KeyBinding, SharedString, Unbind};

use crate::environment_bindings::KeyboardBindings;
use crate::environment_data::EnvironmentViewData;
use crate::main_window::{AppRuntime, MainWindow};
use crate::new_thread::NewThread;
use crate::shortcuts::{
    Chord, Platform, chord_keybinding_text, effective_new_thread_chords,
    effective_sidebar_toggle_chord, effective_sidebar_toggle_chords,
};
use crate::sidebar_view::ToggleSidebar;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedShortcuts {
    pub sidebar: Vec<String>,
    pub new_thread: Vec<String>,
}

pub(crate) fn default_shortcuts() -> AppliedShortcuts {
    AppliedShortcuts {
        sidebar: sidebar_shortcut_texts(None),
        new_thread: new_thread_shortcut_texts(None),
    }
}

pub(crate) fn initial_shortcuts(cx: &Context<MainWindow>) -> AppliedShortcuts {
    cx.try_global::<AppRuntime>()
        .map(|runtime| runtime.shortcut_bindings.clone())
        .unwrap_or_else(default_shortcuts)
}

pub(crate) fn bind_default_shortcuts(cx: &mut App) -> Result<(), String> {
    let defaults = default_shortcuts();
    let mut bindings = Vec::new();
    collect_missing_bindings::<ToggleSidebar>(cx, &defaults.sidebar, &mut bindings)?;
    collect_missing_bindings::<NewThread>(cx, &defaults.new_thread, &mut bindings)?;
    if !bindings.is_empty() {
        cx.bind_keys(bindings);
    }
    Ok(())
}

impl MainWindow {
    pub fn apply_environment_data(&mut self, data: EnvironmentViewData, cx: &mut Context<Self>) {
        if self.environment == data {
            return;
        }
        self.environment = data;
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
        };
        let previous = self.applied_shortcuts.clone();
        if previous == next {
            return;
        }
        let applied = rebind_shortcuts(cx, &previous, &next)
            .or_else(|| rebind_shortcuts(cx, &previous, &default_shortcuts()));
        if let Some(applied) = applied {
            self.applied_shortcuts = applied.clone();
            if cx.has_global::<AppRuntime>() {
                cx.global_mut::<AppRuntime>().shortcut_bindings = applied;
            }
        }
    }
}

fn sidebar_shortcut_texts(bindings: Option<&KeyboardBindings>) -> Vec<String> {
    shortcut_texts(effective_sidebar_toggle_chords(bindings))
}

fn new_thread_shortcut_texts(bindings: Option<&KeyboardBindings>) -> Vec<String> {
    shortcut_texts(effective_new_thread_chords(bindings))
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
) -> Option<AppliedShortcuts> {
    let mut bindings =
        action_shortcut_changes::<ToggleSidebar>(cx, &previous.sidebar, &next.sidebar)?;
    bindings.extend(action_shortcut_changes::<NewThread>(
        cx,
        &previous.new_thread,
        &next.new_thread,
    )?);
    if !bindings.is_empty() {
        cx.bind_keys(bindings);
    }
    Some(next.clone())
}
