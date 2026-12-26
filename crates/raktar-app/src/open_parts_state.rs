use crate::open_parts::{EscapeOutcome, OpenParts, is_frame_overlay};
use gpui::{App, Entity, KeyDownEvent, Window};
use std::collections::BTreeMap;

const SETTINGS_SCREEN_PART_ID: &str = "settings-screen";
const SETTINGS_SEARCH_QUERY_PART_ID: &str = "settings-search-query";

pub(crate) type CloseHandler = Box<dyn Fn(&mut Window, &mut App)>;

/// Shared open parts for one window.
///
/// A screen creates one state with `cx.new(|_| OpenPartsState::new())`.
/// The screen passes the entity to each shared view at creation.
/// Before a stop shortcut uses Escape, it calls `escape_is_free`.
#[derive(Default)]
pub struct OpenPartsState {
    parts: OpenParts,
    close_handlers: BTreeMap<String, CloseHandler>,
    on_open: Option<Box<dyn Fn()>>,
}

impl OpenPartsState {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn set_on_open(&mut self, handler: Box<dyn Fn()>) {
        self.on_open = Some(handler);
    }

    pub(crate) fn open(&mut self, id: String, close: CloseHandler) {
        self.close_handlers.insert(id.clone(), close);
        self.parts = self.parts.clone().open(id);
        if let Some(on_open) = self.on_open.as_ref() {
            on_open();
        }
    }

    pub(crate) fn open_above(&mut self, id: String, anchor: &str, close: CloseHandler) {
        self.close_handlers.insert(id.clone(), close);
        self.parts = self.parts.clone().open_above(id, anchor);
        if let Some(on_open) = self.on_open.as_ref() {
            on_open();
        }
    }

    pub fn has_part_above(&self, anchor: &str, ignored: &[&str]) -> bool {
        self.parts.has_part_above(anchor, ignored)
    }

    pub(crate) fn close(&mut self, id: &str) {
        self.close_handlers.remove(id);
        self.parts = self.parts.clone().remove(id);
    }

    pub(crate) fn set_busy(&mut self, id: &str, busy: bool) {
        self.parts = self.parts.clone().set_busy(id, busy);
    }

    pub fn top(&self) -> Option<&str> {
        self.parts.top()
    }

    pub fn len(&self) -> usize {
        self.parts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    pub fn modal_is_open(&self) -> bool {
        self.parts.part_ids().any(|part| !is_frame_overlay(part))
    }

    pub fn only_settings_modal_is_open(&self) -> bool {
        let mut has_settings = false;
        for part in self.parts.part_ids() {
            if is_frame_overlay(part) {
                continue;
            }
            if part == SETTINGS_SCREEN_PART_ID {
                has_settings = true;
            } else if part != SETTINGS_SEARCH_QUERY_PART_ID {
                return false;
            }
        }
        has_settings
    }

    pub fn escape_is_free(&self, is_repeat: bool) -> bool {
        self.parts.escape_is_free(is_repeat)
    }

    fn handle_escape(&mut self, is_repeat: bool, window: &mut Window, cx: &mut App) -> bool {
        let (next, outcome) = self.parts.clone().escape(is_repeat);
        self.parts = next;
        match outcome {
            EscapeOutcome::NotConsumed => false,
            EscapeOutcome::Consumed => true,
            EscapeOutcome::ClosedTop(id) => {
                if let Some(close) = self.close_handlers.remove(&id) {
                    window.defer(cx, move |window, cx| close(window, cx));
                }
                true
            }
        }
    }
}

pub(crate) fn handle_escape_key(
    parts: &Entity<OpenPartsState>,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if event.keystroke.key.as_str() != "escape" || event.keystroke.modifiers.modified() {
        return false;
    }
    let is_held = crate::x11_held_key::is_key_held(event, window, cx);
    parts.update(cx, |state, cx| state.handle_escape(is_held, window, cx))
}

pub fn escape_is_free(parts: &Entity<OpenPartsState>, is_repeat: bool, cx: &App) -> bool {
    parts.read(cx).escape_is_free(is_repeat)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handler() -> CloseHandler {
        Box::new(|_, _| {})
    }

    #[test]
    fn modal_is_open_holds_with_frame_overlays_above_or_below() {
        let mut state = OpenPartsState::new();
        assert!(!state.modal_is_open());
        state.open("sidebar-overlay".to_string(), handler());
        state.open(
            crate::work_panel_view::WORK_PANEL_OVERLAY_ID.to_string(),
            handler(),
        );
        assert!(!state.modal_is_open());
        state.open("settings-screen".to_string(), handler());
        assert!(state.modal_is_open());
        state.open("sidebar-overlay".to_string(), handler());
        assert!(state.modal_is_open());
        state.close("settings-screen");
        assert!(!state.modal_is_open());
        state.open("dialog-1".to_string(), handler());
        assert!(state.modal_is_open());
    }

    #[test]
    fn only_settings_modal_allows_search_query_part_but_not_dialog_or_panel() {
        let mut state = OpenPartsState::new();
        assert!(!state.only_settings_modal_is_open());
        state.open(SETTINGS_SEARCH_QUERY_PART_ID.to_string(), handler());
        assert!(!state.only_settings_modal_is_open());
        state.open(SETTINGS_SCREEN_PART_ID.to_string(), handler());
        assert!(state.only_settings_modal_is_open());
        state.open("dialog-1".to_string(), handler());
        assert!(!state.only_settings_modal_is_open());
        state.close("dialog-1");
        assert!(state.only_settings_modal_is_open());
        state.open("settings-search-panel".to_string(), handler());
        assert!(!state.only_settings_modal_is_open());
    }
}
