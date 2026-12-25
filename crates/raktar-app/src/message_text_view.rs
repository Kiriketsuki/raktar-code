//! GPUI view for parsed message text, code blocks and selection.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, BackgroundExecutor, ClipboardItem, Context, Div, Entity, EventEmitter,
    FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Render,
    Role, ScrollHandle, SharedString, Stateful, StyledText, Window, div, px, rgb,
};

use crate::a11y_label::as_accessible_label;
use crate::control_look::{
    apply_selectable_text_cursor, control_focus_handle, window_focus_origin,
};
use crate::control_look_rule::FocusOrigin;
use crate::message_text_code_block::render_code_block;
pub(crate) use crate::message_text_inline::{leaf_highlights, run_highlight};
use crate::message_text_inline::{render_inline_leaf, render_link_hint};
use crate::message_text_model::{COPY_CONFIRMATION_DURATION, MessageTextModel, ParseRequest};
use crate::message_text_parser::{Block, ListBlock, parse_message_text};
use crate::message_text_prepared::{PreparedLinkTarget, PreparedText, prepare_text};
use crate::message_text_table::{CachedTableWidths, render_table};
use crate::theme::{self, Palette};
use crate::url_opener::open_web_url;

type ElapsedClock = Box<dyn Fn(&BackgroundExecutor) -> Duration>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageTextEvent {
    OpenPath { path: String, line: Option<u32> },
    HoverChanged,
}

impl EventEmitter<MessageTextEvent> for MessageTextView {}

pub(crate) struct BlockControls {
    pub(crate) wrap: FocusHandle,
    pub(crate) copy: FocusHandle,
    pub(crate) scroll: ScrollHandle,
}

pub struct MessageTextView {
    model: MessageTextModel,
    focus_handle: FocusHandle,
    controls: BTreeMap<usize, BlockControls>,
    link_focuses: BTreeMap<usize, FocusHandle>,
    hovered_link: Option<usize>,
    renders_own_hint: bool,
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
            link_focuses: BTreeMap::new(),
            hovered_link: None,
            renders_own_hint: true,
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

    /// Delegate link hint rendering to a host view such as TimelineView.
    pub fn without_own_hint(mut self) -> Self {
        self.renders_own_hint = false;
        self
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
        let link_count = self.model.prepared().link_ids().len();
        self.link_focuses.retain(|&id, _| id < link_count);
        for id in 0..link_count {
            self.link_focuses
                .entry(id)
                .or_insert_with(|| control_focus_handle(cx));
        }
        if let Some(hovered) = self.hovered_link
            && !self.link_focuses.contains_key(&hovered)
        {
            self.hovered_link = None;
        }
    }

    pub(crate) fn set_hovered_link(
        &mut self,
        link_id: usize,
        hovered: bool,
        cx: &mut Context<Self>,
    ) {
        let next = if hovered {
            Some(link_id)
        } else if self.hovered_link == Some(link_id) {
            None
        } else {
            self.hovered_link
        };
        if next != self.hovered_link {
            self.hovered_link = next;
            cx.emit(MessageTextEvent::HoverChanged);
            if self.renders_own_hint {
                cx.notify();
            }
        }
    }

    pub(crate) fn activate_link_target(
        &mut self,
        target: &PreparedLinkTarget,
        cx: &mut Context<Self>,
    ) {
        match target {
            PreparedLinkTarget::Web { url } => {
                let _ = open_web_url(url, cx);
            }
            PreparedLinkTarget::Inert { .. } => {}
            PreparedLinkTarget::Path { path, line, .. } => {
                cx.emit(MessageTextEvent::OpenPath {
                    path: path.to_string(),
                    line: *line,
                });
            }
        }
    }

    pub fn active_link_hint(&self, window: &Window) -> Option<String> {
        if let Some(link_id) = self.hovered_link
            && let Some(hint) = self.model.prepared().link_hint(link_id)
        {
            return Some(hint.to_string());
        }
        for (&link_id, handle) in &self.link_focuses {
            if handle.is_focused(window)
                && let Some(hint) = self.model.prepared().link_hint(link_id)
            {
                return Some(hint.to_string());
            }
        }
        None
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
        }
    }

    pub(crate) fn has_selection(&self) -> bool {
        self.model.selection().is_some()
    }

    pub(crate) fn has_focused_control(&self, window: &Window) -> bool {
        self.controls
            .values()
            .any(|controls| controls.wrap.is_focused(window) || controls.copy.is_focused(window))
            || self
                .link_focuses
                .values()
                .any(|handle| handle.is_focused(window))
    }

    pub(crate) fn has_interactive_controls(&self) -> bool {
        !self.controls.is_empty() || !self.link_focuses.is_empty()
    }

    fn on_pointer_move(&mut self, event: &MouseMoveEvent) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.model.finish_selection();
        }
    }

    fn on_pointer_up(&mut self) {
        self.model.finish_selection();
    }

    pub(crate) fn begin_text_selection(
        &mut self,
        block_id: usize,
        index: usize,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        let had_selection = self.model.selection().is_some();
        self.model.begin_selection(block_id, index, text);
        if had_selection {
            cx.notify();
        }
    }

    pub(crate) fn extend_text_selection(
        &mut self,
        block_id: usize,
        index: usize,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        if !self.model.is_selecting() {
            return;
        }
        if self.model.extend_selection(block_id, index, text) {
            cx.notify();
        }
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
            link_focuses: &self.link_focuses,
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
            link_focuses: &self.link_focuses,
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
        let hint = self
            .renders_own_hint
            .then(|| self.active_link_hint(window))
            .flatten();
        let mut root = self.view_element(children, palette, cx).relative();
        if let Some(hint) = hint {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(0.0))
                    .left(px(0.0))
                    .child(render_link_hint(&hint, palette)),
            );
        }
        root
    }
}

pub(crate) struct RenderState<'a> {
    pub(crate) model: &'a MessageTextModel,
    pub(crate) prepared: &'a PreparedText,
    pub(crate) controls: &'a BTreeMap<usize, BlockControls>,
    pub(crate) link_focuses: &'a BTreeMap<usize, FocusHandle>,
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
            .child(render_inline_leaf(block_id, state, cx))
            .into_any_element(),
        Block::Heading { level, .. } => div()
            .id(("message-text-heading", block_id))
            .role(Role::Heading)
            .aria_level(usize::from((*level).clamp(1, 6)))
            .text_size(px(theme::TEXT_SIZE_HEADING))
            .child(render_inline_leaf(block_id, state, cx))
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
                let index = match down_layout.index_for_position(event.position) {
                    Ok(index) | Err(index) => index,
                };
                this.begin_text_selection(block_id, index, &down_text, window, cx);
            }),
        )
        .on_mouse_move(
            cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    return;
                }
                let index = match move_layout.index_for_position(event.position) {
                    Ok(index) | Err(index) => index,
                };
                this.extend_text_selection(block_id, index, &move_text, cx);
            }),
        )
        .child(styled);
    apply_selectable_text_cursor(element)
}
