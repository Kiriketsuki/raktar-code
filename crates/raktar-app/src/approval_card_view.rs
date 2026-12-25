//! GPUI rendering of approval cards and ended request rows of spec 12.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, ClickEvent, Div, FocusHandle, Font, FontStyle, FontWeight, HighlightStyle,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Role, ScrollHandle, SharedString,
    Stateful, StatefulInteractiveElement, Styled, StyledText, Window, div, px, rgb,
};

use raktar_client::ApprovalDecision;

use crate::a11y_label::as_accessible_label;
use crate::approval_card::{
    ApprovalCard, ApprovalCardInputs, ApprovalKind, ApprovalRow, PendingApprovalRequest,
};
use crate::approval_scroll::{
    REASON_INNER_MAX_HEIGHT, TextBoxSlot, approval_text_overflows, box_focus, box_shell,
    clear_card_bars, clear_reason_box, ensure_box_bar, existing_bar, remove_box_stop,
};
use crate::approval_text::{ApprovalText, ApprovalTextPart};
use crate::approval_texts;
use crate::control_look::{ControlLook, apply_control_look, control_focus_handle};
use crate::scroll_bar_view::{ScrollSource, handle_scroll_key};
use crate::shared_texts::DISABLED_DESCRIPTION;
use crate::texts;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, MESSAGE_BLOCK_GAP, TEXT_SIZE_BODY,
    TIMELINE_APPROVAL_TEXT_MAX_HEIGHT, TIMELINE_MESSAGE_PADDING_X, TIMELINE_MESSAGE_PADDING_Y,
    Theme, code_font,
};
use crate::timeline_row_view::RenderContext;
use crate::timeline_view::{DragTextProps, render_drag_text, render_plain_drag_text};

#[derive(Clone, Default)]
pub(crate) struct ApprovalDisplay {
    pub text: String,
    pub highlights: Vec<(Range<usize>, HighlightStyle)>,
}

#[derive(Clone, Copy)]
enum TextSlot {
    Detail,
    Reason,
}

pub(crate) struct CachedApprovalText {
    pub parsed: Arc<ApprovalText>,
    pub display: ApprovalDisplay,
    pub overflows: bool,
}

struct CachedSlot {
    source: String,
    width_bits: u32,
    theme: Theme,
    font: Font,
    value: Rc<CachedApprovalText>,
}

struct TextMeasure<'a> {
    width: f32,
    theme: &'a Theme,
    font: &'a Font,
    window: &'a Window,
}

#[derive(Default)]
struct ItemTextCache {
    detail: Option<CachedSlot>,
    reason: Option<CachedSlot>,
}

#[derive(Default)]
pub(crate) struct ApprovalTextCache {
    items: HashMap<String, ItemTextCache>,
}

impl ApprovalTextCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn clear(&mut self) {
        self.items.clear();
    }

    pub(crate) fn retain_ids(&mut self, keep: &HashSet<String>) {
        self.items.retain(|id, _| keep.contains(id));
    }

    pub(crate) fn clear_reason(&mut self, item_id: &str) {
        if let Some(item) = self.items.get_mut(item_id) {
            item.reason = None;
        }
    }

    fn text(
        &mut self,
        item_id: &str,
        slot: TextSlot,
        source: &str,
        measure: TextMeasure<'_>,
    ) -> Rc<CachedApprovalText> {
        if let Some(value) = self.cached(item_id, slot, source, &measure) {
            return value;
        }
        let value = build_cached_text(source, slot, &measure);
        let entry = CachedSlot {
            source: source.to_string(),
            width_bits: measure.width.to_bits(),
            theme: *measure.theme,
            font: measure.font.clone(),
            value: value.clone(),
        };
        let item = self.items.entry(item_id.to_string()).or_default();
        match slot {
            TextSlot::Detail => item.detail = Some(entry),
            TextSlot::Reason => item.reason = Some(entry),
        }
        value
    }

    fn cached(
        &self,
        item_id: &str,
        slot: TextSlot,
        source: &str,
        measure: &TextMeasure<'_>,
    ) -> Option<Rc<CachedApprovalText>> {
        let item = self.items.get(item_id)?;
        let entry = match slot {
            TextSlot::Detail => item.detail.as_ref(),
            TextSlot::Reason => item.reason.as_ref(),
        }?;
        let same_width = entry.width_bits == measure.width.to_bits();
        if entry.source == source
            && same_width
            && entry.theme == *measure.theme
            && entry.font == *measure.font
        {
            Some(entry.value.clone())
        } else {
            None
        }
    }
}

fn build_cached_text(
    source: &str,
    slot: TextSlot,
    measure: &TextMeasure<'_>,
) -> Rc<CachedApprovalText> {
    let parsed = Arc::new(ApprovalText::parse(source));
    let display = approval_display(&parsed, measure.theme);
    let max_height = match slot {
        TextSlot::Detail => TIMELINE_APPROVAL_TEXT_MAX_HEIGHT,
        TextSlot::Reason => REASON_INNER_MAX_HEIGHT,
    };
    let overflows = approval_text_overflows(
        measure.window,
        &display.text,
        measure.width,
        measure.font,
        max_height,
    );
    Rc::new(CachedApprovalText {
        parsed,
        display,
        overflows,
    })
}

pub(crate) fn render_approval_row(
    approval: &ApprovalRow,
    context: &RenderContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if approval.shows_card()
        && let Some(record) = approval.pending.as_ref()
    {
        return render_card(approval, record, context, window, cx);
    }
    render_plain_row(approval, context, window, cx)
}

fn render_card(
    approval: &ApprovalRow,
    record: &PendingApprovalRequest,
    context: &RenderContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let request_id = approval.request_id.as_str();
    let text_width = text_content_width(context.column_width);
    let detail = cached_detail(
        context,
        &approval.item_id,
        ApprovalCard::detail_source(approval),
        text_width,
        window,
    );
    let reason = ApprovalCard::reason_source(approval)
        .map(|source| cached_reason(context, &approval.item_id, source, text_width, window));
    let detail_parsed = detail.parsed.clone();
    let reason_parsed = reason.as_ref().map(|value| value.parsed.clone());
    let card = card_form(approval, record, context, detail_parsed, reason_parsed);
    let handle = detail_scroll_handle(context, &approval.item_id);
    let mut root = card_shell(approval, &card, &detail, &handle, context, cx);
    root = card_notes(root, approval, &card, reason.as_deref(), context, cx);
    root = card_feedback(root, request_id, &card, context);
    if card.actions_visible {
        root = root.child(actions_row(approval, &card, context, cx));
    }
    root.into_any_element()
}

fn cached_detail(
    context: &RenderContext,
    item_id: &str,
    source: &str,
    width: f32,
    window: &Window,
) -> Rc<CachedApprovalText> {
    let font = code_font();
    context.approval.texts.borrow_mut().text(
        item_id,
        TextSlot::Detail,
        source,
        TextMeasure {
            width,
            theme: &context.theme,
            font: &font,
            window,
        },
    )
}

fn cached_reason(
    context: &RenderContext,
    item_id: &str,
    source: &str,
    width: f32,
    window: &Window,
) -> Rc<CachedApprovalText> {
    let font = window.text_style().font();
    context.approval.texts.borrow_mut().text(
        item_id,
        TextSlot::Reason,
        source,
        TextMeasure {
            width,
            theme: &context.theme,
            font: &font,
            window,
        },
    )
}

fn card_form(
    approval: &ApprovalRow,
    record: &PendingApprovalRequest,
    context: &RenderContext,
    detail: Arc<ApprovalText>,
    reason: Option<Arc<ApprovalText>>,
) -> ApprovalCard {
    let request_id = approval.request_id.as_str();
    let answers = &context.approval.answers;
    let input = ApprovalCardInputs {
        row: approval,
        record,
        has_state_operate: context.approval.has_state_operate,
        connection_ready: context.approval.connection_ready,
        answer_unavailable: answers.answer_unavailable(request_id),
        running_answer: answers.running(request_id),
        failed_answer: answers.failed_reason(request_id),
    };
    ApprovalCard::build_with_texts(input, detail, reason)
}

fn card_shell(
    approval: &ApprovalRow,
    card: &ApprovalCard,
    detail: &CachedApprovalText,
    handle: &ScrollHandle,
    context: &RenderContext,
    cx: &mut App,
) -> Stateful<Div> {
    let request_id = approval.request_id.as_str();
    let selector = request_id.to_string();
    let label = card.kind_label();
    let mut root = div()
        .id(format!("timeline-approval-card-{request_id}"))
        .debug_selector(move || format!("timeline-approval-card-{selector}"))
        .w_full()
        .flex()
        .flex_col()
        .gap(px(MESSAGE_BLOCK_GAP))
        .px(px(TIMELINE_MESSAGE_PADDING_X))
        .py(px(TIMELINE_MESSAGE_PADDING_Y))
        .bg(rgb(context.theme.palette.panel))
        .border_1()
        .border_color(rgb(context.theme.palette.border))
        .rounded_sm()
        .role(Role::Alert)
        .aria_label(label)
        .child(kind_line(
            &approval.item_id,
            request_id,
            card.kind_word,
            context,
        ))
        .child(text_box(
            format!("timeline-approval-text-{request_id}"),
            detail,
            handle,
            context,
            true,
            &approval.item_id,
            TextBoxSlot::Detail,
            cx,
        ));
    if detail.overflows {
        root = root.child(note_line(
            format!("timeline-approval-hint-{request_id}"),
            approval_texts::APPROVAL_SCROLL_HINT,
            context.theme.palette.muted_foreground,
        ));
    }
    root
}

fn card_notes(
    mut root: Stateful<Div>,
    approval: &ApprovalRow,
    card: &ApprovalCard,
    reason: Option<&CachedApprovalText>,
    context: &RenderContext,
    cx: &mut App,
) -> Stateful<Div> {
    let request_id = approval.request_id.as_str();
    if let Some(reason) = reason {
        root = root.child(reason_block(approval, reason, context, cx));
    } else {
        clear_reason_box(context, &approval.item_id, cx);
    }
    if let Some(note) = card.paths_note {
        root = root.child(note_line(
            format!("timeline-approval-paths-note-{request_id}"),
            note,
            context.theme.palette.muted_foreground,
        ));
    }
    root
}

fn card_feedback(
    mut root: Stateful<Div>,
    request_id: &str,
    card: &ApprovalCard,
    context: &RenderContext,
) -> Stateful<Div> {
    if let Some(stale) = card.stale_notice {
        root = root.child(note_line(
            format!("timeline-approval-stale-{request_id}"),
            stale,
            context.theme.palette.danger,
        ));
    }
    if let Some(error) = card.answer_error.as_ref() {
        root = root.child(error_block(request_id, error, context));
    }
    root
}

fn kind_line(item_id: &str, request_id: &str, word: &'static str, context: &RenderContext) -> Div {
    let selector = request_id.to_string();
    div()
        .debug_selector(move || format!("timeline-approval-kind-{selector}"))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(context.theme.palette.foreground))
        .font_weight(FontWeight::SEMIBOLD)
        .child(render_plain_drag_text(item_id, 0, Arc::from(word), context))
}

pub(crate) fn styled_text(display: &ApprovalDisplay) -> StyledText {
    StyledText::new(SharedString::from(display.text.clone()))
        .with_highlights(display.highlights.clone())
}

#[allow(clippy::too_many_arguments)]
fn text_box(
    selector: String,
    cached: &CachedApprovalText,
    handle: &ScrollHandle,
    context: &RenderContext,
    code: bool,
    item_id: &str,
    slot: TextBoxSlot,
    cx: &mut App,
) -> AnyElement {
    let shell = box_shell(selector.clone(), cached, context, code);
    let block_index = if matches!(slot, TextBoxSlot::Reason) {
        2
    } else {
        1
    };
    let rendered = render_drag_text(
        DragTextProps {
            row_id: item_id,
            block_index,
            text: Arc::from(cached.display.text.as_str()),
            base_highlights: cached.display.highlights.clone(),
            allow_press_start: false,
        },
        context,
    );
    if !cached.overflows {
        return plain_text_box(shell, selector, rendered, context, item_id, slot, cx);
    }
    let focus = box_focus(context, item_id, slot, cx);
    let bar = ensure_box_bar(context, item_id, slot, handle, cx);
    let source = ScrollSource::Handle(handle.clone());
    let key_bar = bar.clone();
    let text_selector = format!("{selector}-text");
    let element = shell
        .h(px(TIMELINE_APPROVAL_TEXT_MAX_HEIGHT))
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if handle_scroll_key(&source, &key_bar, event, window, cx) {
                cx.stop_propagation();
            }
        })
        // Stop wheel propagation so an overflowing box does not also scroll the timeline list.
        .on_scroll(|_event, _window, cx| cx.stop_propagation())
        .child(
            div()
                .id(format!("{selector}-scroll"))
                .size_full()
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(handle)
                .px(px(CONTROL_PADDING_X))
                .py(px(CONTROL_PADDING_Y))
                .child(
                    div()
                        .debug_selector(move || text_selector.clone())
                        .w_full()
                        .child(rendered),
                ),
        )
        .child(bar);
    apply_control_look(
        element,
        Some(&focus),
        ControlLook::scroll_box(context.theme.palette, context.focus_origin),
    )
    .into_any_element()
}

fn plain_text_box(
    shell: Stateful<Div>,
    selector: String,
    rendered: AnyElement,
    context: &RenderContext,
    item_id: &str,
    slot: TextBoxSlot,
    cx: &mut App,
) -> AnyElement {
    remove_box_stop(context, item_id, slot);
    if let Some(bar) = existing_bar(context, item_id, slot) {
        bar.update(cx, |bar, cx| bar.cancel_drag(cx));
    }
    let text_selector = format!("{selector}-text");
    shell
        .child(
            div()
                .w_full()
                .px(px(CONTROL_PADDING_X))
                .py(px(CONTROL_PADDING_Y))
                .child(
                    div()
                        .debug_selector(move || text_selector.clone())
                        .w_full()
                        .child(rendered),
                ),
        )
        .into_any_element()
}

fn reason_block(
    approval: &ApprovalRow,
    reason: &CachedApprovalText,
    context: &RenderContext,
    cx: &mut App,
) -> Div {
    let request_id = approval.request_id.as_str();
    let handle = reason_scroll_handle(context, &approval.item_id);
    let mut block = div()
        .flex()
        .flex_col()
        .gap(px(CONTENT_GAP / 2.0))
        .w_full()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(context.theme.palette.foreground))
        .child(note_line(
            format!("timeline-approval-reason-label-{request_id}"),
            approval_texts::APPROVAL_REASON_LABEL,
            context.theme.palette.muted_foreground,
        ))
        .child(text_box(
            format!("timeline-approval-reason-{request_id}"),
            reason,
            &handle,
            context,
            false,
            &approval.item_id,
            TextBoxSlot::Reason,
            cx,
        ));
    if reason.overflows {
        block = block.child(note_line(
            format!("timeline-approval-reason-hint-{request_id}"),
            approval_texts::APPROVAL_SCROLL_HINT,
            context.theme.palette.muted_foreground,
        ));
    }
    block
}

fn error_block(request_id: &str, error: &ApprovalText, context: &RenderContext) -> AnyElement {
    let display = approval_display(error, &context.theme);
    let styled = styled_text(&display);
    let selector = request_id.to_string();
    let aria = SharedString::from(display.text);
    div()
        .id(format!("timeline-approval-error-{request_id}"))
        .debug_selector(move || format!("timeline-approval-error-{selector}"))
        .role(Role::Alert)
        .aria_label(aria)
        .w_full()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(context.theme.palette.danger))
        .child(styled)
        .into_any_element()
}

fn actions_row(
    approval: &ApprovalRow,
    card: &ApprovalCard,
    context: &RenderContext,
    cx: &mut App,
) -> Div {
    let request_id = approval.request_id.as_str();
    let item_id = approval.item_id.as_str();
    let approve_focus = action_focus(context, item_id, "approve", cx);
    let decline_focus = action_focus(context, item_id, "decline", cx);
    div()
        .flex()
        .items_center()
        .gap(px(CONTENT_GAP))
        .child(action_button(ActionButton {
            suffix: "approve",
            request_id,
            decision: ApprovalDecision::Approve,
            label: "Approve",
            aria_label: approval_texts::approve_action_label(card.kind_name),
            enabled: card.approve_enabled,
            focus: &approve_focus,
            context,
        }))
        .child(action_button(ActionButton {
            suffix: "decline",
            request_id,
            decision: ApprovalDecision::Decline,
            label: "Decline",
            aria_label: approval_texts::decline_action_label(card.kind_name),
            enabled: card.decline_enabled,
            focus: &decline_focus,
            context,
        }))
}

fn action_focus(context: &RenderContext, item_id: &str, suffix: &str, cx: &mut App) -> FocusHandle {
    let key = format!("{suffix}:{item_id}");
    if let Some(handle) = context.focus.borrow().get(&key) {
        return handle.clone();
    }
    let handle = control_focus_handle(cx);
    context.focus.borrow_mut().insert(key, handle.clone());
    handle
}

struct ActionButton<'a> {
    suffix: &'static str,
    request_id: &'a str,
    decision: ApprovalDecision,
    label: &'static str,
    aria_label: String,
    enabled: bool,
    focus: &'a FocusHandle,
    context: &'a RenderContext,
}

fn action_button(spec: ActionButton<'_>) -> AnyElement {
    let suffix = spec.suffix;
    let request_id = spec.request_id.to_string();
    let selector = spec.request_id.to_string();
    let mut button = div()
        .id(format!("timeline-approval-{suffix}-{request_id}"))
        .debug_selector(move || format!("timeline-approval-{suffix}-{selector}"))
        .role(Role::Button)
        .aria_label(spec.aria_label)
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(spec.context.theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(spec.context.theme.palette.foreground))
        .child(spec.label);
    if spec.enabled {
        let weak = spec.context.weak.clone();
        let decision = spec.decision;
        let request_id = spec.request_id.to_string();
        button = button.on_click(
            move |event: &ClickEvent, _window: &mut Window, cx: &mut App| {
                let click_count = event.click_count();
                let _ = weak.update(cx, |view, cx| {
                    view.press_approval(&request_id, decision, click_count, cx);
                });
            },
        );
    } else {
        button = button.aria_description(DISABLED_DESCRIPTION);
    }
    apply_control_look(
        button,
        Some(spec.focus),
        ControlLook::button(
            spec.context.theme.palette,
            spec.context.focus_origin,
            spec.enabled,
        ),
    )
    .into_any_element()
}

fn note_line(selector: String, text: &str, color: u32) -> Stateful<Div> {
    let aria = SharedString::from(text);
    let child = SharedString::from(text);
    let id = selector.clone();
    as_accessible_label(div().id(id).debug_selector(move || selector.clone()), aria)
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(color))
        .child(child)
}

fn render_plain_row(
    approval: &ApprovalRow,
    context: &RenderContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    clear_card_bars(context, &approval.item_id);
    let text_width = text_content_width(context.column_width);
    let detail = cached_detail(
        context,
        &approval.item_id,
        ApprovalCard::detail_source(approval),
        text_width,
        window,
    );
    let handle = detail_scroll_handle(context, &approval.item_id);
    let selector = approval.request_id.clone();
    let mut row = div()
        .id(format!("timeline-approval-done-{}", approval.item_id))
        .debug_selector(move || format!("timeline-approval-done-{selector}"))
        .w_full()
        .flex()
        .flex_col()
        .gap(px(CONTENT_GAP / 2.0))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(context.theme.palette.foreground))
        .child(plain_row_header(approval, context))
        .child(text_box(
            format!("timeline-approval-done-text-{}", approval.request_id),
            &detail,
            &handle,
            context,
            true,
            &approval.item_id,
            TextBoxSlot::DoneDetail,
            cx,
        ));
    if detail.overflows {
        row = row.child(note_line(
            format!("timeline-approval-done-hint-{}", approval.request_id),
            approval_texts::APPROVAL_SCROLL_HINT,
            context.theme.palette.muted_foreground,
        ));
    }
    row.into_any_element()
}

fn plain_row_header(approval: &ApprovalRow, context: &RenderContext) -> Div {
    let kind = ApprovalKind::from_wire(&approval.kind);
    let status = approval_status_text(approval);
    let request_id = approval.request_id.clone();
    div()
        .flex()
        .items_center()
        .gap(px(CONTENT_GAP))
        .child(render_plain_drag_text(
            &approval.item_id,
            0,
            Arc::from(kind.kind_word()),
            context,
        ))
        .children(status.map(|text| {
            let selector = request_id.clone();
            as_accessible_label(
                div()
                    .id(format!("timeline-approval-done-status-{request_id}"))
                    .debug_selector(move || format!("timeline-approval-done-status-{selector}")),
                text,
            )
            .text_color(rgb(context.theme.palette.muted_foreground))
            .child(text)
        }))
}

fn approval_status_text(approval: &ApprovalRow) -> Option<&'static str> {
    if approval.is_declined() {
        return Some(crate::tool_row_texts::STATE_DECLINED);
    }
    status_text(&approval.status)
}

fn status_text(status: &str) -> Option<&'static str> {
    match status {
        "completed" => Some(approval_texts::APPROVAL_STATUS_COMPLETED),
        "failed" => Some(texts::TIMELINE_STATUS_FAILED),
        "interrupted" => Some(texts::TIMELINE_STATUS_INTERRUPTED),
        "cancelled" => Some(texts::TIMELINE_STATUS_CANCELLED),
        _ => None,
    }
}

pub(crate) fn approval_display(parsed: &ApprovalText, theme: &Theme) -> ApprovalDisplay {
    let mut display = ApprovalDisplay::default();
    for (index, part) in parsed.parts.iter().enumerate() {
        if parsed.cut_after_part == Some(index) {
            push_hidden(&mut display, parsed.hidden_code_units, theme);
        }
        match part {
            ApprovalTextPart::Plain(text) => display.text.push_str(text),
            ApprovalTextPart::Named(name) => push_named(&mut display, name, theme),
        }
    }
    if parsed.cut_after_part == Some(parsed.parts.len()) {
        push_hidden(&mut display, parsed.hidden_code_units, theme);
    }
    display
}

fn push_named(display: &mut ApprovalDisplay, name: &str, theme: &Theme) {
    let start = display.text.len();
    display.text.push_str(name);
    let highlight = HighlightStyle {
        color: Some(rgb(theme.palette.accent).into()),
        background_color: Some(rgb(theme.palette.code_background).into()),
        font_weight: Some(FontWeight::BOLD),
        ..HighlightStyle::default()
    };
    display
        .highlights
        .push((start..display.text.len(), highlight));
}

fn push_hidden(display: &mut ApprovalDisplay, count: usize, theme: &Theme) {
    let start = display.text.len();
    display
        .text
        .push_str(&approval_texts::hidden_units_text(count));
    let highlight = HighlightStyle {
        color: Some(rgb(theme.palette.muted_foreground).into()),
        font_style: Some(FontStyle::Italic),
        ..HighlightStyle::default()
    };
    display
        .highlights
        .push((start..display.text.len(), highlight));
}

fn text_content_width(column_width: f32) -> f32 {
    (column_width - TIMELINE_MESSAGE_PADDING_X * 2.0 - CONTROL_PADDING_X * 2.0).max(0.0)
}

fn detail_scroll_handle(context: &RenderContext, item_id: &str) -> ScrollHandle {
    context
        .approval
        .scroll
        .borrow_mut()
        .entry(item_id.to_string())
        .or_default()
        .detail
        .clone()
}

fn reason_scroll_handle(context: &RenderContext, item_id: &str) -> ScrollHandle {
    let mut map = context.approval.scroll.borrow_mut();
    let handles = map.entry(item_id.to_string()).or_default();
    handles.reason.get_or_insert_with(ScrollHandle::new).clone()
}
