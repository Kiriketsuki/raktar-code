//! Reusable composer part with the shared text field of spec 10 B16, B72 and B76.

use gpui::prelude::*;
use gpui::{
    App, AppContext, Context, Div, Entity, EventEmitter, FocusHandle, IntoElement, Render, Role,
    Stateful, Subscription, WeakEntity, Window, div, px, rgb,
};

use crate::composer_model::ScrollAction;
use crate::composer_texts;
use crate::main_window::MainWindow;
use crate::notice_view::StandingNoticeView;
use crate::open_parts_state::OpenPartsState;
use crate::text_field::{TextConfig, TextEvent, TextFieldProps, TextFieldView, TextKey, TextModel};
use crate::texts;
use crate::theme::{CONTENT_GAP, TEXT_SIZE_BODY, Theme};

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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::x11_key_proof_log::record_focus_tag("composer", &self.focus_handle(cx));
        self.field.clone()
    }
}

pub struct ThreadComposerInput {
    pub composer: Entity<ComposerView>,
    pub composer_width: f32,
    pub limit_notice: Option<String>,
    pub approval_note: Option<String>,
    pub banner: Option<Entity<StandingNoticeView>>,
    pub row: Div,
    pub on_area_width: WeakEntity<MainWindow>,
}

pub(crate) fn render_limit_notice(theme: &Theme, text: String) -> Stateful<Div> {
    div()
        .id(composer_texts::COMPOSER_LIMIT_NOTICE_ID)
        .debug_selector(|| composer_texts::COMPOSER_LIMIT_NOTICE_ID.to_string())
        .role(Role::Alert)
        .aria_label(text.clone())
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.danger))
        .child(text)
}

pub(crate) fn render_thread_composer(theme: &Theme, input: ThreadComposerInput) -> Div {
    let mut column = div()
        .flex()
        .flex_col()
        .w(px(input.composer_width))
        .gap(px(CONTENT_GAP))
        .flex_none();
    if let Some(banner) = input.banner {
        column = column.child(div().w_full().child(banner));
    }
    if let Some(text) = input.limit_notice {
        column = column.child(render_limit_notice(theme, text));
    }
    if let Some(text) = input.approval_note {
        column = column.child(crate::approval_note_view::render_approval_note(theme, text));
    }
    column = column.child(input.composer).child(input.row);
    let area_target = input.on_area_width;
    div()
        .flex()
        .flex_col()
        .w_full()
        .flex_none()
        .items_center()
        .child(div().w_full().h(px(0.0)))
        .child(column)
        .child(div().w_full().h(px(CONTENT_GAP)))
        .on_children_prepainted(move |bounds, _window, cx| {
            let width = bounds
                .first()
                .map(|bounds| bounds.size.width.as_f32())
                .unwrap_or(0.0);
            if width > 0.0 {
                let _ =
                    area_target.update(cx, |view, cx| view.observe_thread_area_width(width, cx));
            }
        })
}
