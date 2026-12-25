//! GPUI row rendering of the conversation timeline of spec 11.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, Entity, FocusHandle, Font,
    InteractiveElement, IntoElement, ParentElement, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, TextRun, WeakEntity, Window, div, px, rgb,
};

use crate::a11y_label::as_accessible_label;
use crate::approval_card_view::render_approval_row;
use crate::approval_view::ApprovalRenderContext;
use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::local_time::{ClockConfig, TimeDisplay};
use crate::main_window::current_theme;
use crate::message_text_view::MessageTextBlockView;
use crate::shared_texts::{CLOSE_NOTICE_LABEL, CLOSE_NOTICE_TEXT};
use crate::texts;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, MESSAGE_BLOCK_GAP, TEXT_SIZE_BODY,
    TIMELINE_FOOTER_HEIGHT, TIMELINE_GAP, TIMELINE_MESSAGE_FOLD_HEIGHT, TIMELINE_MESSAGE_PADDING_X,
    TIMELINE_MESSAGE_PADDING_Y, TIMELINE_TEXT_LINE_HEIGHT, Theme,
};
use crate::timeline_layout::{text_is_foldable, user_box_max_width};
use crate::timeline_rows::{
    MessageRow, StatusMark, TimelineRow, TimelineRow::Assistant, TimelineRow::Tool,
    TimelineRow::User,
};
use crate::timeline_view::{
    DragTextProps, FocusMap, PaintedBlocks, SharedSelection, TimelineView, render_drag_text,
};
use crate::timeline_view_parts::{TextBlocks, TextHeights, ensure_focus_in, focus_handle};
use crate::tool_row_view::render_fold_row;
use crate::tool_row_view::{ToolRenderState, render_tool_row};

#[derive(Clone)]
pub(crate) struct RenderContext {
    pub theme: Theme,
    pub focus_origin: FocusOrigin,
    pub column_width: f32,
    pub clock: Rc<ClockConfig>,
    pub expanded: Rc<BTreeSet<String>>,
    pub focus: FocusMap,
    pub hovered: Option<String>,
    pub copied: Option<String>,
    pub text_blocks: TextBlocks,
    pub text_heights: TextHeights,
    pub weak: WeakEntity<TimelineView>,
    pub selection: SharedSelection,
    pub painted: PaintedBlocks,
    pub approval: ApprovalRenderContext,
    pub tool: ToolRenderState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TimelineEntry {
    pub row_index: usize,
    pub block_index: Option<usize>,
}

pub(crate) fn render_row(
    entry: &TimelineEntry,
    rows: &[TimelineRow],
    context: &RenderContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(row) = rows.get(entry.row_index) else {
        return div().into_any_element();
    };
    let content = match row {
        User(message) => render_user_row(message, context, window, cx),
        Assistant(message) => render_assistant_row(message, entry.block_index, context, window, cx),
        Tool(tool) => render_tool_row(tool, context, window, cx),
        TimelineRow::Approval(approval) => render_approval_row(approval, context, window, cx),
        TimelineRow::Fold(fold) => render_fold_row(fold, context, cx),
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
    cx: &mut App,
) -> AnyElement {
    let id = message.item_id.as_str();
    let copy_focus = message
        .copy_source
        .then(|| ensure_focus_in(&context.focus, &format!("copy:{id}"), cx));
    let text_width =
        (user_box_max_width(context.column_width) - TIMELINE_MESSAGE_PADDING_X * 2.0).max(0.0);
    let height = cached_text_height(context, window, id, &message.text, text_width);
    let foldable = text_is_foldable(height);
    let fold_focus = foldable.then(|| ensure_focus_in(&context.focus, &format!("fold:{id}"), cx));
    let inner_focused = blocks_for(context, id)
        .iter()
        .any(|block| block.read(cx).has_focused_control(window, cx));
    let active = context.hovered.as_deref() == Some(id)
        || copy_focus
            .as_ref()
            .is_some_and(|handle| handle.is_focused(window))
        || fold_focus
            .as_ref()
            .is_some_and(|handle| handle.is_focused(window))
        || inner_focused;
    let content = user_row_content(message, context, foldable, active);
    row_container(id, id, context, Some(texts::TIMELINE_USER_HEADING))
        .flex()
        .justify_end()
        .child(content)
        .into_any_element()
}

fn user_row_content(
    message: &MessageRow,
    context: &RenderContext,
    foldable: bool,
    active: bool,
) -> Div {
    let id = message.item_id.as_str();
    let box_el = user_box(message, context, foldable);
    let box_el = if message.status == crate::timeline_rows::EARLY_STATUS {
        div()
            .debug_selector(|| "timeline-early-box".to_string())
            .child(box_el)
            .into_any_element()
    } else {
        box_el.into_any_element()
    };
    let footer = user_footer(
        message,
        context,
        active,
        foldable,
        context.expanded.contains(id),
    );
    div()
        .flex()
        .flex_col()
        .items_end()
        .gap(px(CONTENT_GAP / 2.0))
        .max_w(px(user_box_max_width(context.column_width)))
        .child(box_el)
        .child(footer)
}

fn user_box(message: &MessageRow, context: &RenderContext, foldable: bool) -> Div {
    let id = message.item_id.as_str();
    let expanded = context.expanded.contains(id);
    let blocks = blocks_for(context, id);
    let text_box = user_text_box(message, &blocks, foldable && !expanded);
    let selector = id.to_string();
    div()
        .debug_selector(move || format!("timeline-user-box-{selector}"))
        .flex()
        .flex_col()
        .max_w(px(user_box_max_width(context.column_width)))
        .px(px(TIMELINE_MESSAGE_PADDING_X))
        .py(px(TIMELINE_MESSAGE_PADDING_Y))
        .bg(rgb(context.theme.palette.sidebar))
        .border_1()
        .border_color(rgb(context.theme.palette.border))
        .rounded_sm()
        .child(text_box)
}

fn user_text_box(
    message: &MessageRow,
    blocks: &[Entity<MessageTextBlockView>],
    folded: bool,
) -> Div {
    let mut text_box = div()
        .debug_selector({
            let id = message.item_id.clone();
            move || format!("timeline-user-text-{id}")
        })
        .flex()
        .flex_col()
        .gap(px(MESSAGE_BLOCK_GAP))
        .w_full()
        .children(blocks.iter().cloned());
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
    let copy_focus = focus_handle(&context.focus, &format!("copy:{id}"));
    let fold_focus = focus_handle(&context.focus, &format!("fold:{id}"));
    let selector = id.to_string();
    let mut footer =
        footer_bar().debug_selector(move || format!("timeline-user-footer-{selector}"));
    if let Some(mark) = message.status_mark {
        footer = footer.child(status_mark(&context.theme, id, mark));
    }
    let time = message
        .time
        .as_deref()
        .and_then(|value| context.clock.display(value));
    if active && let Some(time) = time {
        footer = footer.child(time_element(&context.theme, id, time));
    }
    if let Some(control) = copy_footer_control(message, context, active, copy_focus.as_ref()) {
        footer = footer.child(control);
    }
    if foldable && let Some(handle) = fold_focus.as_ref() {
        footer = footer.child(fold_button(
            &context.theme,
            context.focus_origin,
            id,
            expanded,
            handle,
            &context.weak,
        ));
    }
    footer
}

fn render_assistant_row(
    message: &MessageRow,
    block_index: Option<usize>,
    context: &RenderContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = message.item_id.as_str();
    let copy_focus = message
        .copy_source
        .then(|| ensure_focus_in(&context.focus, &format!("copy:{id}"), cx));
    let inner_focused = block_at(context, id, block_index.unwrap_or(0))
        .is_some_and(|block| block.read(cx).has_focused_control(window, cx));
    let active = context.hovered.as_deref() == Some(id)
        || copy_focus
            .as_ref()
            .is_some_and(|handle| handle.is_focused(window))
        || inner_focused;
    let block_count = block_count(context, id);
    let first = matches!(block_index, None | Some(0));
    let last = match block_index {
        Some(index) => index + 1 >= block_count,
        None => true,
    };
    let key = match block_index {
        Some(index) if index > 0 => format!("{id}-{index}"),
        _ => id.to_string(),
    };
    let body = assistant_body(
        message,
        block_index,
        last,
        context,
        active,
        copy_focus.as_ref(),
    );
    let heading = first.then_some(texts::APP_DISPLAY_NAME);
    row_container(id, &key, context, heading)
        .flex()
        .flex_col()
        .child(body)
        .into_any_element()
}

fn assistant_body(
    message: &MessageRow,
    block_index: Option<usize>,
    last: bool,
    context: &RenderContext,
    active: bool,
    copy_focus: Option<&FocusHandle>,
) -> Div {
    let id = message.item_id.as_str();
    let mut body = div().w_full().flex().flex_col().gap(px(CONTENT_GAP / 2.0));
    if message.empty_response {
        let note = render_drag_text(
            DragTextProps {
                row_id: id,
                block_index: 0,
                text: Arc::from(texts::TIMELINE_EMPTY_RESPONSE_NOTE),
                base_highlights: Vec::new(),
                allow_press_start: true,
            },
            context,
        );
        body = body.child(
            as_accessible_label(
                div()
                    .id(format!("timeline-empty-response-{id}"))
                    .debug_selector({
                        let id = id.to_string();
                        move || format!("timeline-empty-response-{id}")
                    }),
                texts::TIMELINE_EMPTY_RESPONSE_NOTE,
            )
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(context.theme.palette.muted_foreground))
            .child(note),
        );
    } else {
        let key = match block_index {
            Some(index) if index > 0 => format!("{id}-{index}"),
            _ => id.to_string(),
        };
        let text_body = div()
            .debug_selector(move || format!("timeline-assistant-text-{key}"))
            .flex()
            .flex_col()
            .w_full();
        let block = match block_index {
            Some(index) => block_at(context, id, index),
            None => None,
        };
        let text_body = match block {
            Some(block) => text_body.child(block.clone()),
            None => text_body,
        };
        body = body.child(text_body);
    }
    if last {
        body = body.child(assistant_footer(message, context, active, copy_focus));
    }
    body
}

fn assistant_footer(
    message: &MessageRow,
    context: &RenderContext,
    active: bool,
    copy_focus: Option<&FocusHandle>,
) -> Div {
    let id = message.item_id.as_str();
    let mut footer = footer_bar();
    if let Some(mark) = message.status_mark {
        footer = footer.child(status_mark(&context.theme, id, mark));
    } else if !message.streaming
        && let Some(time) = message
            .time
            .as_deref()
            .and_then(|value| context.clock.display(value))
    {
        footer = footer.child(time_element(&context.theme, id, time));
    }
    if let Some(control) = copy_footer_control(message, context, active, copy_focus) {
        footer = footer.child(control);
    }
    footer
}

fn copy_footer_control(
    message: &MessageRow,
    context: &RenderContext,
    active: bool,
    copy_focus: Option<&FocusHandle>,
) -> Option<AnyElement> {
    if !message.copy_source {
        return None;
    }
    let handle = copy_focus?;
    let id = message.item_id.as_str();
    let copied = context.copied.as_deref() == Some(id);
    Some(copy_button(
        &context.theme,
        context.focus_origin,
        id,
        copied,
        active,
        handle,
        &context.weak,
    ))
}

fn footer_bar() -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(CONTENT_GAP))
        .h(px(TIMELINE_FOOTER_HEIGHT))
}

fn row_container(
    id: &str,
    key: &str,
    context: &RenderContext,
    heading: Option<&'static str>,
) -> gpui::Stateful<Div> {
    let hovered_id = id.to_string();
    let weak = context.weak.clone();
    let selector = key.to_string();
    let row_id = key.to_string();
    let mut container = div()
        .id(format!("timeline-row-{row_id}"))
        .debug_selector(move || format!("timeline-row-{selector}"))
        .on_hover(move |hovered: &bool, _window: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |view, cx| {
                view.set_hovered(&hovered_id, *hovered, cx);
            });
        })
        .w_full();
    if let Some(heading) = heading {
        container = container.role(Role::Heading).aria_label(heading);
    } else {
        container = container.role(Role::Group);
    }
    container
}

fn blocks_for(context: &RenderContext, id: &str) -> Vec<Entity<MessageTextBlockView>> {
    context
        .text_blocks
        .borrow()
        .get(id)
        .cloned()
        .unwrap_or_default()
}

fn block_count(context: &RenderContext, id: &str) -> usize {
    context.text_blocks.borrow().get(id).map_or(0, Vec::len)
}

fn block_at(
    context: &RenderContext,
    id: &str,
    index: usize,
) -> Option<Entity<MessageTextBlockView>> {
    context
        .text_blocks
        .borrow()
        .get(id)
        .and_then(|blocks| blocks.get(index))
        .cloned()
}

pub(crate) fn cached_text_height(
    context: &RenderContext,
    window: &Window,
    item_id: &str,
    text: &Arc<str>,
    width: f32,
) -> f32 {
    let font = window.text_style().font();
    let scale_factor = window.scale_factor();
    context
        .text_heights
        .borrow_mut()
        .height(item_id, text, width, &font, scale_factor, || {
            measured_text_height(window, text.as_ref(), width)
        })
}

#[cfg(test)]
thread_local! {
    static MEASURE_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn reset_measure_count() {
    MEASURE_COUNT.with(|count| count.set(0));
}

#[cfg(test)]
pub(crate) fn measure_count() -> usize {
    MEASURE_COUNT.with(std::cell::Cell::get)
}

pub(crate) fn measured_text_height(window: &Window, text: &str, width: f32) -> f32 {
    let font = window.text_style().font();
    measured_text_height_in_font(window, text, width, &font)
}

pub(crate) fn measured_text_height_in_font(
    window: &Window,
    text: &str,
    width: f32,
    font: &Font,
) -> f32 {
    #[cfg(test)]
    MEASURE_COUNT.with(|count| count.set(count.get().saturating_add(1)));
    if text.is_empty() || width <= 0.0 {
        return 0.0;
    }
    let style = window.text_style();
    let runs = [TextRun {
        len: text.len(),
        font: font.clone(),
        color: style.color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }];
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

fn status_mark(theme: &Theme, id: &str, mark: StatusMark) -> AnyElement {
    let label = match mark {
        StatusMark::Failed => texts::TIMELINE_STATUS_FAILED,
        StatusMark::Interrupted => texts::TIMELINE_STATUS_INTERRUPTED,
        StatusMark::Cancelled => texts::TIMELINE_STATUS_CANCELLED,
    };
    let selector = id.to_string();
    as_accessible_label(
        div()
            .id(format!("timeline-status-{id}"))
            .debug_selector(move || format!("timeline-status-{selector}")),
        label,
    )
    .text_size(px(TEXT_SIZE_BODY))
    .text_color(rgb(theme.palette.danger))
    .child(label)
    .into_any_element()
}

fn time_element(theme: &Theme, id: &str, display: TimeDisplay) -> AnyElement {
    let hint = display.hint;
    let time_id = id.to_string();
    as_accessible_label(
        div()
            .id(format!("timeline-time-{id}"))
            .debug_selector(move || format!("timeline-time-{time_id}"))
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.muted_foreground))
            .aria_description(hint.clone())
            .tooltip(move |_window, cx| {
                let text: SharedString = hint.clone().into();
                cx.new(|_| TimelineHintView { text }).into()
            }),
        display.time.clone(),
    )
    .child(display.time)
    .into_any_element()
}

fn copy_button(
    theme: &Theme,
    focus_origin: FocusOrigin,
    id: &str,
    copied: bool,
    active: bool,
    focus: &FocusHandle,
    weak: &WeakEntity<TimelineView>,
) -> AnyElement {
    let label = if copied {
        texts::TIMELINE_COPIED_LABEL
    } else {
        texts::TIMELINE_COPY_LABEL
    };
    let weak = weak.clone();
    let item_id = id.to_string();
    let mut button = div()
        .id(format!("timeline-copy-{id}"))
        .role(Role::Button)
        .aria_label(texts::TIMELINE_COPY_ARIA_LABEL)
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
        .child(label);
    let look = if active {
        let selector = id.to_string();
        button = button
            .opacity(1.0)
            .debug_selector(move || format!("timeline-copy-{selector}"));
        ControlLook::button(theme.palette, focus_origin, true)
    } else {
        button = button.opacity(0.0);
        ControlLook::hidden_button(theme.palette, focus_origin)
    };
    apply_control_look(button, Some(focus), look).into_any_element()
}

fn fold_button(
    theme: &Theme,
    focus_origin: FocusOrigin,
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
    let button = div()
        .id(format!("timeline-fold-{id}"))
        .debug_selector(move || format!("timeline-fold-{selector}"))
        .role(Role::Button)
        .aria_label(label)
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
        .child(label);
    apply_control_look(
        button,
        Some(focus),
        ControlLook::button(theme.palette, focus_origin, true),
    )
    .into_any_element()
}

pub(crate) fn notice_close_button(
    theme: &Theme,
    focus_origin: FocusOrigin,
    focus: &FocusHandle,
    weak: &WeakEntity<TimelineView>,
) -> AnyElement {
    let weak = weak.clone();
    let button = div()
        .id("timeline-copy-notice-close")
        .debug_selector(|| "timeline-copy-notice-close".to_string())
        .role(Role::Button)
        .aria_label(CLOSE_NOTICE_LABEL)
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
        .child(CLOSE_NOTICE_TEXT);
    apply_control_look(
        button,
        Some(focus),
        ControlLook::button(theme.palette, focus_origin, true),
    )
    .into_any_element()
}

pub(crate) fn scroll_to_end_button(
    theme: &Theme,
    focus_origin: FocusOrigin,
    focus: &FocusHandle,
    weak: &WeakEntity<TimelineView>,
) -> AnyElement {
    let weak = weak.clone();
    let button = div()
        .id("timeline-scroll-to-end")
        .debug_selector(|| "timeline-scroll-to-end".to_string())
        .role(Role::Button)
        .aria_label(texts::TIMELINE_SCROLL_TO_END)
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
        .child(texts::TIMELINE_SCROLL_TO_END);
    apply_control_look(
        button,
        Some(focus),
        ControlLook::button(theme.palette, focus_origin, true),
    )
    .into_any_element()
}

pub(crate) fn note_line(
    theme: &Theme,
    selector: &'static str,
    text: &'static str,
) -> gpui::Stateful<Div> {
    as_accessible_label(
        div()
            .id(selector)
            .debug_selector(move || selector.to_string()),
        text,
    )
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
