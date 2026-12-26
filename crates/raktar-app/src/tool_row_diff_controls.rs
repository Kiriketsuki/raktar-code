//! Per-file diff controls inside an open file change tool row. Spec 11 B65, A18, 12 B3, B31.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use gpui::{
    App, ClickEvent, Div, Font, InteractiveElement, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use crate::approval_card_view::{ApprovalDisplay, approval_display};
use crate::approval_text::ApprovalText;
use crate::control_look::{ControlLook, apply_control_look};
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, SIDEBAR_STATUS_FONT_SIZE, TIMELINE_TEXT_LINE_HEIGHT,
    TIMELINE_TOOL_DETAIL_MAX_HEIGHT, Theme,
};
use crate::timeline_row_view::{RenderContext, measured_text_height, measured_text_height_in_font};
use crate::timeline_view::{DragTextProps, render_drag_text};
use crate::timeline_view_parts::ensure_focus_in;
use crate::tool_row_detail::{DetailSection, detail_height};
use crate::tool_row_texts as texts;
use crate::tool_rows::{ToolDetail, ToolRow, ToolRowKind};

const DIFF_BUTTON_BORDER_WIDTH: f32 = 1.0;
const DIFF_BUTTON_PADDING_Y: f32 = 4.0;
const DIFF_BUTTON_INNER_GAP: f32 = 2.0;
const DIFF_ACTION_LINE_HEIGHT: f32 = 16.0;
const DIFF_PATH_MIN_WIDTH: f32 = 60.0;

pub(crate) type DiffDisplays = Rc<Vec<(String, ApprovalDisplay)>>;

pub(crate) fn detail_overflows(
    context: &RenderContext,
    window: &Window,
    id: &str,
    detail: Option<&ToolDetail>,
    diff_h: Option<f32>,
    width: f32,
) -> bool {
    let detail_h = detail.map_or(0.0, |content| {
        cached_detail_height(context, window, id, content, width)
    });
    let gap = if detail.is_some() && diff_h.is_some() {
        TIMELINE_TEXT_LINE_HEIGHT
    } else {
        0.0
    };
    detail_h + gap + diff_h.unwrap_or(0.0) > TIMELINE_TOOL_DETAIL_MAX_HEIGHT
}

// Counts the same texts, fonts and gaps as `detail_section` draws.
fn cached_detail_height(
    context: &RenderContext,
    window: &Window,
    item_id: &str,
    detail: &ToolDetail,
    width: f32,
) -> f32 {
    let font = window.text_style().font();
    let scale_factor = window.scale_factor();
    let measure = || {
        detail_height(detail, TIMELINE_TEXT_LINE_HEIGHT, |text, code| {
            if code {
                measured_text_height_in_font(window, text, width, &context.code_font)
            } else {
                measured_text_height(window, text, width)
            }
        })
    };
    context.text_heights.borrow_mut().detail_height(
        item_id,
        detail,
        width,
        &font,
        scale_factor,
        measure,
    )
}

pub(crate) struct DiffHeightKey<'a> {
    pub(crate) width: f32,
    pub(crate) font: &'a Font,
    pub(crate) scale_factor: f32,
}

struct CachedDiffHeight {
    width_bits: u32,
    font: Font,
    scale_bits: u32,
    height: f32,
}

struct DiffControlsEntry {
    paths: Vec<String>,
    theme: Theme,
    displays: DiffDisplays,
    height: Option<CachedDiffHeight>,
}

#[derive(Default)]
pub(crate) struct DiffControlsCache {
    entries: HashMap<String, DiffControlsEntry>,
}

impl DiffControlsCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    pub(crate) fn retain_open(&mut self, open_rows: &BTreeSet<String>) {
        self.entries.retain(|id, _| open_rows.contains(id));
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn displays_and_height(
        &mut self,
        item_id: &str,
        paths: &[String],
        theme: &Theme,
        height_key: DiffHeightKey<'_>,
        measure: impl FnOnce(&[(String, ApprovalDisplay)]) -> f32,
    ) -> (DiffDisplays, f32) {
        let needs_displays = self
            .entries
            .get(item_id)
            .is_none_or(|entry| entry.paths.as_slice() != paths || entry.theme != *theme);
        if needs_displays {
            let displays = Rc::new(build_diff_displays(paths, theme));
            self.entries.insert(
                item_id.to_string(),
                DiffControlsEntry {
                    paths: paths.to_vec(),
                    theme: *theme,
                    displays,
                    height: None,
                },
            );
        }
        let Some(entry) = self.entries.get_mut(item_id) else {
            let displays = Rc::new(build_diff_displays(paths, theme));
            let height = measure(&displays);
            return (displays, height);
        };
        let height = resolve_cached_height(entry, height_key, measure);
        (entry.displays.clone(), height)
    }
}

fn resolve_cached_height(
    entry: &mut DiffControlsEntry,
    key: DiffHeightKey<'_>,
    measure: impl FnOnce(&[(String, ApprovalDisplay)]) -> f32,
) -> f32 {
    let width_bits = key.width.to_bits();
    let scale_bits = key.scale_factor.to_bits();
    if let Some(cached) = entry.height.as_ref()
        && cached.width_bits == width_bits
        && cached.scale_bits == scale_bits
        && cached.font == *key.font
    {
        return cached.height;
    }
    let measured = measure(&entry.displays);
    entry.height = Some(CachedDiffHeight {
        width_bits,
        font: key.font.clone(),
        scale_bits,
        height: measured,
    });
    measured
}

pub(crate) fn has_file_change_diffs(row: &ToolRow) -> bool {
    row.kind == ToolRowKind::FileChange && !row.changed_files.is_empty()
}

pub(crate) fn cached_diff_controls(
    row: &ToolRow,
    context: &RenderContext,
    window: &Window,
    width: f32,
) -> (DiffDisplays, f32) {
    if !has_file_change_diffs(row) {
        return (Rc::new(Vec::new()), 0.0);
    }
    let font = window.text_style().font();
    let key = DiffHeightKey {
        width,
        font: &font,
        scale_factor: window.scale_factor(),
    };
    context.tool.diff_controls.borrow_mut().displays_and_height(
        &row.item_id,
        &row.changed_files,
        &context.theme,
        key,
        |items| changed_files_block_height(window, items, width, &context.code_font),
    )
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
    code_font: &Font,
) -> f32 {
    if items.is_empty() {
        return 0.0;
    }
    let heading = format!("{}:", texts::DETAIL_CHANGED_FILES_LABEL);
    let heading_h = measured_text_height(window, &heading, width);
    let inner_width =
        (width - CONTROL_PADDING_X * 2.0 - DIFF_BUTTON_BORDER_WIDTH * 2.0).max(DIFF_PATH_MIN_WIDTH);
    let row_gap = CONTENT_GAP / 2.0;
    let action_h = measured_text_height(window, texts::OPEN_DIFF_CONTROL_LABEL, inner_width)
        .max(DIFF_ACTION_LINE_HEIGHT);
    let mut total = heading_h;
    for (_, display) in items {
        let path_h = measured_text_height_in_font(window, &display.text, inner_width, code_font)
            .max(TIMELINE_TEXT_LINE_HEIGHT);
        total += row_gap
            + path_h
            + DIFF_BUTTON_INNER_GAP
            + action_h
            + DIFF_BUTTON_PADDING_Y * 2.0
            + DIFF_BUTTON_BORDER_WIDTH * 2.0;
        if total > TIMELINE_TOOL_DETAIL_MAX_HEIGHT {
            break;
        }
    }
    total
}

pub(crate) fn detail_body(
    id: &str,
    mut next_block: usize,
    detail: Option<&ToolDetail>,
    diff_items: &[(String, ApprovalDisplay)],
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
            body = body.child(detail_section(id, &mut next_block, section, context));
        }
    }
    if !diff_items.is_empty() {
        body = body.child(changed_files_block(id, next_block, diff_items, context, cx));
    }
    body
}

fn detail_section(
    row_id: &str,
    next_block: &mut usize,
    section: &DetailSection,
    context: &RenderContext,
) -> Div {
    let mut block = div().flex().flex_col();
    if let Some(label) = &section.label {
        let index = *next_block;
        *next_block = index.saturating_add(1);
        block = block.child(div().child(render_drag_text(
            DragTextProps {
                row_id,
                block_index: index,
                text: label.clone(),
                base_highlights: Vec::new(),
                allow_press_start: false,
            },
            context,
        )));
    }
    let index = *next_block;
    *next_block = index.saturating_add(1);
    let mut text = div().child(render_drag_text(
        DragTextProps {
            row_id,
            block_index: index,
            text: section.text.clone(),
            base_highlights: Vec::new(),
            allow_press_start: false,
        },
        context,
    ));
    if section.code {
        text = text.font(context.code_font.clone());
    }
    block.child(text)
}

pub(crate) fn changed_files_block(
    id: &str,
    start_block: usize,
    items: &[(String, ApprovalDisplay)],
    context: &RenderContext,
    cx: &mut App,
) -> Div {
    let mut block = div()
        .flex()
        .flex_col()
        .gap(px(CONTENT_GAP / 2.0))
        .child(div().child(format!("{}:", texts::DETAIL_CHANGED_FILES_LABEL)));
    for (index, (path, display)) in items.iter().enumerate() {
        let block_index = start_block.saturating_add(index);
        block = block.child(diff_file_button(
            id,
            index,
            block_index,
            path,
            display,
            context,
            cx,
        ));
    }
    block
}

#[allow(clippy::too_many_arguments)]
fn diff_file_button(
    id: &str,
    index: usize,
    block_index: usize,
    path: &str,
    display: &ApprovalDisplay,
    context: &RenderContext,
    cx: &mut App,
) -> Stateful<Div> {
    let focus_key = format!("diff-{index}:{id}");
    let handle = ensure_focus_in(&context.focus, &focus_key, cx);
    let button_id = format!("timeline-tool-diff-{id}-{index}");
    let selector_id = button_id.clone();
    let aria_label = texts::open_diff_aria_label(&display.text);
    let weak = context.weak.clone();
    let click_path = path.to_string();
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
        .child(diff_file_path(id, block_index, display, context))
        .child(diff_file_action(palette.muted_foreground))
        .on_click(move |_event: &ClickEvent, _window, cx| {
            let _ = weak.update(cx, |view, cx| view.open_diff_file(&click_path, cx));
        });
    apply_control_look(
        button,
        Some(&handle),
        ControlLook::button(palette, context.focus_origin, true),
    )
}

fn diff_file_path(
    row_id: &str,
    block_index: usize,
    display: &ApprovalDisplay,
    context: &RenderContext,
) -> Div {
    div()
        .w_full()
        .min_w(px(0.0))
        .font(context.code_font.clone())
        .child(render_drag_text(
            DragTextProps {
                row_id,
                block_index,
                text: display.text.clone(),
                base_highlights: display.highlights.clone(),
                allow_press_start: false,
            },
            context,
        ))
}

fn diff_file_action(color: u32) -> Div {
    div()
        .w_full()
        .text_size(px(SIDEBAR_STATUS_FONT_SIZE))
        .text_color(rgb(color))
        .child(texts::OPEN_DIFF_CONTROL_LABEL)
}
