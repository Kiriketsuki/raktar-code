//! Composer input rules that apply while the text field has no focus of its own.

use gpui::{Context, KeyDownEvent, Window};

use crate::composer_model::{
    ComposerKeyAction, FocusPlace, KeyModifiers, ScrollAction, UnfocusedDecision, send_key_action,
    timeline_scroll_action, unfocused_key_decision,
};
use crate::preferences::DevicePreferences;
use crate::shortcuts::Platform;

use super::mouse::key_event;
use super::undo::EditKind;
use super::view::{TextEvent, TextFieldView, TextKey};

impl TextFieldView {
    pub fn append_unfocused_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.is_empty() {
            return;
        }
        self.focus(window, cx);
        let now = self.now_ms(cx);
        let kind = if text.chars().count() == 1 && !text.contains(['\n', '\r']) {
            EditKind::Typing
        } else {
            EditKind::Paste
        };
        self.edit_model(window, cx, |model| model.append_text(text, kind, now));
    }

    pub fn compose_unfocused_text(
        &mut self,
        text: &str,
        cursor_utf16: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.is_empty() {
            return;
        }
        self.focus(window, cx);
        let now = self.now_ms(cx);
        self.edit_model(window, cx, |model| {
            model.compose_at_end(text, cursor_utf16, now)
        });
    }

    pub(crate) fn takes_unfocused_input(&self, window: &Window, cx: &gpui::App) -> bool {
        if self.focus_handle.is_focused(window) {
            return false;
        }
        let Some(root) = self.props.free_focus.as_ref() else {
            return false;
        };
        if !root.is_focused(window) {
            return false;
        }
        let open_parts = self.open_parts.read(cx).len();
        unfocused_key_decision(
            "",
            KeyModifiers::default(),
            true,
            Platform::current(),
            FocusPlace::Free,
            open_parts,
        ) == UnfocusedDecision::TypeText
    }

    pub(crate) fn accepts_input_now(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.focus_handle.is_focused(window) || self.takes_unfocused_input(window, cx)
    }

    pub(super) fn composer_scroll_key(
        &mut self,
        key: &str,
        modifiers: gpui::Modifiers,
        is_held: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let composition_open = self.model.borrow().is_composing();
        let composer_empty = self.model.borrow().is_empty();
        let (can_scroll_up, can_scroll_down) = {
            let layout = self.layout.borrow();
            (layout.can_scroll_rows(-1), layout.can_scroll_rows(1))
        };
        let action = timeline_scroll_action(
            key,
            composer_modifiers(modifiers),
            composition_open,
            composer_empty,
            can_scroll_up,
            can_scroll_down,
        );
        if action == ScrollAction::Leave {
            return false;
        }
        cx.emit(TextEvent::Scroll { action, is_held });
        true
    }

    pub(super) fn on_composer_enter(
        &mut self,
        event: &KeyDownEvent,
        primary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composition_open = self.model.borrow().is_composing();
        if composition_open {
            let now = self.now_ms(cx);
            self.edit_model(window, cx, |model| model.commit_composition(None, now));
            return;
        }
        let setting = cx
            .try_global::<DevicePreferences>()
            .map(|preferences| preferences.send_shortcut)
            .unwrap_or_default();
        let line_count = self.model.borrow().line_count();
        let is_held = crate::x11_held_key::is_key_held(event, window, cx);
        let action = send_key_action(
            "enter",
            composer_modifiers(event.keystroke.modifiers),
            is_held,
            composition_open,
            setting,
            line_count,
            Platform::current(),
        );
        match action {
            ComposerKeyAction::Send => {
                cx.emit(TextEvent::Key(key_event(
                    TextKey::Enter,
                    event,
                    primary,
                    composition_open,
                    window,
                    cx,
                )));
            }
            ComposerKeyAction::LineBreak => {
                let now = self.now_ms(cx);
                self.edit_model(window, cx, |model| model.insert_line_break(now));
            }
            ComposerKeyAction::Nothing => {}
        }
    }
}

pub(super) fn composer_modifiers(modifiers: gpui::Modifiers) -> KeyModifiers {
    KeyModifiers {
        shift: modifiers.shift,
        alt: modifiers.alt,
        control: modifiers.control,
        platform: modifiers.platform,
        function: modifiers.function,
    }
}
