//! New thread shortcut rules of spec 08 B29, B30, E8 and E9.

use std::collections::BTreeMap;

use gpui::{Context, KeyDownEvent, Window};

use crate::catalog_data::CatalogData;
use crate::home_route::pick_project;
use crate::local_state::Draft;
use crate::main_window::{AppRuntime, MainWindow};
use crate::route_view::Route;
use crate::shortcuts::Chord;

pub const NEW_THREAD_KEY: &str = "n";
pub const NEW_THREAD_SHIFTED_KEY: &str = "o";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShortcutModifiers {
    pub primary: bool,
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
}

pub fn new_thread_chords() -> [Chord; 2] {
    [
        Chord::primary(NEW_THREAD_KEY),
        Chord {
            primary: true,
            control: false,
            alt: false,
            shift: true,
            key: NEW_THREAD_SHIFTED_KEY.to_string(),
        },
    ]
}

pub fn matches_chord(chord: &Chord, key: &str, modifiers: ShortcutModifiers) -> bool {
    chord.primary == modifiers.primary
        && chord.control == modifiers.control
        && chord.alt == modifiers.alt
        && chord.shift == modifiers.shift
        && chord.key.eq_ignore_ascii_case(key)
}

pub fn is_new_thread_shortcut(key: &str, modifiers: ShortcutModifiers) -> bool {
    new_thread_chords()
        .iter()
        .any(|chord| matches_chord(chord, key, modifiers))
}

pub fn new_thread_allowed(
    app_shown: bool,
    fatal_shown: bool,
    modal_open: bool,
    has_project: bool,
) -> bool {
    app_shown && !fatal_shown && !modal_open && has_project
}

pub fn new_thread_project_id(
    route: &Route,
    catalog: &CatalogData,
    drafts: &BTreeMap<String, Draft>,
) -> Option<String> {
    if let Some(project_id) = current_project_id(route, catalog, drafts)
        && catalog.project(&project_id).is_some()
    {
        return Some(project_id);
    }
    pick_project(catalog).map(|pick| pick.project_id)
}

fn current_project_id(
    route: &Route,
    catalog: &CatalogData,
    drafts: &BTreeMap<String, Draft>,
) -> Option<String> {
    match route {
        Route::Thread { thread_id, .. } => {
            catalog.thread(thread_id).map(|row| row.project_id.clone())
        }
        Route::Draft { draft_id } => drafts.get(draft_id).map(|draft| draft.project_id.clone()),
        Route::Home | Route::Unknown => None,
    }
}

impl MainWindow {
    pub(crate) fn on_new_thread_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.is_held {
            return false;
        }
        if !shortcut_matches(event, cx) {
            return false;
        }
        let fatal_shown = cx
            .try_global::<AppRuntime>()
            .is_some_and(|runtime| runtime.fatal_shown);
        let modal_open = !self.open_parts.read(cx).is_empty();
        let project_id = cx.try_global::<AppRuntime>().and_then(|runtime| {
            new_thread_project_id(
                self.view.route(),
                self.view.catalog(),
                &runtime.state_writer.state().drafts,
            )
        });
        if !new_thread_allowed(
            self.app_shown,
            fatal_shown,
            modal_open,
            project_id.is_some(),
        ) {
            return false;
        }
        let Some(project_id) = project_id else {
            return false;
        };
        let Ok(draft_id) = self.open_project_draft(&project_id, cx) else {
            return false;
        };
        self.open_route(Route::Draft { draft_id }, window, cx);
        true
    }
}

fn shortcut_matches(event: &KeyDownEvent, cx: &Context<MainWindow>) -> bool {
    let modifiers = event.keystroke.modifiers;
    let primary = modifiers.secondary(cx);
    is_new_thread_shortcut(
        event.keystroke.key.as_str(),
        ShortcutModifiers {
            primary,
            control: modifiers.control && !primary,
            alt: modifiers.alt,
            shift: modifiers.shift,
        },
    )
}
