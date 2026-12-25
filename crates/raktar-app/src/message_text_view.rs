//! GPUI view for parsed message text, code blocks and selection.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, BackgroundExecutor, ClipboardItem, Context, Div, Entity, FocusHandle,
    FontStyle, FontWeight, HighlightStyle, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Render, Role, ScrollHandle, SharedString, Stateful,
    StrikethroughStyle, StyledText, Window, div, px, rgb,
};

use crate::a11y_label::as_accessible_label;
use crate::control_look::{
    apply_selectable_text_cursor, control_focus_handle, window_focus_origin,
};
use crate::control_look_rule::FocusOrigin;
use crate::message_text_code_block::render_code_block;
use crate::message_text_model::{COPY_CONFIRMATION_DURATION, MessageTextModel, ParseRequest};
use crate::message_text_parser::{Block, ListBlock, parse_message_text};
use crate::message_text_prepared::{PreparedLeaf, PreparedText, RunStyle, prepare_text};
use crate::message_text_table::{CachedTableWidths, render_table};
use crate::theme::{self, Palette};

type ElapsedClock = Box<dyn Fn(&BackgroundExecutor) -> Duration>;

pub(crate) struct BlockControls {
    pub(crate) wrap: FocusHandle,
    pub(crate) copy: FocusHandle,
    pub(crate) scroll: ScrollHandle,
}

pub struct MessageTextView {
    model: MessageTextModel,
    focus_handle: FocusHandle,
    controls: BTreeMap<usize, BlockControls>,
    table_scrolls: BTreeMap<usize, ScrollHandle>,
    table_columns: BTreeMap<usize, CachedTableWidths>,
    clock: ElapsedClock,
    parse_timer_pending: bool,
    renders: u64,
    handle_walks: u64,
}

impl MessageTextView {
    pub fn new(
        text: impl Into<String>,
        preserve_line_breaks: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let start = cx.background_executor().now();
        let clock: ElapsedClock = Box::new(move |executor| executor.now().duration_since(start));
        let mut model = MessageTextModel::new(preserve_line_breaks);
        let request = model.set_text(text, Duration::ZERO);
        let mut view = Self {
            model,
            focus_handle: cx.focus_handle(),
            controls: BTreeMap::new(),
            table_scrolls: BTreeMap::new(),
            table_columns: BTreeMap::new(),
            clock,
            parse_timer_pending: false,
            renders: 0,
            handle_walks: 0,
        };
        view.handle_parse_request(request, cx);
        view
    }

    pub fn model(&self) -> &MessageTextModel {
        &self.model
    }

    pub fn top_level_block_count(&self) -> usize {
        self.model.blocks().len()
    }

    #[cfg(test)]
    pub(crate) fn render_count(&self) -> u64 {
        self.renders
    }

    #[cfg(test)]
    pub(crate) fn handle_walk_count(&self) -> u64 {
        self.handle_walks
    }

    #[cfg(test)]
    pub(crate) fn code_scroll_metrics(&self, block_id: usize) -> Option<(f32, f32)> {
        let handle = &self.controls.get(&block_id)?.scroll;
        Some((-handle.offset().x.as_f32(), handle.max_offset().x.as_f32()))
    }

    #[cfg(test)]
    pub(crate) fn table_scroll_metrics(&self, block_id: usize) -> Option<(f32, f32)> {
        let handle = self.table_scrolls.get(&block_id)?;
        Some((-handle.offset().x.as_f32(), handle.max_offset().x.as_f32()))
    }

    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        let now = self.now(cx);
        let request = self.model.set_text(text, now);
        self.handle_parse_request(request, cx);
    }

    fn now(&self, cx: &App) -> Duration {
        (self.clock)(cx.background_executor())
    }

    fn handle_parse_request(&mut self, request: ParseRequest, cx: &mut Context<Self>) {
        match request {
            ParseRequest::None => {}
            ParseRequest::Start {
                generation,
                text,
                preserve_line_breaks,
            } => self.spawn_parse(generation, text, preserve_line_breaks, cx),
            ParseRequest::Wait(delay) => self.schedule_parse_timer(delay, cx),
        }
    }

    fn spawn_parse(
        &mut self,
        generation: u64,
        text: String,
        preserve_line_breaks: bool,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let (parsed, prepared) = cx
                .background_spawn(async move {
                    let parsed = parse_message_text(&text, preserve_line_breaks);
                    let prepared = prepare_text(&parsed);
                    (parsed, prepared)
                })
                .await;
            let updated = this.update(cx, |view, cx| {
                let applied = view.model.apply_parse(generation, parsed, prepared);
                if applied {
                    view.sync_handles(cx);
                    cx.notify();
                }
                let now = view.now(cx);
                let request = view.model.request_parse(now);
                view.handle_parse_request(request, cx);
            });
            if updated.is_err() {
                // The view is gone, so the parse result is dropped.
            }
        })
        .detach();
    }

    fn schedule_parse_timer(&mut self, delay: Duration, cx: &mut Context<Self>) {
        if self.parse_timer_pending {
            return;
        }
        self.parse_timer_pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let updated = this.update(cx, |view, cx| {
                view.parse_timer_pending = false;
                let now = view.now(cx);
                let request = view.model.request_parse(now);
                view.handle_parse_request(request, cx);
            });
            if updated.is_err() {
                // The view is gone, so the timer stops.
            }
        })
        .detach();
    }

    fn sync_handles(&mut self, cx: &mut Context<Self>) {
        self.handle_walks = self.handle_walks.saturating_add(1);
        let mut code_ids = Vec::new();
        let mut table_ids = Vec::new();
        let mut next = 0usize;
        collect_special_ids(
            self.model.blocks(),
            &mut next,
            &mut code_ids,
            &mut table_ids,
        );
        self.controls.retain(|id, _| code_ids.contains(id));
        for id in code_ids {
            self.controls.entry(id).or_insert_with(|| BlockControls {
                wrap: control_focus_handle(cx),
                copy: control_focus_handle(cx),
                scroll: ScrollHandle::new(),
            });
        }
        self.table_scrolls.retain(|id, _| table_ids.contains(id));
        for &id in &table_ids {
            self.table_scrolls.entry(id).or_default();
        }
        self.table_columns.retain(|id, _| table_ids.contains(id));
    }

    pub(crate) fn toggle_wrap(&mut self, block: usize, cx: &mut Context<Self>) {
        let _ = self.model.toggle_wrap(block);
        cx.notify();
    }

    pub(crate) fn copy_code(&mut self, block: usize, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        let now = self.now(cx);
        self.model.report_copied(block, now);
        self.schedule_copy_expiry(cx);
        cx.notify();
    }

    fn schedule_copy_expiry(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(COPY_CONFIRMATION_DURATION)
                .await;
            let updated = this.update(cx, |view, cx| {
                let now = view.now(cx);
                if view.model.expire_copy_feedback(now) {
                    cx.notify();
                }
            });
            if updated.is_err() {
                // The view is gone, so the timer stops.
            }
        })
        .detach();
    }

    pub(crate) fn on_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if event.keystroke.key.eq_ignore_ascii_case("c")
            && event.keystroke.modifiers.secondary(cx)
            && let Some(text) = self.model.selected_text().map(str::to_string)
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            cx.stop_propagation();
        }
    }

    pub(crate) fn has_selection(&self) -> bool {
        self.model.selection().is_some()
    }

    pub(crate) fn has_focused_control(&self, window: &Window) -> bool {
        self.controls
            .values()
            .any(|controls| controls.wrap.is_focused(window) || controls.copy.is_focused(window))
    }

    pub(crate) fn has_interactive_controls(&self) -> bool {
        !self.controls.is_empty()
    }

    fn on_pointer_move(&mut self, event: &MouseMoveEvent) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.model.finish_selection();
        }
    }

    fn on_pointer_up(&mut self) {
        self.model.finish_selection();
    }

    pub(crate) fn render_block_at(
        &mut self,
        block_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (FocusHandle, AnyElement) {
        let palette = theme::palette_for(cx);
        let focus_origin = window_focus_origin(window, cx);
        let now = self.now(cx);
        let blocks = self.model.blocks();
        let Some(block) = blocks.get(block_index) else {
            return (self.focus_handle.clone(), div().into_any_element());
        };
        let mut state = RenderState {
            model: &self.model,
            prepared: self.model.prepared(),
            controls: &self.controls,
            tables: &self.table_scrolls,
            table_columns: &mut self.table_columns,
            palette,
            focus_origin,
            now,
        };
        let mut next_id = top_level_start_id(blocks, block_index);
        let element = render_block(block, &mut next_id, &mut state, cx, window);
        (self.focus_handle.clone(), element)
    }

    fn view_element(
        &self,
        children: Vec<AnyElement>,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id("message-text-view")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                this.on_key_down(event, cx);
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, _cx| {
                this.on_pointer_move(event);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _window, _cx| {
                    this.on_pointer_up();
                }),
            )
            .flex()
            .flex_col()
            .w_full()
            .gap(px(theme::MESSAGE_BLOCK_GAP))
            .text_size(px(theme::TEXT_SIZE_BODY))
            .text_color(rgb(palette.foreground))
            .children(children)
    }
}

pub struct MessageTextBlockView {
    source: Entity<MessageTextView>,
    block_index: usize,
}

impl MessageTextBlockView {
    pub fn new(
        source: Entity<MessageTextView>,
        block_index: usize,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&source, |_view, _source, cx| cx.notify())
            .detach();
        Self {
            source,
            block_index,
        }
    }

    pub fn block_index(&self) -> usize {
        self.block_index
    }

    pub(crate) fn has_focused_control(&self, window: &Window, cx: &App) -> bool {
        self.source.read(cx).has_focused_control(window)
    }
}

impl Render for MessageTextBlockView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let index = self.block_index;
        let (focus, child) = self
            .source
            .update(cx, |source, cx| source.render_block_at(index, window, cx));
        let key_source = self.source.clone();
        let move_source = self.source.clone();
        let up_source = self.source.clone();
        div()
            .id(("message-text-block-view", index))
            .track_focus(&focus)
            .on_key_down(move |event, _window, cx| {
                key_source.update(cx, |view, cx| view.on_key_down(event, cx));
            })
            .on_mouse_move(move |event, _window, cx| {
                move_source.update(cx, |view, _cx| view.on_pointer_move(event));
            })
            .on_mouse_up(MouseButton::Left, move |_, _window, cx| {
                up_source.update(cx, |view, _cx| view.on_pointer_up());
            })
            .flex()
            .flex_col()
            .w_full()
            .text_size(px(theme::TEXT_SIZE_BODY))
            .text_color(rgb(theme::palette_for(cx).foreground))
            .child(child)
            .into_any_element()
    }
}

impl Render for MessageTextView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders = self.renders.saturating_add(1);
        let palette = theme::palette_for(cx);
        let focus_origin = window_focus_origin(window, cx);
        let now = self.now(cx);
        let mut state = RenderState {
            model: &self.model,
            prepared: self.model.prepared(),
            controls: &self.controls,
            tables: &self.table_scrolls,
            table_columns: &mut self.table_columns,
            palette,
            focus_origin,
            now,
        };
        let mut children = Vec::new();
        let mut next_id = 0usize;
        render_blocks(
            self.model.blocks(),
            &mut next_id,
            &mut state,
            cx,
            window,
            &mut children,
        );
        self.view_element(children, palette, cx)
    }
}

pub(crate) struct RenderState<'a> {
    pub(crate) model: &'a MessageTextModel,
    pub(crate) prepared: &'a PreparedText,
    pub(crate) controls: &'a BTreeMap<usize, BlockControls>,
    pub(crate) tables: &'a BTreeMap<usize, ScrollHandle>,
    pub(crate) table_columns: &'a mut BTreeMap<usize, CachedTableWidths>,
    pub(crate) palette: Palette,
    pub(crate) focus_origin: FocusOrigin,
    pub(crate) now: Duration,
}

pub(crate) fn take_id(next: &mut usize) -> usize {
    let id = *next;
    *next = (*next).saturating_add(1);
    id
}

fn top_level_start_id(blocks: &[Block], index: usize) -> usize {
    let mut next = 0usize;
    let mut code = Vec::new();
    let mut tables = Vec::new();
    let Some(prefix) = blocks.get(..index) else {
        return 0;
    };
    collect_special_ids(prefix, &mut next, &mut code, &mut tables);
    next
}

fn collect_special_ids(
    blocks: &[Block],
    next: &mut usize,
    code: &mut Vec<usize>,
    tables: &mut Vec<usize>,
) {
    for block in blocks {
        let id = take_id(next);
        match block {
            Block::CodeBlock(_) => code.push(id),
            Block::Quote(inner) => collect_special_ids(inner, next, code, tables),
            Block::List(list) => {
                for item in &list.items {
                    collect_special_ids(&item.blocks, next, code, tables);
                }
            }
            Block::Table(table) => {
                tables.push(id);
                let rows: usize = table.rows.iter().map(Vec::len).sum();
                *next = (*next).saturating_add(table.headers.len() + rows);
            }
            _ => {}
        }
    }
}

fn render_blocks(
    blocks: &[Block],
    next_id: &mut usize,
    state: &mut RenderState,
    cx: &mut Context<MessageTextView>,
    window: &mut Window,
    out: &mut Vec<AnyElement>,
) {
    for block in blocks {
        out.push(render_block(block, next_id, state, cx, window));
    }
}

fn render_block(
    block: &Block,
    next_id: &mut usize,
    state: &mut RenderState,
    cx: &mut Context<MessageTextView>,
    window: &mut Window,
) -> AnyElement {
    let block_id = take_id(next_id);
    match block {
        Block::Paragraph(_spans) => div()
            .id(("message-text-paragraph", block_id))
            .role(Role::Paragraph)
            .child(render_selectable_inline(block_id, state, cx))
            .into_any_element(),
        Block::Heading { level, .. } => div()
            .id(("message-text-heading", block_id))
            .role(Role::Heading)
            .aria_level(usize::from((*level).clamp(1, 6)))
            .text_size(px(theme::TEXT_SIZE_HEADING))
            .child(render_selectable_inline(block_id, state, cx))
            .into_any_element(),
        Block::CodeBlock(code) => render_code_block(code, block_id, state, cx),
        Block::Quote(inner) => {
            let mut children = Vec::new();
            render_blocks(inner, next_id, state, cx, window, &mut children);
            div()
                .id(("message-text-quote", block_id))
                .role(Role::Blockquote)
                .flex()
                .flex_col()
                .gap(px(theme::MESSAGE_BLOCK_GAP))
                .p(px(theme::CONTROL_PADDING_X))
                .border_1()
                .border_color(rgb(state.palette.border))
                .children(children)
                .into_any_element()
        }
        Block::List(list) => render_list(list, block_id, state, cx, next_id, window),
        Block::Table(table) => render_table(table, block_id, state, cx, next_id, window),
        Block::Rule => div()
            .id(("message-text-rule", block_id))
            .w_full()
            .h(px(theme::RULE_THICKNESS))
            .bg(rgb(state.palette.border))
            .into_any_element(),
    }
}

fn render_list(
    list: &ListBlock,
    block_id: usize,
    state: &mut RenderState,
    cx: &mut Context<MessageTextView>,
    next_id: &mut usize,
    window: &mut Window,
) -> AnyElement {
    let mut number = list.start.unwrap_or(1);
    let mut items = Vec::with_capacity(list.items.len());
    for (index, item) in list.items.iter().enumerate() {
        let marker = if list.ordered {
            format!("{number}.")
        } else {
            "-".to_string()
        };
        number = number.saturating_add(1);
        let mut content = Vec::new();
        render_blocks(&item.blocks, next_id, state, cx, window, &mut content);
        items.push(
            div()
                .id(format!("message-text-list-item-{block_id}-{index}"))
                .role(Role::ListItem)
                .flex()
                .flex_row()
                .gap(px(theme::LIST_MARKER_GAP))
                .child(marker)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap(px(theme::MESSAGE_BLOCK_GAP))
                        .children(content),
                )
                .into_any_element(),
        );
    }
    div()
        .id(("message-text-list", block_id))
        .role(Role::List)
        .flex()
        .flex_col()
        .gap(px(theme::MESSAGE_BLOCK_GAP))
        .children(items)
        .into_any_element()
}

pub(crate) fn render_selectable_inline(
    block_id: usize,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let Some(leaf) = state.prepared.leaf(block_id) else {
        return div().into_any_element();
    };
    let highlights = leaf_highlights(leaf, state.model.selection_range(block_id), state.palette);
    let styled = StyledText::new(SharedString::from(leaf.text.clone())).with_highlights(highlights);
    selectable_text(styled, leaf.text.clone(), block_id, cx).into_any_element()
}

pub(crate) fn selectable_text(
    styled: StyledText,
    full_text: Arc<str>,
    block_id: usize,
    cx: &mut Context<MessageTextView>,
) -> Stateful<Div> {
    let down_layout = styled.layout().clone();
    let move_layout = styled.layout().clone();
    let down_text = full_text.clone();
    let move_text = full_text.clone();
    let label = SharedString::from(full_text);
    let mut element = div()
        .id(("message-text-selectable", block_id))
        .debug_selector(move || format!("message-text-selectable-{block_id}"));
    if !label.is_empty() {
        element = as_accessible_label(element, label);
    }
    let element = element
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                window.focus(&this.focus_handle, cx);
                let index = match down_layout.index_for_position(event.position) {
                    Ok(index) | Err(index) => index,
                };
                let had_selection = this.model.selection().is_some();
                this.model.begin_selection(block_id, index, &down_text);
                if had_selection {
                    cx.notify();
                }
            }),
        )
        .on_mouse_move(
            cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                if event.pressed_button != Some(MouseButton::Left) || !this.model.is_selecting() {
                    return;
                }
                let index = match move_layout.index_for_position(event.position) {
                    Ok(index) | Err(index) => index,
                };
                if this.model.extend_selection(block_id, index, &move_text) {
                    cx.notify();
                }
            }),
        )
        .child(styled);
    apply_selectable_text_cursor(element)
}

pub(crate) fn leaf_highlights(
    leaf: &PreparedLeaf,
    selection: Option<Range<usize>>,
    palette: Palette,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut runs = Vec::new();
    for run in &leaf.runs {
        push_styled_range(
            &mut runs,
            run.range.clone(),
            run_highlight(run.style, palette),
            selection.as_ref(),
            palette,
        );
    }
    runs
}

pub(crate) fn run_highlight(style: RunStyle, palette: Palette) -> HighlightStyle {
    let mut highlight = HighlightStyle::default();
    if let Some(kind) = style.token {
        highlight.color = Some(rgb(theme::code_color(palette, kind)).into());
    }
    if style.code {
        highlight.background_color = Some(rgb(palette.code_background).into());
    }
    if style.bold {
        highlight.font_weight = Some(FontWeight::BOLD);
    }
    if style.italic {
        highlight.font_style = Some(FontStyle::Italic);
    }
    if style.strikethrough {
        highlight.strikethrough = Some(StrikethroughStyle {
            thickness: px(theme::STRIKETHROUGH_THICKNESS),
            color: None,
        });
    }
    highlight
}

pub(crate) fn push_styled_range(
    runs: &mut Vec<(Range<usize>, HighlightStyle)>,
    range: Range<usize>,
    highlight: HighlightStyle,
    selection: Option<&Range<usize>>,
    palette: Palette,
) {
    let Some(selection) = selection else {
        push_plain_range(runs, range, highlight);
        return;
    };
    if range.end <= selection.start || range.start >= selection.end {
        push_plain_range(runs, range, highlight);
        return;
    }
    let selected_start = range.start.max(selection.start);
    let selected_end = range.end.min(selection.end);
    if range.start < selected_start {
        push_plain_range(runs, range.start..selected_start, highlight);
    }
    let mut selected = highlight;
    selected.background_color = Some(rgb(palette.selection_background).into());
    if selected_start < selected_end {
        runs.push((selected_start..selected_end, selected));
    }
    if selected_end < range.end {
        push_plain_range(runs, selected_end..range.end, highlight);
    }
}

fn push_plain_range(
    runs: &mut Vec<(Range<usize>, HighlightStyle)>,
    range: Range<usize>,
    highlight: HighlightStyle,
) {
    if range.start < range.end && highlight != HighlightStyle::default() {
        runs.push((range, highlight));
    }
}
