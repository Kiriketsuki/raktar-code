//! GPUI rendering of approval cards and ended request rows of spec 12.

use std::ops::Range;

use gpui::{
    AnyElement, App, AppContext, ClickEvent, Div, FocusHandle, FontStyle, FontWeight,
    HighlightStyle, InteractiveElement, IntoElement, ParentElement, Role, ScrollHandle,
    SharedString, Stateful, StatefulInteractiveElement, Styled, StyledText, Window, div, px, rgb,
};

use raktar_client::ApprovalDecision;

use crate::approval_card::{
    ApprovalCard, ApprovalCardInputs, ApprovalKind, ApprovalRow, PendingApprovalRequest,
};
use crate::approval_text::{ApprovalText, ApprovalTextPart};
use crate::approval_texts;
use crate::shared_texts::DISABLED_DESCRIPTION;
use crate::texts;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, MESSAGE_BLOCK_GAP, TEXT_SIZE_BODY,
    TIMELINE_APPROVAL_TEXT_MAX_HEIGHT, TIMELINE_MESSAGE_PADDING_X, TIMELINE_MESSAGE_PADDING_Y,
    Theme,
};
use crate::timeline_row_view::{RenderContext, measured_text_height};
use crate::timeline_view_parts::ensure_focus_in;

#[derive(Default)]
struct ApprovalDisplay {
    text: String,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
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
    render_plain_row(approval, context)
}

fn render_card(
    approval: &ApprovalRow,
    record: &PendingApprovalRequest,
    context: &RenderContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let card = card_form(approval, record, context);
    let request_id = approval.request_id.as_str();
    let display = approval_display(&card.detail, &context.theme);
    let text_width = text_content_width(context.column_width);
    let overflows =
        measured_text_height(window, &display.text, text_width) > TIMELINE_APPROVAL_TEXT_MAX_HEIGHT;
    let handle = scroll_handle(context, &approval.item_id);
    let mut root = card_shell(approval, &card, &display, overflows, &handle, context);
    root = card_notes(root, approval, &card, context);
    root = card_feedback(root, request_id, &card, context);
    if card.actions_visible {
        root = root.child(actions_row(approval, &card, context, cx));
    }
    root.into_any_element()
}

fn card_shell(
    approval: &ApprovalRow,
    card: &ApprovalCard,
    display: &ApprovalDisplay,
    overflows: bool,
    handle: &ScrollHandle,
    context: &RenderContext,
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
        .child(kind_line(request_id, card.kind_word, &context.theme))
        .child(detail_box(
            request_id,
            display,
            overflows,
            handle,
            &context.theme,
        ));
    if overflows {
        root = root.child(note_line(
            format!("timeline-approval-hint-{request_id}"),
            approval_texts::APPROVAL_SCROLL_HINT,
            context.theme.palette.muted_foreground,
        ));
    }
    root
}

fn card_form(
    approval: &ApprovalRow,
    record: &PendingApprovalRequest,
    context: &RenderContext,
) -> ApprovalCard {
    let request_id = approval.request_id.as_str();
    let answers = &context.approval.answers;
    ApprovalCard::build(ApprovalCardInputs {
        row: approval,
        record,
        has_state_operate: context.approval.has_state_operate,
        connection_ready: context.approval.connection_ready,
        running_answer: answers.running(request_id),
        failed_answer: answers.failed_reason(request_id),
    })
}

fn card_notes(
    mut root: Stateful<Div>,
    approval: &ApprovalRow,
    card: &ApprovalCard,
    context: &RenderContext,
) -> Stateful<Div> {
    let request_id = approval.request_id.as_str();
    if let Some(reason) = card.reason.as_ref() {
        root = root.child(reason_block(request_id, reason, context));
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

fn kind_line(request_id: &str, word: &'static str, theme: &Theme) -> Div {
    let selector = request_id.to_string();
    div()
        .debug_selector(move || format!("timeline-approval-kind-{selector}"))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .font_weight(FontWeight::SEMIBOLD)
        .child(word)
}

fn detail_box(
    request_id: &str,
    display: &ApprovalDisplay,
    overflows: bool,
    handle: &ScrollHandle,
    theme: &Theme,
) -> AnyElement {
    let selector = request_id.to_string();
    let aria = SharedString::from(display.text.clone());
    let mut text_box = div()
        .id(format!("timeline-approval-text-{request_id}"))
        .debug_selector(move || format!("timeline-approval-text-{selector}"))
        .role(Role::Label)
        .aria_label(aria)
        .w_full()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .bg(rgb(theme.palette.code_background))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground));
    if overflows {
        text_box = text_box
            .h(px(TIMELINE_APPROVAL_TEXT_MAX_HEIGHT))
            .overflow_y_scroll()
            .track_scroll(handle);
    }
    let styled = styled_text(display);
    text_box.child(styled).into_any_element()
}

fn styled_text(display: &ApprovalDisplay) -> StyledText {
    StyledText::new(SharedString::from(display.text.clone()))
        .with_highlights(display.highlights.clone())
}

fn reason_block(request_id: &str, reason: &ApprovalText, context: &RenderContext) -> Div {
    let display = approval_display(reason, &context.theme);
    let styled = styled_text(&display);
    let selector = request_id.to_string();
    let aria = SharedString::from(display.text);
    div()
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
        .child(
            div()
                .id(format!("timeline-approval-reason-{request_id}"))
                .debug_selector(move || format!("timeline-approval-reason-{selector}"))
                .role(Role::Label)
                .aria_label(aria)
                .w_full()
                .child(styled),
        )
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
    ensure_focus_in(&context.focus, &format!("{suffix}:{item_id}"), || {
        cx.focus_handle()
    })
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
    let color = if spec.enabled {
        spec.context.theme.palette.foreground
    } else {
        spec.context.theme.palette.muted_foreground
    };
    let mut button = div()
        .id(format!("timeline-approval-{suffix}-{request_id}"))
        .debug_selector(move || format!("timeline-approval-{suffix}-{selector}"))
        .role(Role::Button)
        .aria_label(spec.aria_label)
        .track_focus(spec.focus)
        .tab_stop(true)
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(spec.context.theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(color))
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
    button.into_any_element()
}

fn note_line(selector: String, text: &str, color: u32) -> Stateful<Div> {
    let aria = SharedString::from(text);
    let child = SharedString::from(text);
    let id = selector.clone();
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .role(Role::Label)
        .aria_label(aria)
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(color))
        .child(child)
}

fn render_plain_row(approval: &ApprovalRow, context: &RenderContext) -> AnyElement {
    let kind = ApprovalKind::from_wire(&approval.kind);
    let detail = if approval.detail.is_empty() {
        approval_texts::APPROVAL_NO_TEXT
    } else {
        approval.detail.as_str()
    };
    let parsed = ApprovalText::parse(detail);
    let display = approval_display(&parsed, &context.theme);
    let styled = styled_text(&display);
    let selector = approval.request_id.clone();
    let aria = SharedString::from(display.text.clone());
    let status = status_text(&approval.status);
    div()
        .id(format!("timeline-approval-done-{}", approval.item_id))
        .debug_selector(move || format!("timeline-approval-done-{selector}"))
        .w_full()
        .flex()
        .flex_col()
        .gap(px(CONTENT_GAP / 2.0))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(context.theme.palette.foreground))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(CONTENT_GAP))
                .child(kind.kind_word())
                .children(status.map(|text| {
                    div()
                        .text_color(rgb(context.theme.palette.muted_foreground))
                        .child(text)
                })),
        )
        .child(
            div()
                .id(format!(
                    "timeline-approval-done-text-{}",
                    approval.request_id
                ))
                .role(Role::Label)
                .aria_label(aria)
                .w_full()
                .child(styled),
        )
        .into_any_element()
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

fn approval_display(parsed: &ApprovalText, theme: &Theme) -> ApprovalDisplay {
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

fn scroll_handle(context: &RenderContext, item_id: &str) -> ScrollHandle {
    context
        .approval
        .scroll
        .borrow_mut()
        .entry(item_id.to_string())
        .or_insert_with(ScrollHandle::new)
        .clone()
}
