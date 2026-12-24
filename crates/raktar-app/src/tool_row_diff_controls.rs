//! Per-file diff controls inside an open file change tool row. Spec 11 B65, A18, 12 B3, B31.

use gpui::{
    App, ClickEvent, Div, InteractiveElement, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use crate::approval_card_view::{ApprovalDisplay, approval_display, styled_text};
use crate::approval_text::ApprovalText;
use crate::control_look::{ControlLook, apply_control_look};
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, SIDEBAR_STATUS_FONT_SIZE, TIMELINE_TEXT_LINE_HEIGHT, Theme,
    code_font,
};
use crate::timeline_row_view::{RenderContext, measured_text_height, measured_text_height_in_font};
use crate::timeline_view_parts::ensure_focus_in;
use crate::tool_row_detail::DetailSection;
use crate::tool_row_texts as texts;
use crate::tool_rows::{ToolDetail, ToolRow, ToolRowKind};

const DIFF_BUTTON_BORDER_WIDTH: f32 = 1.0;
const DIFF_BUTTON_PADDING_Y: f32 = 4.0;
const DIFF_BUTTON_INNER_GAP: f32 = 2.0;
const DIFF_ACTION_LINE_HEIGHT: f32 = 16.0;
const DIFF_PATH_MIN_WIDTH: f32 = 60.0;

pub(crate) fn has_file_change_diffs(row: &ToolRow) -> bool {
    row.kind == ToolRowKind::FileChange && !row.changed_files.is_empty()
}

pub(crate) fn build_diff_displays(
    paths: &[String],
    theme: &Theme,
) -> Vec<(String, ApprovalDisplay)> {
    paths
        .iter()
        .map(|path| {
            let parsed = ApprovalText::parse(path);
            let display = approval_display(&parsed, theme);
            (path.clone(), display)
        })
        .collect()
}

pub(crate) fn changed_files_block_height(
    window: &Window,
    items: &[(String, ApprovalDisplay)],
    width: f32,
) -> f32 {
    if items.is_empty() {
        return 0.0;
    }
    let heading = format!("{}:", texts::DETAIL_CHANGED_FILES_LABEL);
    let heading_h = measured_text_height(window, &heading, width);
    let inner_width =
        (width - CONTROL_PADDING_X * 2.0 - DIFF_BUTTON_BORDER_WIDTH * 2.0).max(DIFF_PATH_MIN_WIDTH);
    let font = code_font();
    let row_gap = CONTENT_GAP / 2.0;
    let action_h = measured_text_height(window, texts::OPEN_DIFF_CONTROL_LABEL, inner_width)
        .max(DIFF_ACTION_LINE_HEIGHT);
    let controls_h: f32 = items
        .iter()
        .map(|(_, display)| {
            let path_h = measured_text_height_in_font(window, &display.text, inner_width, &font)
                .max(TIMELINE_TEXT_LINE_HEIGHT);
            path_h
                + DIFF_BUTTON_INNER_GAP
                + action_h
                + DIFF_BUTTON_PADDING_Y * 2.0
                + DIFF_BUTTON_BORDER_WIDTH * 2.0
        })
        .sum();
    let gaps = row_gap * items.len() as f32;
    heading_h + controls_h + gaps
}

pub(crate) fn detail_body(
    id: &str,
    detail: Option<&ToolDetail>,
    diff_items: Vec<(String, ApprovalDisplay)>,
    context: &RenderContext,
    cx: &mut App,
) -> Div {
    let text_selector = format!("timeline-tool-detail-text-{id}");
    let mut body = div()
        .debug_selector(move || text_selector.clone())
        .flex()
        .flex_col()
        .gap(px(TIMELINE_TEXT_LINE_HEIGHT));
    if let Some(content) = detail {
        for section in content.iter() {
            body = body.child(detail_section(section));
        }
    }
    if !diff_items.is_empty() {
        body = body.child(changed_files_block(id, diff_items, context, cx));
    }
    body
}

fn detail_section(section: &DetailSection) -> Div {
    let mut block = div().flex().flex_col();
    if let Some(label) = &section.label {
        block = block.child(div().child(gpui::SharedString::from(label.clone())));
    }
    let mut text = div().child(gpui::SharedString::from(section.text.clone()));
    if section.code {
        text = text.font(code_font());
    }
    block.child(text)
}

pub(crate) fn changed_files_block(
    id: &str,
    items: Vec<(String, ApprovalDisplay)>,
    context: &RenderContext,
    cx: &mut App,
) -> Div {
    let mut block = div()
        .flex()
        .flex_col()
        .gap(px(CONTENT_GAP / 2.0))
        .child(div().child(format!("{}:", texts::DETAIL_CHANGED_FILES_LABEL)));
    for (index, (path, display)) in items.into_iter().enumerate() {
        block = block.child(diff_file_button(id, index, path, display, context, cx));
    }
    block
}

fn diff_file_button(
    id: &str,
    index: usize,
    path: String,
    display: ApprovalDisplay,
    context: &RenderContext,
    cx: &mut App,
) -> Stateful<Div> {
    let focus_key = format!("diff-{index}:{id}");
    let handle = ensure_focus_in(&context.focus, &focus_key, cx);
    let button_id = format!("timeline-tool-diff-{id}-{index}");
    let selector_id = button_id.clone();
    let aria_label = texts::open_diff_aria_label(&display.text);
    let weak = context.weak.clone();
    let palette = context.theme.palette;
    let button = div()
        .id(button_id.clone())
        .debug_selector(move || selector_id.clone())
        .accessibility_id(button_id)
        .role(Role::Button)
        .aria_label(aria_label)
        .w_full()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(DIFF_BUTTON_INNER_GAP))
        .px(px(CONTROL_PADDING_X))
        .py(px(DIFF_BUTTON_PADDING_Y))
        .bg(rgb(palette.panel))
        .border_1()
        .border_color(rgb(palette.border))
        .rounded_sm()
        .child(diff_file_path(&display))
        .child(diff_file_action(palette.muted_foreground))
        .on_click(move |_event: &ClickEvent, _window, cx| {
            let _ = weak.update(cx, |view, cx| view.open_diff_file(&path, cx));
        });
    apply_control_look(
        button,
        Some(&handle),
        ControlLook::button(palette, context.focus_origin, true),
    )
}

fn diff_file_path(display: &ApprovalDisplay) -> Div {
    div()
        .w_full()
        .min_w(px(0.0))
        .font(code_font())
        .child(styled_text(display))
}

fn diff_file_action(color: u32) -> Div {
    div()
        .w_full()
        .text_size(px(SIDEBAR_STATUS_FONT_SIZE))
        .text_color(rgb(color))
        .child(texts::OPEN_DIFF_CONTROL_LABEL)
}
