//! GPUI row rendering of the conversation timeline of spec 11.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled,
    WeakEntity, Window, div, px, rgb,
};

use crate::local_time::{ClockConfig, TimeDisplay};
use crate::main_window::current_theme;
use crate::shared_texts::{CLOSE_NOTICE_LABEL, CLOSE_NOTICE_TEXT};
use crate::texts;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, TIMELINE_GAP,
    TIMELINE_MESSAGE_FOLD_HEIGHT, TIMELINE_MESSAGE_PADDING_X, TIMELINE_MESSAGE_PADDING_Y,
    TIMELINE_TEXT_LINE_HEIGHT, Theme,
};
use crate::timeline_layout::{text_is_foldable, user_box_max_width};
use crate::timeline_rows::{
    MessageRow, StatusMark, TimelineRow, TimelineRow::Assistant, TimelineRow::Tool,
    TimelineRow::User,
};
use crate::timeline_view::TimelineView;

#[derive(Clone)]
pub(crate) struct RenderContext {
    pub theme: Theme,
    pub column_width: f32,
    pub clock: Rc<ClockConfig>,
    pub expanded: Rc<BTreeSet<String>>,
    pub focus: Rc<RefCell<HashMap<String, FocusHandle>>>,
    pub hovered: Option<String>,
    pub copied: Option<String>,
    pub weak: WeakEntity<TimelineView>,
}

pub(crate) fn render_row(
    index: usize,
    entries: &Rc<Vec<TimelineRow>>,
    context: &RenderContext,
    window: &mut Window,
) -> AnyElement {
    let Some(row) = entries.get(index) else {
        return div().into_any_element();
    };
    let content = match row {
        User(message) => render_user_row(message, context, window),
        Assistant(message) => render_assistant_row(message, context, window),
        // Tool rows arrive in issue #335.
        Tool(_) => div().into_any_element(),
    };
    div()
        .w_full()
        .flex()
        .justify_center()
        .child(
            div()
                .w(px(context.column_width))
                .py(px(TIMELINE_GAP / 2.0))
                .child(content),
        )
        .into_any_element()
}

fn render_user_row(
    message: &MessageRow,
    context: &RenderContext,
    window: &mut Window,
) -> AnyElement {
    let id = message.item_id.as_str();
    let Some(row_focus) = focus_handle(context, &format!("row:{id}")) else {
        return div().into_any_element();
    };
    let copy_focus = focus_handle(context, &format!("copy:{id}"));
    let fold_focus = focus_handle(context, &format!("fold:{id}"));
    let text_width =
        (user_box_max_width(context.column_width) - TIMELINE_MESSAGE_PADDING_X * 2.0).max(0.0);
    let height = measured_text_height(window, &message.text, text_width);
    let foldable = text_is_foldable(height);
    let active = context.hovered.as_deref() == Some(id)
        || row_focus.is_focused(window)
        || copy_focus
            .as_ref()
            .is_some_and(|handle| handle.is_focused(window))
        || fold_focus
            .as_ref()
            .is_some_and(|handle| handle.is_focused(window));
    let box_el = user_box(message, context, foldable, active);
    row_container(message, context, &row_focus, texts::TIMELINE_USER_HEADING)
        .flex()
        .justify_end()
        .child(box_el)
        .into_any_element()
}

fn user_box(message: &MessageRow, context: &RenderContext, foldable: bool, active: bool) -> Div {
    let id = message.item_id.as_str();
    let expanded = context.expanded.contains(id);
    let text_box = user_text_box(message, context, foldable && !expanded);
    let footer = user_footer(message, context, active, foldable, expanded);
    div()
        .flex()
        .flex_col()
        .gap(px(CONTENT_GAP / 2.0))
        .max_w(px(user_box_max_width(context.column_width)))
        .px(px(TIMELINE_MESSAGE_PADDING_X))
        .py(px(TIMELINE_MESSAGE_PADDING_Y))
        .bg(rgb(context.theme.palette.sidebar))
        .border_1()
        .border_color(rgb(context.theme.palette.border))
        .rounded_sm()
        .child(text_box)
        .child(footer)
}

fn user_text_box(message: &MessageRow, context: &RenderContext, folded: bool) -> Div {
    let mut text_box = div()
        .debug_selector({
            let id = message.item_id.clone();
            move || format!("timeline-user-text-{id}")
        })
        .child(message_text(&context.theme, &message.text));
    if folded {
        text_box = text_box
            .max_h(px(TIMELINE_MESSAGE_FOLD_HEIGHT))
            .overflow_hidden();
    }
    text_box
}

fn user_footer(
    message: &MessageRow,
    context: &RenderContext,
    active: bool,
    foldable: bool,
    expanded: bool,
) -> Div {
    let id = message.item_id.as_str();
    let copy_focus = focus_handle(context, &format!("copy:{id}"));
    let fold_focus = focus_handle(context, &format!("fold:{id}"));
    let mut footer = div().flex().items_center().gap(px(CONTENT_GAP));
    if let Some(mark) = message.status_mark {
        footer = footer.child(status_mark(&context.theme, mark));
    }
    if active {
        if let Some(time) = message
            .time
            .as_deref()
            .and_then(|value| context.clock.display(value))
        {
            footer = footer.child(time_element(&context.theme, id, time));
        }
        if message.copy_source.is_some() {
            if let Some(handle) = copy_focus {
                let copied = context.copied.as_deref() == Some(id);
                footer = footer.child(copy_button(
                    &context.theme,
                    id,
                    copied,
                    handle,
                    &context.weak,
                ));
            }
        }
    }
    if foldable {
        if let Some(handle) = fold_focus.as_ref() {
            footer = footer.child(fold_button(
                &context.theme,
                id,
                expanded,
                handle,
                &context.weak,
            ));
        }
    }
    footer
}

fn render_assistant_row(
    message: &MessageRow,
    context: &RenderContext,
    window: &mut Window,
) -> AnyElement {
    let id = message.item_id.as_str();
    let Some(row_focus) = focus_handle(context, &format!("row:{id}")) else {
        return div().into_any_element();
    };
    let copy_focus = focus_handle(context, &format!("copy:{id}"));
    let active = context.hovered.as_deref() == Some(id)
        || row_focus.is_focused(window)
        || copy_focus
            .as_ref()
            .is_some_and(|handle| handle.is_focused(window));
    let body = assistant_body(message, context, active, copy_focus.as_ref());
    row_container(message, context, &row_focus, texts::APP_DISPLAY_NAME)
        .flex()
        .flex_col()
        .child(body)
        .into_any_element()
}

fn assistant_body(
    message: &MessageRow,
    context: &RenderContext,
    active: bool,
    copy_focus: Option<&FocusHandle>,
) -> Div {
    let id = message.item_id.as_str();
    let mut body = div().w_full().flex().flex_col().gap(px(CONTENT_GAP / 2.0));
    if message.empty_response {
        body = body.child(note_text(
            &context.theme,
            &format!("timeline-empty-response-{id}"),
            texts::TIMELINE_EMPTY_RESPONSE_NOTE,
            true,
        ));
    } else {
        body = body.child(
            div()
                .debug_selector({
                    let id = id.to_string();
                    move || format!("timeline-assistant-text-{id}")
                })
                .child(message_text(&context.theme, &message.text)),
        );
    }
    body.child(assistant_footer(message, context, active, copy_focus))
}

fn assistant_footer(
    message: &MessageRow,
    context: &RenderContext,
    active: bool,
    copy_focus: Option<&FocusHandle>,
) -> Div {
    let id = message.item_id.as_str();
    let mut footer = div().flex().items_center().gap(px(CONTENT_GAP));
    if let Some(mark) = message.status_mark {
        footer = footer.child(status_mark(&context.theme, mark));
    } else if !message.streaming {
        if let Some(time) = message
            .time
            .as_deref()
            .and_then(|value| context.clock.display(value))
        {
            footer = footer.child(time_element(&context.theme, id, time));
        }
    }
    if active && message.copy_source.is_some() {
        if let Some(handle) = copy_focus.as_ref() {
            let copied = context.copied.as_deref() == Some(id);
            footer = footer.child(copy_button(
                &context.theme,
                id,
                copied,
                handle,
                &context.weak,
            ));
        }
    }
    footer
}

fn row_container(
    message: &MessageRow,
    context: &RenderContext,
    row_focus: &FocusHandle,
    heading: &'static str,
) -> gpui::Stateful<Div> {
    let id = message.item_id.clone();
    let hovered_id = id.clone();
    let weak = context.weak.clone();
    div()
        .id(format!("timeline-row-{id}"))
        .debug_selector(move || format!("timeline-row-{id}"))
        .role(Role::Heading)
        .aria_label(heading)
        .track_focus(row_focus)
        .tab_stop(true)
        .on_hover(move |hovered: &bool, _window: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |view, cx| {
                view.set_hovered(&hovered_id, *hovered, cx);
            });
        })
        .w_full()
}

fn message_text(theme: &Theme, text: &str) -> Div {
    div()
        .w_full()
        .text_size(px(TEXT_SIZE_BODY))
        .line_height(px(TIMELINE_TEXT_LINE_HEIGHT))
        .text_color(rgb(theme.palette.foreground))
        .child(text.to_string())
}

fn note_text(theme: &Theme, selector: &str, text: &'static str, muted: bool) -> Div {
    let selector = selector.to_string();
    let color = if muted {
        theme.palette.muted_foreground
    } else {
        theme.palette.foreground
    };
    div()
        .debug_selector(move || selector.clone())
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(color))
        .child(text)
}

fn measured_text_height(window: &Window, text: &str, width: f32) -> f32 {
    if text.is_empty() || width <= 0.0 {
        return 0.0;
    }
    let runs = [window.text_style().to_run(text.len())];
    match window.text_system().shape_text(
        text.to_string().into(),
        px(TEXT_SIZE_BODY),
        &runs,
        Some(px(width)),
        None,
    ) {
        Ok(lines) => {
            let count: usize = lines
                .iter()
                .map(|line| line.wrap_boundaries().len() + 1)
                .sum();
            count as f32 * TIMELINE_TEXT_LINE_HEIGHT
        }
        Err(_) => 0.0,
    }
}

fn focus_handle(context: &RenderContext, key: &str) -> Option<FocusHandle> {
    context.focus.borrow().get(key).cloned()
}

fn status_mark(theme: &Theme, mark: StatusMark) -> AnyElement {
    let label = match mark {
        StatusMark::Failed => texts::TIMELINE_STATUS_FAILED,
        StatusMark::Interrupted => texts::TIMELINE_STATUS_INTERRUPTED,
        StatusMark::Cancelled => texts::TIMELINE_STATUS_CANCELLED,
    };
    div()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.danger))
        .child(label)
        .into_any_element()
}

fn time_element(theme: &Theme, id: &str, display: TimeDisplay) -> AnyElement {
    let hint = display.hint;
    let time_id = id.to_string();
    div()
        .id(format!("timeline-time-{id}"))
        .debug_selector(move || format!("timeline-time-{time_id}"))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.muted_foreground))
        .aria_description(hint.clone())
        .tooltip(move |_window, cx| {
            let text: SharedString = hint.clone().into();
            cx.new(|_| TimelineHintView { text }).into()
        })
        .child(display.time)
        .into_any_element()
}

fn copy_button(
    theme: &Theme,
    id: &str,
    copied: bool,
    focus: &FocusHandle,
    weak: &WeakEntity<TimelineView>,
) -> AnyElement {
    let weak = weak.clone();
    let item_id = id.to_string();
    let label = if copied {
        texts::TIMELINE_COPIED_LABEL
    } else {
        texts::TIMELINE_COPY_LABEL
    };
    let selector = id.to_string();
    div()
        .id(format!("timeline-copy-{id}"))
        .debug_selector(move || format!("timeline-copy-{selector}"))
        .role(Role::Button)
        .aria_label(texts::TIMELINE_COPY_ARIA_LABEL)
        .track_focus(focus)
        .tab_stop(true)
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .on_click(
            move |_event: &ClickEvent, _window: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |view, cx| view.copy_item(&item_id, cx));
            },
        )
        .child(label)
        .into_any_element()
}

fn fold_button(
    theme: &Theme,
    id: &str,
    expanded: bool,
    focus: &FocusHandle,
    weak: &WeakEntity<TimelineView>,
) -> AnyElement {
    let weak = weak.clone();
    let item_id = id.to_string();
    let selector = id.to_string();
    let label = if expanded {
        texts::TIMELINE_FOLD_TEXT
    } else {
        texts::TIMELINE_SHOW_ALL_TEXT
    };
    div()
        .id(format!("timeline-fold-{id}"))
        .debug_selector(move || format!("timeline-fold-{selector}"))
        .role(Role::Button)
        .aria_label(label)
        .track_focus(focus)
        .tab_stop(true)
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .on_click(
            move |_event: &ClickEvent, _window: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |view, cx| view.toggle_fold(&item_id, cx));
            },
        )
        .child(label)
        .into_any_element()
}

pub(crate) fn notice_close_button(
    theme: &Theme,
    focus: &FocusHandle,
    weak: &WeakEntity<TimelineView>,
) -> AnyElement {
    let weak = weak.clone();
    div()
        .id("timeline-copy-notice-close")
        .debug_selector(|| "timeline-copy-notice-close".to_string())
        .role(Role::Button)
        .aria_label(CLOSE_NOTICE_LABEL)
        .track_focus(focus)
        .tab_stop(true)
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .on_click(
            move |_event: &ClickEvent, _window: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |view, cx| view.dismiss_notice(cx));
            },
        )
        .child(CLOSE_NOTICE_TEXT)
        .into_any_element()
}

pub(crate) fn scroll_to_end_button(
    theme: &Theme,
    focus: &FocusHandle,
    weak: &WeakEntity<TimelineView>,
) -> AnyElement {
    let weak = weak.clone();
    div()
        .id("timeline-scroll-to-end")
        .debug_selector(|| "timeline-scroll-to-end".to_string())
        .role(Role::Button)
        .aria_label(texts::TIMELINE_SCROLL_TO_END)
        .track_focus(focus)
        .tab_stop(true)
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .bg(rgb(theme.palette.panel))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .on_click(
            move |_event: &ClickEvent, _window: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |view, cx| view.jump_to_end(cx));
            },
        )
        .child(texts::TIMELINE_SCROLL_TO_END)
        .into_any_element()
}

pub(crate) fn note_line(theme: &Theme, selector: &'static str, text: &'static str) -> Div {
    div()
        .debug_selector(move || selector.to_string())
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.muted_foreground))
        .child(text)
}

pub(crate) fn copy_notice_line(theme: &Theme, reason: &str, close: AnyElement) -> Div {
    div()
        .debug_selector(|| "timeline-copy-notice".to_string())
        .flex()
        .items_center()
        .justify_center()
        .gap(px(CONTENT_GAP))
        .w_full()
        .py(px(TIMELINE_MESSAGE_PADDING_Y))
        .bg(rgb(theme.palette.panel))
        .border_1()
        .border_color(rgb(theme.palette.danger))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.danger))
        .child(texts::timeline_copy_error(reason))
        .child(close)
}

struct TimelineHintView {
    text: SharedString,
}

impl Render for TimelineHintView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = current_theme(cx);
        div()
            .bg(rgb(theme.palette.panel))
            .border_1()
            .border_color(rgb(theme.palette.border))
            .rounded_sm()
            .px(px(CONTROL_PADDING_X))
            .py(px(CONTROL_PADDING_Y))
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.foreground))
            .child(self.text.clone())
    }
}
