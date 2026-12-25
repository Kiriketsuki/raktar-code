//! Shared selection snapshot, painted block tracking and drag-over text rendering.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Bounds, HighlightStyle, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Point, SharedString, Styled, StyledText, TextLayout,
    WeakEntity, Window, div, px,
};

use crate::message_text_inline::push_styled_range;
use crate::theme::Palette;
use crate::timeline_row_view::RenderContext;
use crate::timeline_selection::TimelineSelection;
use crate::timeline_view::TimelineView;

const PAINTED_CACHE_PRUNE_LIMIT: usize = 256;

pub(crate) type PaintedBlockKey = (String, usize, usize);

#[derive(Clone, Default)]
pub(crate) struct SelectionSnapshot {
    pub(crate) selection: TimelineSelection,
    pub(crate) row_positions: Rc<HashMap<String, usize>>,
}

impl SelectionSnapshot {
    pub(crate) fn range_for_block(
        &self,
        row_id: &str,
        block_index: usize,
        block_text: &str,
    ) -> Option<Range<usize>> {
        self.selection
            .range_for_block(row_id, block_index, block_text, |id| {
                self.row_positions.get(id).copied()
            })
    }
}

pub(crate) type SharedSelection = Rc<RefCell<SelectionSnapshot>>;

#[derive(Clone)]
pub(crate) struct PaintedBlockEntry {
    pub(crate) row_id: String,
    pub(crate) block_index: usize,
    pub(crate) piece_offset: usize,
    pub(crate) piece_len: usize,
    pub(crate) full_text: Arc<str>,
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) layout: Option<TextLayout>,
    pub(crate) frame_id: u64,
}

#[derive(Clone, Default)]
pub(crate) struct PaintedBlocks {
    pub(crate) entries: Rc<RefCell<HashMap<PaintedBlockKey, PaintedBlockEntry>>>,
    pub(crate) frame_id: Rc<Cell<u64>>,
}

impl PaintedBlocks {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn next_frame(&self) -> u64 {
        let prev = self.frame_id.get();
        let next = prev.wrapping_add(1);
        self.frame_id.set(next);
        let mut map = self.entries.borrow_mut();
        if map.len() > PAINTED_CACHE_PRUNE_LIMIT {
            map.retain(|_, entry| entry.frame_id == prev);
        }
        next
    }

    pub(crate) fn clear(&self) {
        self.entries.borrow_mut().clear();
    }

    pub(crate) fn retain_rows(&self, keep: &HashMap<String, usize>) {
        self.entries
            .borrow_mut()
            .retain(|(row_id, _, _), _| keep.contains_key(row_id));
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record(
        &self,
        row_id: &str,
        block_index: usize,
        piece_offset: usize,
        piece_len: usize,
        full_text: &Arc<str>,
        bounds: Bounds<Pixels>,
        layout: Option<TextLayout>,
    ) {
        if bounds.size.width <= px(0.0) || bounds.size.height <= px(0.0) {
            return;
        }
        let frame_id = self.frame_id.get();
        let mut map = self.entries.borrow_mut();
        map.insert(
            (row_id.to_string(), block_index, piece_offset),
            PaintedBlockEntry {
                row_id: row_id.to_string(),
                block_index,
                piece_offset,
                piece_len,
                full_text: full_text.clone(),
                bounds,
                layout,
                frame_id,
            },
        );
    }
}

#[derive(Clone)]
pub(crate) struct MessageSelectionHost {
    pub(crate) row_id: String,
    pub(crate) block_offset: usize,
    pub(crate) timeline: WeakEntity<TimelineView>,
    pub(crate) snapshot: SharedSelection,
    pub(crate) painted: PaintedBlocks,
}

impl MessageSelectionHost {
    pub(crate) fn range_for_block(&self, block_id: usize, text: &str) -> Option<Range<usize>> {
        let block_index = self.block_offset.saturating_add(block_id);
        self.snapshot
            .borrow()
            .range_for_block(&self.row_id, block_index, text)
    }

    pub(crate) fn record_piece(
        &self,
        block_id: usize,
        piece_offset: usize,
        piece_len: usize,
        full_text: &Arc<str>,
        bounds: Bounds<Pixels>,
        layout: TextLayout,
    ) {
        let block_index = self.block_offset.saturating_add(block_id);
        self.painted.record(
            &self.row_id,
            block_index,
            piece_offset,
            piece_len,
            full_text,
            bounds,
            Some(layout),
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn begin_press(
        &self,
        block_id: usize,
        byte_offset: usize,
        full_text: &str,
        click_count: usize,
        shift: bool,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let row_id = self.row_id.clone();
        let block_index = self.block_offset.saturating_add(block_id);
        let text = full_text.to_string();
        window.prevent_default();
        let _ = self.timeline.update(cx, |timeline, cx| {
            timeline.begin_text_selection(
                &row_id,
                block_index,
                byte_offset,
                &text,
                click_count,
                shift,
                position,
                window,
                cx,
            );
        });
    }
}

pub(crate) struct DragTextProps<'a> {
    pub(crate) row_id: &'a str,
    pub(crate) block_index: usize,
    pub(crate) text: Arc<str>,
    pub(crate) base_highlights: Vec<(Range<usize>, HighlightStyle)>,
    pub(crate) allow_press_start: bool,
}

pub(crate) fn render_plain_drag_text(
    row_id: &str,
    block_index: usize,
    text: Arc<str>,
    context: &RenderContext,
) -> AnyElement {
    render_drag_text(
        DragTextProps {
            row_id,
            block_index,
            text,
            base_highlights: Vec::new(),
            allow_press_start: false,
        },
        context,
    )
}

pub(crate) fn render_highlighted_drag_text(
    row_id: &str,
    block_index: usize,
    text: &str,
    highlights: &[(Range<usize>, HighlightStyle)],
    context: &RenderContext,
) -> AnyElement {
    render_drag_text(
        DragTextProps {
            row_id,
            block_index,
            text: Arc::from(text),
            base_highlights: highlights.to_vec(),
            allow_press_start: false,
        },
        context,
    )
}

pub(crate) fn render_drag_text(props: DragTextProps<'_>, context: &RenderContext) -> AnyElement {
    let selection = context.selection.borrow().range_for_block(
        props.row_id,
        props.block_index,
        props.text.as_ref(),
    );
    let highlights = merge_selection_highlights(
        props.text.len(),
        props.base_highlights,
        selection,
        context.theme.palette,
    );
    let styled =
        StyledText::new(SharedString::from(props.text.clone())).with_highlights(highlights);
    let layout = styled.layout().clone();
    let wrapper = attach_prepaint_record(
        div().w_full().child(styled),
        context.painted.clone(),
        props.row_id,
        props.block_index,
        props.text.clone(),
        layout.clone(),
    );
    if props.allow_press_start {
        attach_drag_press_start(
            wrapper,
            layout,
            props.row_id,
            props.block_index,
            props.text,
            context,
        )
        .into_any_element()
    } else {
        wrapper.into_any_element()
    }
}

fn attach_prepaint_record(
    wrapper: gpui::Div,
    painted: PaintedBlocks,
    row_id: &str,
    block_index: usize,
    prepaint_text: Arc<str>,
    prepaint_layout: TextLayout,
) -> gpui::Div {
    let row_id = row_id.to_string();
    wrapper.on_children_prepainted(move |bounds, window, _cx| {
        if let Some(child_bounds) = bounds.first().copied() {
            let visible = child_bounds.intersect(&window.content_mask().bounds);
            painted.record(
                &row_id,
                block_index,
                0,
                prepaint_text.len(),
                &prepaint_text,
                visible,
                Some(prepaint_layout.clone()),
            );
        }
    })
}

fn attach_drag_press_start(
    wrapper: gpui::Div,
    down_layout: TextLayout,
    row_id: &str,
    block_index: usize,
    down_text: Arc<str>,
    context: &RenderContext,
) -> gpui::Div {
    let weak = context.weak.clone();
    let down_row = row_id.to_string();
    wrapper.cursor_text().on_mouse_down(
        MouseButton::Left,
        move |event: &MouseDownEvent, window, cx| {
            let index = match down_layout.index_for_position(event.position) {
                Ok(index) | Err(index) => index,
            };
            window.prevent_default();
            let _ = weak.update(cx, |timeline, cx| {
                timeline.begin_text_selection(
                    &down_row,
                    block_index,
                    index,
                    &down_text,
                    event.click_count,
                    event.modifiers.shift,
                    event.position,
                    window,
                    cx,
                );
            });
        },
    )
}

pub(crate) fn merge_selection_highlights(
    text_len: usize,
    base: Vec<(Range<usize>, HighlightStyle)>,
    selection: Option<Range<usize>>,
    palette: Palette,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let Some(selection) = selection else {
        return base;
    };
    let mut filled = Vec::with_capacity(base.len().saturating_add(1));
    let mut cursor = 0usize;
    for (range, style) in base {
        if range.start > cursor {
            filled.push((cursor..range.start, HighlightStyle::default()));
        }
        cursor = cursor.max(range.end);
        filled.push((range, style));
    }
    if cursor < text_len {
        filled.push((cursor..text_len, HighlightStyle::default()));
    }
    let mut out = Vec::with_capacity(filled.len().saturating_add(2));
    for (range, style) in filled {
        push_styled_range(&mut out, range, style, Some(&selection), palette);
    }
    out
}

#[cfg(test)]
mod tests {
    use gpui::{Bounds, point, px, size};
    use std::sync::Arc;

    use super::PaintedBlocks;

    #[test]
    fn b62_a14_11_a14_07_painted_blocks_ignores_zero_area_rects() {
        let painted = PaintedBlocks::new();
        let text: Arc<str> = Arc::from("clipped text");
        let zero_cases = [
            Bounds::new(point(px(10.0), px(20.0)), size(px(0.0), px(16.0))),
            Bounds::new(point(px(10.0), px(20.0)), size(px(-4.0), px(16.0))),
            Bounds::new(point(px(10.0), px(20.0)), size(px(80.0), px(0.0))),
            Bounds::new(point(px(10.0), px(20.0)), size(px(80.0), px(-2.0))),
        ];
        for (idx, rect) in zero_cases.into_iter().enumerate() {
            painted.record("r1", idx, 0, text.len(), &text, rect, None);
        }
        assert!(
            painted.entries.borrow().is_empty(),
            "zero-area clipped rects must record nothing"
        );
        let visible = Bounds::new(point(px(10.0), px(20.0)), size(px(80.0), px(16.0)));
        painted.record("r1", 0, 0, text.len(), &text, visible, None);
        assert_eq!(painted.entries.borrow().len(), 1);
    }
}
