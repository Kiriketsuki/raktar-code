//! GPUI view for parsed message text, code blocks and selection.

use std::collections::BTreeMap;
use std::ops::Range;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, BackgroundExecutor, ClickEvent, ClipboardItem, Context, Div, FocusHandle,
    FontStyle, FontWeight, HighlightStyle, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Render, Role, ScrollHandle, Stateful, StrikethroughStyle,
    StyledText, Toggled, Window, div, px, rgb,
};

use crate::code_tokenizer::{CodeState, TokenKind, language_from_info, tokenize_line};
use crate::message_text_model::{COPY_CONFIRMATION_DURATION, MessageTextModel, ParseRequest};
use crate::message_text_parser::{
    Block, CodeBlock, ListBlock, Span, SpanStyle, Table, parse_message_text,
};
use crate::message_text_texts as texts;
use crate::theme::{self, Palette};

type ElapsedClock = Box<dyn Fn(&BackgroundExecutor) -> Duration>;

struct BlockControls {
    wrap: FocusHandle,
    copy: FocusHandle,
}

pub struct MessageTextView {
    model: MessageTextModel,
    focus_handle: FocusHandle,
    controls: BTreeMap<usize, BlockControls>,
    table_scrolls: BTreeMap<usize, ScrollHandle>,
    clock: ElapsedClock,
    parse_timer_pending: bool,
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
            clock,
            parse_timer_pending: false,
        };
        view.handle_parse_request(request, cx);
        view
    }

    pub fn model(&self) -> &MessageTextModel {
        &self.model
    }

    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        let now = self.now(cx);
        let request = self.model.set_text(text, now);
        self.handle_parse_request(request, cx);
        cx.notify();
    }

    pub fn set_preserve_line_breaks(&mut self, preserve: bool, cx: &mut Context<Self>) {
        let now = self.now(cx);
        let request = self.model.set_preserve_line_breaks(preserve, now);
        self.handle_parse_request(request, cx);
        cx.notify();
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
            let parsed = cx
                .background_spawn(async move { parse_message_text(&text, preserve_line_breaks) })
                .await;
            let updated = this.update(cx, |view, cx| {
                let applied = view.model.apply_parse(generation, parsed);
                if applied {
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

    fn ensure_handles(&mut self, cx: &mut Context<Self>) {
        let (code_ids, table_ids) = special_block_ids(self.model.blocks());
        self.controls.retain(|id, _| code_ids.contains(id));
        for id in code_ids {
            self.controls.entry(id).or_insert_with(|| BlockControls {
                wrap: cx.focus_handle().tab_stop(true),
                copy: cx.focus_handle().tab_stop(true),
            });
        }
        self.table_scrolls.retain(|id, _| table_ids.contains(id));
        for id in table_ids {
            self.table_scrolls
                .entry(id)
                .or_insert_with(ScrollHandle::new);
        }
    }

    fn toggle_wrap(&mut self, block: usize, cx: &mut Context<Self>) {
        let _ = self.model.toggle_wrap(block);
        cx.notify();
    }

    fn copy_code(&mut self, block: usize, text: String, cx: &mut Context<Self>) {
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

    fn on_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if event.keystroke.key.eq_ignore_ascii_case("c")
            && event.keystroke.modifiers.secondary(cx)
            && let Some(text) = self.model.selected_text().map(str::to_string)
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn on_root_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) && self.model.is_selecting() {
            self.model.finish_selection();
            cx.notify();
        }
    }
}

impl Render for MessageTextView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_handles(cx);
        let palette = theme::palette_for(cx);
        let now = self.now(cx);
        let state = RenderState {
            model: &self.model,
            controls: &self.controls,
            tables: &self.table_scrolls,
            palette,
            now,
        };
        let mut children = Vec::new();
        let mut next_id = 0usize;
        render_blocks(
            &self.model.blocks(),
            &mut next_id,
            &state,
            cx,
            &mut children,
        );
        div()
            .id("message-text-view")
            .debug_selector(|| "message-text-view".to_string())
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                this.on_key_down(event, cx);
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                this.on_root_mouse_move(event, cx);
            }))
            .on_mouse_up(cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                this.model.finish_selection();
                cx.notify();
            }))
            .flex()
            .flex_col()
            .w_full()
            .gap(px(theme::MESSAGE_BLOCK_GAP))
            .text_size(px(theme::TEXT_SIZE_BODY))
            .text_color(rgb(palette.foreground))
            .children(children)
    }
}

struct RenderState<'a> {
    model: &'a MessageTextModel,
    controls: &'a BTreeMap<usize, BlockControls>,
    tables: &'a BTreeMap<usize, ScrollHandle>,
    palette: Palette,
    now: Duration,
}

fn take_id(next: &mut usize) -> usize {
    let id = *next;
    *next = (*next).saturating_add(1);
    id
}

fn special_block_ids(blocks: &[Block]) -> (Vec<usize>, Vec<usize>) {
    let mut code = Vec::new();
    let mut tables = Vec::new();
    let mut next = 0usize;
    collect_special_ids(blocks, &mut next, &mut code, &mut tables);
    (code, tables)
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
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
    out: &mut Vec<AnyElement>,
) {
    for block in blocks {
        out.push(render_block(block, next_id, state, cx));
    }
}

fn render_block(
    block: &Block,
    next_id: &mut usize,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let block_id = take_id(next_id);
    match block {
        Block::Paragraph(spans) => render_paragraph(spans, block_id, state, cx),
        Block::Heading { level, spans } => render_heading(*level, spans, block_id, state, cx),
        Block::CodeBlock(code) => render_code_block(code, block_id, state, cx),
        Block::Quote(inner) => render_quote(inner, block_id, state, cx, next_id),
        Block::List(list) => render_list(list, block_id, state, cx, next_id),
        Block::Table(table) => render_table(table, block_id, state, cx, next_id),
        Block::Rule => div()
            .id(("message-text-rule", block_id))
            .w_full()
            .h(px(theme::RULE_THICKNESS))
            .bg(rgb(state.palette.border))
            .into_any_element(),
    }
}

fn render_paragraph(
    spans: &[Span],
    block_id: usize,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    div()
        .id(("message-text-paragraph", block_id))
        .role(Role::Paragraph)
        .child(render_selectable_inline(spans, block_id, state, cx))
        .into_any_element()
}

fn render_heading(
    level: u8,
    spans: &[Span],
    block_id: usize,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let size = if level <= 2 {
        theme::TEXT_SIZE_HEADING
    } else {
        theme::TEXT_SIZE_BODY
    };
    div()
        .id(("message-text-heading", block_id))
        .role(Role::Heading)
        .aria_level(usize::from(level.clamp(1, 6)))
        .text_size(px(size))
        .child(render_selectable_inline(spans, block_id, state, cx))
        .into_any_element()
}

fn render_quote(
    inner: &[Block],
    block_id: usize,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
    next_id: &mut usize,
) -> AnyElement {
    let mut children = Vec::new();
    render_blocks(inner, next_id, state, cx, &mut children);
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

fn render_list(
    list: &ListBlock,
    block_id: usize,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
    next_id: &mut usize,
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
        render_blocks(&item.blocks, next_id, state, cx, &mut content);
        items.push(
            div()
                .id(format!("message-text-list-item-{block_id}-{index}"))
                .role(Role::ListItem)
                .flex()
                .flex_row()
                .gap(px(theme::LIST_MARKER_GAP))
                .child(
                    div()
                        .flex_none()
                        .text_color(rgb(state.palette.muted_foreground))
                        .child(marker),
                )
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

fn render_table(
    table: &Table,
    block_id: usize,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
    next_id: &mut usize,
) -> AnyElement {
    let mut rows = Vec::new();
    if !table.headers.is_empty() {
        rows.push(render_table_row(
            &table.headers,
            block_id,
            0,
            true,
            state,
            cx,
            next_id,
        ));
    }
    for (index, row) in table.rows.iter().enumerate() {
        rows.push(render_table_row(
            row,
            block_id,
            index + 1,
            false,
            state,
            cx,
            next_id,
        ));
    }
    let inner = div()
        .id(("message-text-table-inner", block_id))
        .role(Role::Table)
        .aria_label(texts::TABLE_ROLE_LABEL)
        .debug_selector(move || format!("message-text-table-inner-{block_id}"))
        .flex()
        .flex_col()
        .flex_none()
        .children(rows);
    let mut scroll = div()
        .id(("message-text-table-scroll", block_id))
        .debug_selector(move || format!("message-text-table-scroll-{block_id}"))
        .w_full()
        .overflow_x_scroll();
    if let Some(handle) = state.tables.get(&block_id) {
        scroll = scroll.track_scroll(handle);
    }
    scroll.child(inner).into_any_element()
}

fn render_table_row(
    cells: &[Vec<Span>],
    table_id: usize,
    row_index: usize,
    header: bool,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
    next_id: &mut usize,
) -> AnyElement {
    let mut rendered = Vec::with_capacity(cells.len());
    for (cell_index, spans) in cells.iter().enumerate() {
        let cell_id = take_id(next_id);
        let role = if header {
            Role::ColumnHeader
        } else {
            Role::Cell
        };
        let content = render_selectable_inline(spans, cell_id, state, cx);
        rendered.push(
            div()
                .id(format!(
                    "message-text-table-cell-{table_id}-{row_index}-{cell_index}"
                ))
                .role(role)
                .flex_none()
                .whitespace_nowrap()
                .px(px(theme::TABLE_CELL_PADDING_X))
                .py(px(theme::TABLE_CELL_PADDING_Y))
                .border_1()
                .border_color(rgb(state.palette.border))
                .child(content)
                .into_any_element(),
        );
    }
    div()
        .id(format!("message-text-table-row-{table_id}-{row_index}"))
        .role(Role::Row)
        .flex()
        .children(rendered)
        .into_any_element()
}

fn render_code_block(
    code: &CodeBlock,
    block_id: usize,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let title = code.title.clone().unwrap_or_else(|| code.language.clone());
    let header = render_code_header(code, block_id, title.clone(), state, cx);
    let (text, highlights) =
        code_highlights(code, state.model.selection_range(block_id), state.palette);
    let styled = StyledText::new(text.clone()).with_highlights(highlights);
    let text_element = selectable_text(styled, text, block_id, cx);
    let wrap = state.model.wrap_enabled(block_id);
    let mut body = div()
        .id(("message-text-code-body", block_id))
        .debug_selector(move || format!("message-text-code-body-{block_id}"))
        .flex()
        .flex_col()
        .w_full()
        .items_stretch()
        .px(px(theme::CONTROL_PADDING_X))
        .py(px(theme::CONTROL_PADDING_Y))
        .overflow_x_scroll()
        .child(text_element);
    if !wrap {
        body = body.items_start().whitespace_nowrap();
    }
    div()
        .id(("message-text-code", block_id))
        .role(Role::Code)
        .aria_label(title)
        .debug_selector(move || format!("message-text-code-{block_id}"))
        .flex()
        .flex_col()
        .w_full()
        .border_1()
        .border_color(rgb(state.palette.border))
        .bg(rgb(state.palette.code_background))
        .child(header)
        .child(body)
        .into_any_element()
}

fn render_code_header(
    code: &CodeBlock,
    block_id: usize,
    title: String,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let palette = state.palette;
    let wrap = state.model.wrap_enabled(block_id);
    let copied = state.model.is_copied(block_id, state.now);
    let mut buttons = div().flex().items_center().gap(px(theme::CONTENT_GAP));
    if let Some(controls) = state.controls.get(&block_id) {
        let wrap_click =
            cx.listener(move |this, _: &ClickEvent, _window, cx| this.toggle_wrap(block_id, cx));
        let wrap_button = control_button(
            ("message-text-wrap", block_id),
            &controls.wrap,
            texts::WRAP_CONTROL_LABEL,
            if wrap {
                texts::WRAP_ON
            } else {
                texts::WRAP_OFF
            }
            .to_string(),
            Some(wrap),
            palette,
            wrap_click,
        );
        let copy_text = code.copy_text().to_string();
        let copy_click = cx.listener(move |this, _: &ClickEvent, _window, cx| {
            this.copy_code(block_id, copy_text.clone(), cx);
        });
        let copy_button = control_button(
            ("message-text-copy", block_id),
            &controls.copy,
            texts::COPY_CONTROL_LABEL,
            if copied {
                texts::COPY_DONE
            } else {
                texts::COPY_CODE
            }
            .to_string(),
            None,
            palette,
            copy_click,
        );
        buttons = buttons.child(wrap_button).child(copy_button);
    }
    div()
        .flex()
        .items_center()
        .justify_between()
        .w_full()
        .px(px(theme::CONTROL_PADDING_X))
        .py(px(theme::CONTROL_PADDING_Y))
        .bg(rgb(palette.sidebar))
        .child(div().text_color(rgb(palette.muted_foreground)).child(title))
        .child(buttons)
        .into_any_element()
}

fn control_button(
    id: (&'static str, usize),
    focus: &FocusHandle,
    aria_label: &'static str,
    visible: String,
    toggled: Option<bool>,
    palette: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (prefix, block_id) = id;
    let mut button = div()
        .id(id)
        .debug_selector(move || format!("{prefix}-{block_id}"))
        .role(Role::Button)
        .aria_label(aria_label)
        .track_focus(focus)
        .tab_stop(true)
        .px(px(theme::CONTROL_PADDING_X))
        .py(px(theme::CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(palette.border))
        .rounded_sm()
        .text_size(px(theme::TEXT_SIZE_BODY))
        .text_color(rgb(palette.foreground))
        .on_click(on_click)
        .child(visible);
    if let Some(toggled) = toggled {
        button = button.aria_toggled(Toggled::from(toggled));
    }
    button
}

fn render_selectable_inline(
    spans: &[Span],
    block_id: usize,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let (text, highlights) =
        inline_highlights(spans, state.model.selection_range(block_id), state.palette);
    let styled = StyledText::new(text.clone()).with_highlights(highlights);
    selectable_text(styled, text, block_id, cx).into_any_element()
}

fn selectable_text(
    styled: StyledText,
    full_text: String,
    block_id: usize,
    cx: &mut Context<MessageTextView>,
) -> Stateful<Div> {
    let layout = styled.layout().clone();
    let down_layout = layout.clone();
    let move_layout = layout;
    let down_text = full_text.clone();
    let move_text = full_text;
    div()
        .id(("message-text-selectable", block_id))
        .debug_selector(move || format!("message-text-selectable-{block_id}"))
        .cursor_text()
        .on_mouse_down(
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                if event.button != MouseButton::Left {
                    return;
                }
                window.focus(&this.focus_handle, cx);
                let index = match down_layout.index_for_position(event.position) {
                    Ok(index) | Err(index) => index,
                };
                this.model.begin_selection(block_id, index, &down_text);
                cx.notify();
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
        .on_mouse_up(cx.listener(|this, _: &MouseUpEvent, _window, cx| {
            this.model.finish_selection();
            cx.notify();
        }))
        .child(styled)
}

fn inline_highlights(
    spans: &[Span],
    selection: Option<Range<usize>>,
    palette: Palette,
) -> (String, Vec<(Range<usize>, HighlightStyle)>) {
    let mut text = String::new();
    let mut runs = Vec::new();
    for span in spans {
        let start = text.len();
        text.push_str(&span.text);
        let end = text.len();
        if start < end {
            let highlight = span_highlight(&span.style, palette);
            push_styled_range(
                &mut runs,
                start..end,
                highlight,
                selection.as_ref(),
                palette,
            );
        }
    }
    (text, runs)
}

fn span_highlight(style: &SpanStyle, palette: Palette) -> HighlightStyle {
    let mut highlight = HighlightStyle::default();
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
    if style.code {
        highlight.background_color = Some(rgb(palette.code_background).into());
    }
    highlight
}

fn code_highlights(
    block: &CodeBlock,
    selection: Option<Range<usize>>,
    palette: Palette,
) -> (String, Vec<(Range<usize>, HighlightStyle)>) {
    let code = block.copy_text();
    let language = language_from_info(&block.language);
    let mut state = CodeState::default();
    let mut text = String::new();
    let mut runs = Vec::new();
    let mut first = true;
    for line in code.split('\n') {
        if !first {
            text.push('\n');
        }
        first = false;
        let line_start = text.len();
        let (tokens, next_state) = tokenize_line(language, line, state);
        state = next_state;
        let mut offset = 0usize;
        for token in &tokens {
            let start = line_start + offset;
            let end = start + token.text.len();
            offset = offset.saturating_add(token.text.len());
            if start < end {
                push_styled_range(
                    &mut runs,
                    start..end,
                    token_highlight(token.kind, palette),
                    selection.as_ref(),
                    palette,
                );
            }
        }
        text.push_str(line);
    }
    (text, runs)
}

fn token_highlight(kind: TokenKind, palette: Palette) -> HighlightStyle {
    HighlightStyle {
        color: Some(rgb(theme::code_color(palette, kind)).into()),
        ..HighlightStyle::default()
    }
}

fn push_styled_range(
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext, VisualTestContext, point};

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }

    fn activate(cx: &mut VisualTestContext) {
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
    }

    fn a11y_tree(cx: &mut VisualTestContext) -> String {
        cx.simulate_accessibility_activation();
        draw(cx);
        cx.update(|window, _| window.debug_a11y_tree_json())
            .unwrap_or_default()
    }

    #[gpui::test]
    fn b48_b49_a11y_roles_marks_and_no_image_load(cx: &mut TestAppContext) {
        let text = "# Head\n\n**bold** *italic* ~~strike~~ `code`\n\n- item\n\n> quote\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n![alt words](https://example.com/pic.png)\n\n```rust title=\"My file\"\nfn main() {}\n```";
        let (_view, cx) = cx.add_window_view(|_, cx| MessageTextView::new(text, false, cx));
        activate(cx);
        let tree = a11y_tree(cx);
        for role in [
            "\"role\": \"Heading\"",
            "\"role\": \"List\"",
            "\"role\": \"ListItem\"",
            "\"role\": \"Blockquote\"",
            "\"role\": \"Table\"",
            "\"role\": \"ColumnHeader\"",
            "\"role\": \"Cell\"",
            "\"role\": \"Code\"",
        ] {
            assert!(tree.contains(role), "missing {role}");
        }
        assert!(tree.contains("My file"));
        assert!(tree.contains("Line wrap"));
        assert!(tree.contains("Copy code"));
        assert!(tree.contains("alt words"));
        assert!(!tree.contains("example.com"));
    }

    #[gpui::test]
    fn b48_a14_wide_table_scrolls_in_own_box(cx: &mut TestAppContext) {
        let long = "cell".repeat(200);
        let text = format!("| a | b |\n| - | - |\n| {long} | 2 |");
        let (view, cx) = cx.add_window_view(|_, cx| MessageTextView::new(text, false, cx));
        activate(cx);
        draw(cx);
        let handle = view.read_with(cx, |view, _| view.table_scrolls.get(&0).cloned());
        let handle = handle.expect("table scroll handle");
        assert!(handle.max_offset().x > px(0.0));
        assert!(a11y_tree(cx).contains("\"role\": \"Table\""));
    }

    #[gpui::test]
    fn b49_b61_a14_wrap_copy_and_code_title(cx: &mut TestAppContext) {
        let line = "x".repeat(1800);
        let text = format!("```rust title=\"My file\"\n{line}\n```");
        let (view, cx) = cx.add_window_view(|_, cx| MessageTextView::new(text, false, cx));
        activate(cx);
        draw(cx);
        let tree = a11y_tree(cx);
        assert!(
            tree.contains("My file") && tree.contains("Line wrap") && tree.contains("Copy code")
        );
        let wrapped = cx
            .debug_bounds("message-text-selectable-0")
            .expect("code text")
            .size
            .height;
        let wrap_button = cx.debug_bounds("message-text-wrap-0").expect("wrap button");
        cx.simulate_click(wrap_button.center(), Modifiers::none());
        draw(cx);
        assert!(!view.read_with(cx, |view, _| view.model().wrap_enabled(0)));
        let unwrapped = cx
            .debug_bounds("message-text-selectable-0")
            .expect("code text")
            .size
            .height;
        assert!(unwrapped < wrapped);
        let copy_button = cx.debug_bounds("message-text-copy-0").expect("copy button");
        cx.simulate_click(copy_button.center(), Modifiers::none());
        draw(cx);
        let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(clipboard, Some(line));
        assert!(a11y_tree(cx).contains("Copied"));
        cx.executor().advance_clock(COPY_CONFIRMATION_DURATION);
        cx.run_until_parked();
        draw(cx);
        assert!(!a11y_tree(cx).contains("Copied"));
    }

    #[gpui::test]
    fn b62_a14_selection_and_copy_shortcut(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| {
            MessageTextView::new("alpha beta gamma\n\nsecond block", false, cx)
        });
        activate(cx);
        draw(cx);
        let bounds = cx
            .debug_bounds("message-text-selectable-0")
            .expect("paragraph");
        cx.simulate_mouse_down(
            point(bounds.origin.x + px(1.0), bounds.center().y),
            MouseButton::Left,
            Modifiers::none(),
        );
        cx.simulate_mouse_move(
            point(bounds.right() - px(1.0), bounds.center().y),
            Some(MouseButton::Left),
            Modifiers::none(),
        );
        cx.simulate_mouse_up(
            point(bounds.right() - px(1.0), bounds.center().y),
            MouseButton::Left,
            Modifiers::none(),
        );
        draw(cx);
        let selected = view
            .read_with(cx, |view, _| {
                view.model().selected_text().map(str::to_string)
            })
            .expect("selection");
        assert!(!selected.is_empty() && selected.contains("alpha") && !selected.contains("second"));
        cx.simulate_keystrokes("ctrl-c");
        let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(clipboard, Some(selected));
    }

    #[gpui::test]
    fn b24_512_kib_growing_text_parses_off_the_frame_path(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| MessageTextView::new("", false, cx));
        activate(cx);
        let line = "word ".repeat(40);
        let mut first = String::from("## Start\n\n");
        while first.len() < 512 * 1024 {
            first.push_str(&line);
            first.push_str("\n\n");
        }
        let second = format!("{first}tail mark");
        assert!(second.len() >= 512 * 1024);
        view.update_in(cx, |view, _window, cx| {
            view.set_text(first, cx);
            view.set_text(second, cx);
        });
        let before = view.read_with(cx, |view, _| {
            (view.model().generation(), view.model().applied_generation())
        });
        assert_eq!(before.0, 2);
        assert_eq!(before.1, 0);
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        let after_draw = view.read_with(cx, |view, _| view.model().applied_generation());
        assert_eq!(after_draw, 0);
        cx.run_until_parked();
        let after = view.read_with(cx, |view, _| {
            (view.model().generation(), view.model().applied_generation())
        });
        assert_eq!(after.0, after.1);
        assert!(!view.read_with(cx, |view, _| view.model().blocks().is_empty()));
    }
}
