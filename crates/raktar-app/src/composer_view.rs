//! Reusable composer part with the shared text field of spec 10 B16, B72 and B76.

use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, IntoElement, Render, Subscription,
    Window,
};

use crate::composer_model::ScrollAction;
use crate::open_parts_state::OpenPartsState;
use crate::text_field::{TextConfig, TextEvent, TextFieldProps, TextFieldView, TextKey, TextModel};
use crate::texts;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposerEvent {
    Changed,
    Send,
    TimelineScroll { action: ScrollAction, is_held: bool },
    FocusIn,
    FocusOut,
}

pub struct ComposerView {
    field: Entity<TextFieldView>,
    _subscription: Subscription,
}

impl ComposerView {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        open_parts: Entity<OpenPartsState>,
        free_focus: FocusHandle,
        initial_text: &str,
    ) -> Self {
        let props = TextFieldProps::new(texts::COMPOSER_LABEL)
            .composer_mode(true)
            .free_focus(free_focus);
        let model = TextModel::new(TextConfig::multi_line()).set_value(initial_text, 0);
        let field =
            cx.new(|field_cx| TextFieldView::new(window, field_cx, open_parts, model, props));
        let subscription = cx.subscribe_in(&field, window, |this, _field, event, _window, cx| {
            this.on_field_event(event, cx);
        });
        Self {
            field,
            _subscription: subscription,
        }
    }

    pub fn field(&self) -> &Entity<TextFieldView> {
        &self.field
    }

    pub fn text(&self, cx: &App) -> String {
        self.field.read_with(cx, |field, _| field.value())
    }

    pub fn height(&self, cx: &App) -> f32 {
        self.field.read_with(cx, |field, _| field.height())
    }

    pub fn undo_depth(&self, cx: &App) -> usize {
        self.field.read_with(cx, |field, _| field.undo_depth())
    }

    pub fn is_composing(&self, cx: &App) -> bool {
        self.field.read_with(cx, |field, _| field.is_composing())
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field
            .read_with(cx, |field, _| field.focus_handle().clone())
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.field
            .update(cx, |field, cx| field.set_value_quiet(text, cx));
    }

    pub fn restore_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.field
            .update(cx, |field, cx| field.restore_value_quiet(text, cx));
    }

    pub fn append_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| {
            field.append_unfocused_text(text, window, cx)
        });
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.focus(window, cx));
    }

    pub fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if self.field.read_with(cx, |field, _| field.width()) == width {
            return;
        }
        self.field
            .update(cx, |field, cx| field.set_width_quiet(width, cx));
    }

    fn on_field_event(&mut self, event: &TextEvent, cx: &mut Context<Self>) {
        match event {
            TextEvent::Changed => cx.emit(ComposerEvent::Changed),
            TextEvent::Key(key) if key.key == TextKey::Enter && !key.repeat => {
                cx.emit(ComposerEvent::Send);
            }
            TextEvent::Scroll { action, is_held } if *action != ScrollAction::Leave => {
                cx.emit(ComposerEvent::TimelineScroll {
                    action: *action,
                    is_held: *is_held,
                });
            }
            TextEvent::FocusIn => cx.emit(ComposerEvent::FocusIn),
            TextEvent::FocusOut => cx.emit(ComposerEvent::FocusOut),
            _ => {}
        }
    }
}

impl EventEmitter<ComposerEvent> for ComposerView {}

impl Render for ComposerView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.field.clone()
    }
}
