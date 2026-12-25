//! Cross-block mouse drag, edge auto-scroll, copy shortcut and repaint sync for TimelineView.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClipboardItem, Context, DispatchPhase, IntoElement, KeyDownEvent, MouseButton,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Styled, Subscription, Task, Window, canvas, px,
};

use super::TimelineView;
use super::timeline_drag_text::{
    MessageSelectionHost, PaintedBlockEntry, PaintedBlocks, SelectionSnapshot, SharedSelection,
};
use crate::timeline_go_to_start::GoToStartCancelReason;
use crate::timeline_rows::TimelineRow;
use crate::timeline_selection::{
    BlockHit, EDGE_SCROLL_INTERVAL, HitBlockSide, PaintedBlockRect, edge_scroll_delta,
    hit_test_blocks,
};
use crate::timeline_view_parts::{distance_from_end, distance_from_top, row_id};

const EDGE_STOP_EPSILON: f32 = 0.5;

pub(crate) struct SelectionHostState {
    pub(crate) snapshot: SharedSelection,
    pub(crate) painted: PaintedBlocks,
    pub(crate) dragging: Rc<Cell<bool>>,
    pub(crate) drag_pointer: Option<Point<Pixels>>,
    pub(crate) pending_drag_extend: bool,
    pub(crate) edge_scroll_task: Option<Task<()>>,
    pub(crate) edge_scroll_generation: u64,
    pub(crate) activation: Option<Subscription>,
    pub(crate) render_count: usize,
}

impl SelectionHostState {
    pub(crate) fn new() -> Self {
        Self {
            snapshot: Rc::new(RefCell::new(SelectionSnapshot::default())),
            painted: PaintedBlocks::new(),
            dragging: Rc::new(Cell::new(false)),
            drag_pointer: None,
            pending_drag_extend: false,
            edge_scroll_task: None,
            edge_scroll_generation: 0,
            activation: None,
            render_count: 0,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.painted.clear();
        self.dragging.set(false);
        self.drag_pointer = None;
        self.pending_drag_extend = false;
        self.stop_edge_scroll();
        *self.snapshot.borrow_mut() = SelectionSnapshot::default();
    }

    pub(crate) fn stop_edge_scroll(&mut self) {
        self.edge_scroll_task = None;
        self.edge_scroll_generation = self.edge_scroll_generation.wrapping_add(1);
    }
}

impl TimelineView {
    pub(super) fn make_message_selection_host(
        &self,
        row_id: &str,
        block_offset: usize,
        cx: &Context<Self>,
    ) -> MessageSelectionHost {
        MessageSelectionHost {
            row_id: row_id.to_string(),
            block_offset,
            timeline: cx.weak_entity(),
            snapshot: self.selection.snapshot.clone(),
            painted: self.selection.painted.clone(),
        }
    }

    pub(super) fn ensure_selection_activation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selection.activation.is_none() {
            self.selection.activation =
                Some(cx.observe_window_activation(window, |view, window, cx| {
                    if !window.is_window_active() {
                        view.finish_text_selection(cx);
                    }
                }));
        }
    }

    pub(super) fn sync_selection_snapshot_full(&mut self, cx: &mut Context<Self>) {
        let had_selection = self.selection.snapshot.borrow().selection.has_selection();
        let mut snap = self.selection.snapshot.borrow_mut();
        snap.selection = self.model.selection().clone();
        snap.row_positions = Rc::clone(&self.row_positions);
        drop(snap);
        self.sync_drag_flags();
        self.selection.painted.retain_rows(&self.row_positions);
        if had_selection && !self.model.has_selection() {
            self.notify_visible_selection_blocks(cx);
        }
    }

    pub(super) fn sync_selection_snapshot_after_model_change(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let (old_anchor, old_head, old_dragging) = {
            let snap = self.selection.snapshot.borrow();
            (
                snap.selection.anchor().cloned(),
                snap.selection.head().cloned(),
                snap.selection.is_dragging(),
            )
        };
        let changed = old_anchor.as_ref() != self.model.selection().anchor()
            || old_head.as_ref() != self.model.selection().head()
            || old_dragging != self.model.is_selecting();
        self.selection.snapshot.borrow_mut().selection = self.model.selection().clone();
        self.sync_drag_flags();
        if changed {
            self.notify_visible_selection_blocks(cx);
        }
        changed
    }

    fn sync_drag_flags(&mut self) {
        let selecting = self.model.is_selecting();
        self.selection.dragging.set(selecting);
        if !selecting {
            self.selection.drag_pointer = None;
            self.selection.pending_drag_extend = false;
            self.selection.stop_edge_scroll();
        }
    }

    fn sync_selection_snapshot_only(&mut self) {
        self.selection.snapshot.borrow_mut().selection = self.model.selection().clone();
        self.selection.dragging.set(self.model.is_selecting());
    }

    pub(super) fn selection_mouse_overlay(&self, cx: &Context<Self>) -> AnyElement {
        let drag_weak = cx.weak_entity();
        let drag_flag = Rc::clone(&self.selection.dragging);
        let up_weak = cx.weak_entity();
        let up_flag = Rc::clone(&self.selection.dragging);
        canvas(
            |_, _, _| {},
            move |_bounds, _, window, _cx| {
                let move_weak = drag_weak.clone();
                let move_flag = Rc::clone(&drag_flag);
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _window, cx| {
                    if phase != DispatchPhase::Bubble || !move_flag.get() {
                        return;
                    }
                    if event.pressed_button != Some(MouseButton::Left) {
                        let _ = move_weak.update(cx, |view, cx| view.finish_text_selection(cx));
                        return;
                    }
                    let pos = event.position;
                    let _ = move_weak.update(cx, |view, cx| view.on_drag_move(pos, cx));
                });
                let release_weak = up_weak.clone();
                let release_flag = Rc::clone(&up_flag);
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _window, cx| {
                    if phase == DispatchPhase::Capture
                        && event.button == MouseButton::Left
                        && release_flag.get()
                    {
                        let _ = release_weak.update(cx, |view, cx| view.finish_text_selection(cx));
                    }
                });
            },
        )
        .absolute()
        .size_0()
        .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn begin_text_selection(
        &mut self,
        row_id: &str,
        block_index: usize,
        byte_offset: usize,
        block_text: &str,
        click_count: usize,
        shift: bool,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.container_focus, cx);
        let old_span = self.model.selection_row_span();
        self.selection.drag_pointer = Some(position);
        self.selection.pending_drag_extend = false;
        self.selection.stop_edge_scroll();
        let changed = self.model.begin_selection(
            row_id,
            block_index,
            byte_offset,
            block_text,
            click_count,
            shift,
        );
        self.sync_selection_snapshot_only();
        if changed {
            self.notify_selection_span(old_span, self.model.selection_row_span(), cx);
        }
    }

    pub(crate) fn clear_text_selection(&mut self, cx: &mut Context<Self>) {
        let old_span = self.model.selection_row_span();
        self.selection.drag_pointer = None;
        self.selection.pending_drag_extend = false;
        self.selection.stop_edge_scroll();
        let changed = self.model.clear_selection();
        self.sync_selection_snapshot_only();
        if changed {
            self.notify_selection_span(old_span, None, cx);
        }
    }

    pub(crate) fn finish_text_selection(&mut self, _cx: &mut Context<Self>) {
        self.selection.drag_pointer = None;
        self.selection.pending_drag_extend = false;
        self.selection.stop_edge_scroll();
        let _ = self.model.finish_selection();
        self.sync_selection_snapshot_only();
    }

    pub(crate) fn on_drag_move(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.model.is_selecting() {
            return;
        }
        self.selection.drag_pointer = Some(position);
        let _ = self.extend_selection_to_point(position, cx);
        let viewport = self.list.viewport_bounds();
        let delta = edge_scroll_delta(
            position.y.as_f32(),
            viewport.top().as_f32(),
            viewport.bottom().as_f32(),
        );
        if delta != 0.0 {
            self.ensure_edge_scroll_task(cx);
        } else {
            self.selection.stop_edge_scroll();
        }
    }

    pub(super) fn settle_pending_drag_extend(&mut self, cx: &mut Context<Self>) {
        if !self.selection.pending_drag_extend || !self.model.is_selecting() {
            self.selection.pending_drag_extend = false;
            return;
        }
        self.selection.pending_drag_extend = false;
        if let Some(position) = self.selection.drag_pointer {
            let _ = self.extend_selection_to_point(position, cx);
        }
    }

    pub(crate) fn on_selection_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if crate::notice_copy::is_primary_copy_key(event) && self.copy_active_selection(cx) {
            cx.stop_propagation();
        }
    }

    pub(crate) fn copy_active_selection(&self, cx: &mut Context<Self>) -> bool {
        let Some(text) = self.selected_text_for_copy(cx) else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }

    pub(crate) fn selected_text_for_copy(&self, cx: &App) -> Option<String> {
        self.model.selected_text_with_blocks(|row| match row {
            TimelineRow::User(msg) | TimelineRow::Assistant(msg) if !msg.empty_response => {
                let state = self.text_sources.get(&msg.item_id)?;
                state.source.read_with(cx, |view, _| {
                    let model = view.model();
                    if model.applied_generation() == model.generation() && model.generation() > 0 {
                        Some(
                            model
                                .prepared()
                                .leaves()
                                .map(|(id, leaf)| (id, leaf.text.to_string()))
                                .collect(),
                        )
                    } else {
                        None
                    }
                })
            }
            _ => None,
        })
    }

    fn extend_selection_to_point(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((row_id, block_index, byte_offset, full_text)) = self.hit_painted_block(position)
        else {
            return false;
        };
        let old_span = self.model.selection_row_span();
        let changed = self
            .model
            .extend_selection(&row_id, block_index, byte_offset, &full_text);
        if changed {
            self.sync_selection_snapshot_only();
            self.notify_selection_span(old_span, self.model.selection_row_span(), cx);
        }
        changed
    }

    fn hit_painted_block(&self, position: Point<Pixels>) -> Option<(String, usize, usize, String)> {
        let map = self.selection.painted.entries.borrow();
        let latest_frame = map.values().map(|entry| entry.frame_id).max()?;
        let rects: Vec<PaintedBlockRect> = map
            .values()
            .filter(|entry| entry.frame_id == latest_frame)
            .filter_map(|entry| {
                let row_order = self.row_positions.get(&entry.row_id).copied()?;
                Some(PaintedBlockRect {
                    row_id: entry.row_id.clone(),
                    row_order,
                    block_index: entry.block_index,
                    piece_offset: entry.piece_offset,
                    top: entry.bounds.top().as_f32(),
                    bottom: entry.bounds.bottom().as_f32(),
                    left: entry.bounds.left().as_f32(),
                    right: entry.bounds.right().as_f32(),
                })
            })
            .collect();
        let hit = hit_test_blocks(&rects, position.x.as_f32(), position.y.as_f32())?;
        let key = (hit.row_id.clone(), hit.block_index, hit.piece_offset);
        let entry = map.get(&key)?;
        let byte_offset = resolve_hit_byte_offset(entry, &hit, position);
        Some((
            entry.row_id.clone(),
            entry.block_index,
            byte_offset,
            entry.full_text.to_string(),
        ))
    }

    fn ensure_edge_scroll_task(&mut self, cx: &mut Context<Self>) {
        if self.selection.edge_scroll_task.is_some() {
            return;
        }
        self.selection.edge_scroll_generation =
            self.selection.edge_scroll_generation.wrapping_add(1);
        let generation = self.selection.edge_scroll_generation;
        self.selection.edge_scroll_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(EDGE_SCROLL_INTERVAL).await;
                let keep = this.update(cx, |view, cx| view.step_edge_scroll(generation, cx));
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        }));
    }

    fn step_edge_scroll(&mut self, generation: u64, cx: &mut Context<Self>) -> bool {
        if self.selection.edge_scroll_generation != generation || !self.model.is_selecting() {
            return false;
        }
        let Some(position) = self.selection.drag_pointer else {
            self.selection.stop_edge_scroll();
            return false;
        };
        let viewport = self.list.viewport_bounds();
        let delta = edge_scroll_delta(
            position.y.as_f32(),
            viewport.top().as_f32(),
            viewport.bottom().as_f32(),
        );
        if delta == 0.0 {
            self.selection.stop_edge_scroll();
            return false;
        }
        if delta < 0.0 {
            self.step_edge_scroll_up(delta, position, cx)
        } else {
            self.step_edge_scroll_down(delta, position, cx)
        }
    }

    pub(super) fn resume_edge_scroll_if_outside(&mut self, cx: &mut Context<Self>) {
        if !self.model.is_selecting() {
            return;
        }
        let Some(position) = self.selection.drag_pointer else {
            return;
        };
        let viewport = self.list.viewport_bounds();
        let delta = edge_scroll_delta(
            position.y.as_f32(),
            viewport.top().as_f32(),
            viewport.bottom().as_f32(),
        );
        if delta < 0.0 {
            self.ensure_edge_scroll_task(cx);
        }
    }

    fn step_edge_scroll_up(
        &mut self,
        delta: f32,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let count = self.list_item_count();
        let top = self.list.logical_scroll_top();
        let at_top = distance_from_top(&self.list, count) <= EDGE_STOP_EPSILON
            && top.item_ix == 0
            && top.offset_in_item.as_f32() <= EDGE_STOP_EPSILON;
        self.cancel_go_to_start(GoToStartCancelReason::Wheel);
        self.clear_pending_person_scroll();
        self.bar_target.clear_pending_correction();
        self.clear_held_place();
        self.model.person_scrolled(f32::INFINITY);
        if at_top {
            self.maybe_auto_load_older_current(cx);
            self.extend_to_timeline_start(cx);
            self.selection.stop_edge_scroll();
            return false;
        }
        self.list.scroll_by(px(delta));
        self.maybe_auto_load_older_current(cx);
        let _ = self.extend_selection_to_point(position, cx);
        self.selection.pending_drag_extend = true;
        self.notify_scroll_bar(cx);
        cx.notify();
        true
    }

    fn step_edge_scroll_down(
        &mut self,
        delta: f32,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let count = self.list_item_count();
        let before = distance_from_end(&self.list, count);
        self.cancel_go_to_start(GoToStartCancelReason::Wheel);
        self.clear_pending_person_scroll();
        self.bar_target.clear_pending_correction();
        self.clear_held_place();
        self.list.scroll_by(px(delta));
        let after = distance_from_end(&self.list, count);
        self.model.person_scrolled(after);
        let _ = self.extend_selection_to_point(position, cx);
        self.selection.pending_drag_extend = true;
        self.notify_scroll_bar(cx);
        cx.notify();
        if before <= EDGE_STOP_EPSILON && after <= EDGE_STOP_EPSILON {
            self.extend_to_timeline_end(cx);
            self.selection.stop_edge_scroll();
            return false;
        }
        true
    }

    fn extend_to_timeline_start(&mut self, cx: &mut Context<Self>) {
        let target = self.model.rows().iter().find_map(|row| {
            let blocks = self.model.row_selectable_blocks(row);
            let (block_index, text) = blocks.into_iter().next()?;
            Some((row_id(row), block_index, text))
        });
        let Some((id, block_index, text)) = target else {
            return;
        };
        let old_span = self.model.selection_row_span();
        if self.model.extend_selection(&id, block_index, 0, &text) {
            self.sync_selection_snapshot_only();
            self.notify_selection_span(old_span, self.model.selection_row_span(), cx);
        }
    }

    fn extend_to_timeline_end(&mut self, cx: &mut Context<Self>) {
        let target = self.model.rows().iter().rev().find_map(|row| {
            let blocks = self.model.row_selectable_blocks(row);
            let (block_index, text) = blocks.into_iter().last()?;
            Some((row_id(row), block_index, text))
        });
        let Some((id, block_index, text)) = target else {
            return;
        };
        let old_span = self.model.selection_row_span();
        if self
            .model
            .extend_selection(&id, block_index, text.len(), &text)
        {
            self.sync_selection_snapshot_only();
            self.notify_selection_span(old_span, self.model.selection_row_span(), cx);
        }
    }

    fn notify_selection_span(
        &self,
        old_span: Option<(usize, usize)>,
        new_span: Option<(usize, usize)>,
        cx: &mut Context<Self>,
    ) {
        let combined = match (old_span, new_span) {
            (Some((a0, a1)), Some((b0, b1))) => Some((a0.min(b0), a1.max(b1))),
            (Some(span), None) | (None, Some(span)) => Some(span),
            (None, None) => None,
        };
        if let Some((start, end)) = combined {
            let rows = self.rows.borrow();
            for row_idx in self.visible_row_indices() {
                if row_idx >= start && row_idx <= end {
                    self.notify_row_selection_blocks(row_idx, &rows, cx);
                }
            }
        }
        cx.notify();
    }

    fn notify_visible_selection_blocks(&self, cx: &mut Context<Self>) {
        let rows = self.rows.borrow();
        for row_idx in self.visible_row_indices() {
            self.notify_row_selection_blocks(row_idx, &rows, cx);
        }
        cx.notify();
    }

    fn notify_row_selection_blocks(
        &self,
        row_idx: usize,
        rows: &[TimelineRow],
        cx: &mut Context<Self>,
    ) {
        let Some(row) = rows.get(row_idx) else {
            return;
        };
        let id = row.item_id();
        if let Some(source) = self.text_sources.get(id) {
            for block in &source.blocks {
                block.update(cx, |_, cx| cx.notify());
            }
        }
        if let Some(reasoning) = self.tool_views.reasoning.get(id) {
            reasoning.entity.update(cx, |_, cx| cx.notify());
        }
    }

    pub(super) fn visible_row_indices(&self) -> Vec<usize> {
        let count = self.list_item_count();
        let entries = self.entries.borrow();
        if count == 0 || entries.is_empty() {
            return Vec::new();
        }
        let header = self.header_offset();
        let top_ix = self.list.logical_scroll_top().item_ix;
        let mut row_indices = Vec::new();
        let mut push_entry = |list_ix: usize| {
            let entry_ix = list_ix.checked_sub(header)?;
            let row_ix = entries.get(entry_ix)?.row_index;
            if row_indices.last() != Some(&row_ix) {
                row_indices.push(row_ix);
            }
            Some(())
        };
        if top_ix >= count {
            let mut ix = count;
            while ix > 0 && self.list.bounds_for_item(ix - 1).is_some() {
                ix -= 1;
                let _ = push_entry(ix);
            }
            row_indices.reverse();
            return row_indices;
        }
        let mut ix = top_ix;
        while ix > 0 && self.list.bounds_for_item(ix - 1).is_some() {
            ix -= 1;
        }
        while ix < count && self.list.bounds_for_item(ix).is_some() {
            let _ = push_entry(ix);
            ix = ix.saturating_add(1);
        }
        row_indices
    }
}

fn resolve_hit_byte_offset(
    entry: &PaintedBlockEntry,
    hit: &BlockHit,
    position: Point<Pixels>,
) -> usize {
    match hit.side {
        HitBlockSide::Before => entry.piece_offset,
        HitBlockSide::After => entry.piece_offset.saturating_add(entry.piece_len),
        HitBlockSide::Inside => match entry.layout.as_ref() {
            Some(layout) => {
                let local = match layout.index_for_position(position) {
                    Ok(index) | Err(index) => index,
                };
                entry
                    .piece_offset
                    .saturating_add(local.min(entry.piece_len))
            }
            None => {
                if position.x < entry.bounds.center().x {
                    entry.piece_offset
                } else {
                    entry.piece_offset.saturating_add(entry.piece_len)
                }
            }
        },
    }
}
