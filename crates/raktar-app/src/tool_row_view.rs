//! GPUI rendering of tool rows, plan rows, run rows, error rows and notice rows.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext, ClickEvent, Div, Entity, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Role, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Subscription, Task, WeakEntity, Window, div, px, rgb,
};

use crate::approval_card_view::{ApprovalDisplay, approval_display, styled_text};
use crate::approval_text::ApprovalText;
use crate::control_look::{ControlLook, apply_control_look};
use crate::message_text_view::MessageTextView;
use crate::scroll_bar_view::{ScrollBarCallback, ScrollBarView, ScrollSource, handle_scroll_key};
use crate::theme::code_font;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, SIDEBAR_STATUS_FONT_SIZE, TEXT_SIZE_BODY,
    TIMELINE_MESSAGE_PADDING_X, TIMELINE_TEXT_LINE_HEIGHT, TIMELINE_TOOL_DETAIL_MAX_HEIGHT,
    TIMELINE_TOOL_ICON_WIDTH, Theme,
};
use crate::timeline_folds::FoldRow;
use crate::timeline_model::TimelineModel;
use crate::timeline_row_view::{RenderContext, measured_text_height, measured_text_height_in_font};
use crate::timeline_view::TimelineView;
use crate::timeline_view_parts::ensure_focus_in;
use crate::tool_row_detail::{DetailSection, detail_height};
use crate::tool_row_texts as texts;
use crate::tool_rows::{ToolDetail, ToolRow, ToolRowKind, ToolStateMark};

const DIFF_BUTTON_BORDER_WIDTH: f32 = 1.0;
const DIFF_BUTTON_PADDING_Y: f32 = 4.0;
const DIFF_BUTTON_INNER_GAP: f32 = 2.0;
const DIFF_ACTION_LINE_HEIGHT: f32 = 16.0;
const DIFF_PATH_MIN_WIDTH: f32 = 60.0;

pub(crate) struct ReasoningView {
    pub(crate) text: Arc<str>,
    pub(crate) entity: Entity<MessageTextView>,
    pub(crate) _subscription: Subscription,
}

pub(crate) struct ToolViewState {
    pub(crate) reasoning: HashMap<String, ReasoningView>,
    pub(crate) reasoning_overflow: Rc<RefCell<HashMap<String, bool>>>,
    pub(crate) scroll: Rc<RefCell<HashMap<String, ScrollHandle>>>,
    pub(crate) scroll_bars: Rc<RefCell<HashMap<String, Entity<ScrollBarView>>>>,
    pub(crate) timer: Option<Task<()>>,
    pub(crate) timer_active: bool,
    pub(crate) timer_generation: u64,
    #[cfg(test)]
    pub(crate) ticks: usize,
}

impl ToolViewState {
    pub(crate) fn new() -> Self {
        Self {
            reasoning: HashMap::new(),
            reasoning_overflow: Rc::new(RefCell::new(HashMap::new())),
            scroll: Rc::new(RefCell::new(HashMap::new())),
            scroll_bars: Rc::new(RefCell::new(HashMap::new())),
            timer: None,
            timer_active: false,
            timer_generation: 0,
            #[cfg(test)]
            ticks: 0,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.reasoning.clear();
        self.reasoning_overflow.borrow_mut().clear();
        self.scroll.borrow_mut().clear();
        self.scroll_bars.borrow_mut().clear();
        self.timer = None;
        self.timer_active = false;
        self.timer_generation = self.timer_generation.wrapping_add(1);
    }

    pub(crate) fn render_state(&self, model: &TimelineModel) -> ToolRenderState {
        let open_rows = model.open_rows();
        let open_folds = model.open_folds().clone();
        self.scroll_bars
            .borrow_mut()
            .retain(|id, _| open_rows.contains(id));
        let details = open_rows
            .iter()
            .filter_map(|id| model.tool_detail(id).map(|text| (id.clone(), text)))
            .collect();
        let reasoning = self
            .reasoning
            .iter()
            .filter(|(id, _)| open_rows.contains(*id))
            .map(|(id, view)| (id.clone(), view.entity.clone()))
            .collect();
        ToolRenderState {
            open_rows: Rc::new(open_rows.clone()),
            open_folds: Rc::new(open_folds),
            details: Rc::new(details),
            reasoning,
            reasoning_overflow: self.reasoning_overflow.clone(),
            scroll: self.scroll.clone(),
            scroll_bars: self.scroll_bars.clone(),
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct ToolRenderState {
    pub(crate) open_rows: Rc<BTreeSet<String>>,
    pub(crate) open_folds: Rc<BTreeSet<String>>,
    pub(crate) details: Rc<HashMap<String, ToolDetail>>,
    pub(crate) reasoning: HashMap<String, Entity<MessageTextView>>,
    pub(crate) reasoning_overflow: Rc<RefCell<HashMap<String, bool>>>,
    pub(crate) scroll: Rc<RefCell<HashMap<String, ScrollHandle>>>,
    pub(crate) scroll_bars: Rc<RefCell<HashMap<String, Entity<ScrollBarView>>>>,
}

pub(crate) fn render_tool_row(
    row: &ToolRow,
    context: &RenderContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let open = row.has_detail && context.tool.open_rows.contains(&row.item_id);
    let detail = context.tool.details.get(&row.item_id).cloned();
    let id = row.item_id.as_str();
    let mut container = div()
        .debug_selector({
            let id = id.to_string();
            move || format!("timeline-tool-row-{id}")
        })
        .w_full()
        .flex()
        .flex_col()
        .gap(px(CONTENT_GAP / 2.0));
    let header = row_header(row, context, open, id, cx);
    container = container.child(header);
    if matches!(
        row.kind,
        ToolRowKind::Notice | ToolRowKind::Error | ToolRowKind::InterruptedRun
    ) && let Some(text) = row.text.as_ref()
    {
        container = container.child(plain_text_block(
            &format!("timeline-tool-text-{id}"),
            text,
            &context.theme,
        ));
    }
    if open {
        let has_diff_files = has_file_change_diffs(row);
        container = if row.kind == ToolRowKind::Reasoning {
            container.child(reasoning_detail(row, context, cx))
        } else if detail.is_some() || has_diff_files {
            container.child(planned_or_plain_detail(
                row,
                detail.as_ref(),
                context,
                window,
                cx,
            ))
        } else {
            container
        };
    }
    container.into_any_element()
}

fn row_header(
    row: &ToolRow,
    context: &RenderContext,
    open: bool,
    id: &str,
    cx: &mut App,
) -> Stateful<Div> {
    let focus = row
        .has_detail
        .then(|| ensure_focus_in(&context.focus, &format!("tool:{id}"), cx));
    let label = display_label(row, open);
    let selector_id = id.to_string();
    let mut header = div()
        .id(format!("timeline-tool-header-{id}"))
        .debug_selector(move || format!("timeline-tool-header-{selector_id}"))
        .flex()
        .items_center()
        .gap(px(CONTENT_GAP))
        .w_full()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(context.theme.palette.foreground))
        .children(disclosure_element(row, open, &context.theme))
        .child(icon_element(row, &context.theme))
        .child(label_element(&label, row.kind, &context.theme))
        .children(state_mark_element(row, &context.theme))
        .children(time_element(row, context));
    if let Some(handle) = focus {
        header = apply_control_look(
            header
                .accessibility_id(format!("timeline-tool-header-{id}"))
                .role(Role::Button)
                .aria_label(row_aria_label_for(row, &label))
                .aria_expanded(open)
                .aria_description(if open {
                    texts::ROW_OPEN_STATE
                } else {
                    texts::ROW_CLOSED_STATE
                })
                .on_click(click_listener(id, &context.weak)),
            Some(&handle),
            ControlLook::row(context.theme.palette, context.focus_origin, true),
        );
    } else {
        header = header
            .role(Role::Group)
            .aria_label(row_aria_label_for(row, &label));
    }
    header
}

fn icon_element(row: &ToolRow, theme: &Theme) -> Div {
    let id = row.item_id.clone();
    let kind = icon_kind_slug(row.kind);
    div()
        .debug_selector(move || format!("timeline-tool-icon-{kind}-{id}"))
        .w(px(TIMELINE_TOOL_ICON_WIDTH))
        .flex_none()
        .text_color(rgb(theme.palette.muted_foreground))
        .child(row.icon)
}

const fn icon_kind_slug(kind: ToolRowKind) -> &'static str {
    match kind {
        ToolRowKind::Command => "command",
        ToolRowKind::FileRead => "file-read",
        ToolRowKind::FileChange => "file-change",
        ToolRowKind::Search => "search",
        ToolRowKind::WebSearch => "web-search",
        ToolRowKind::OtherTool => "other-tool",
        ToolRowKind::Reasoning => "reasoning",
        ToolRowKind::Error => "error",
        ToolRowKind::Notice => "notice",
        ToolRowKind::Plan => "plan",
        ToolRowKind::Status => "status",
        ToolRowKind::Thinking => "thinking",
        ToolRowKind::InterruptedRun => "interrupted-run",
    }
}

fn disclosure_element(row: &ToolRow, open: bool, theme: &Theme) -> Option<AnyElement> {
    if !row.has_detail {
        return None;
    }
    let id = row.item_id.clone();
    Some(
        div()
            .debug_selector(move || format!("timeline-tool-disclosure-{id}"))
            .flex_none()
            .text_color(rgb(theme.palette.muted_foreground))
            .child(texts::disclosure_mark(open))
            .into_any_element(),
    )
}

fn label_element(text: &str, kind: ToolRowKind, theme: &Theme) -> Div {
    let mut label = div()
        .flex_1()
        .min_w(px(0.0))
        .truncate()
        .child(text.to_string());
    if kind == ToolRowKind::Notice {
        label = label.text_color(rgb(theme.palette.muted_foreground));
    }
    label
}

fn display_label(row: &ToolRow, open: bool) -> String {
    if row.kind == ToolRowKind::Reasoning && open {
        texts::KIND_REASONING.to_string()
    } else {
        row.label.clone()
    }
}

fn state_mark_element(row: &ToolRow, theme: &Theme) -> Option<AnyElement> {
    mark_element(row.state_mark?, theme)
}

fn mark_element(mark: ToolStateMark, theme: &Theme) -> Option<AnyElement> {
    let color = match mark {
        ToolStateMark::Running => theme.palette.accent,
        ToolStateMark::Failed => theme.palette.danger,
        ToolStateMark::Waiting | ToolStateMark::Stopped => theme.palette.muted_foreground,
    };
    Some(
        div()
            .flex_none()
            .text_color(rgb(color))
            .child(mark.word())
            .into_any_element(),
    )
}

pub(crate) fn render_fold_row(row: &FoldRow, context: &RenderContext, cx: &mut App) -> AnyElement {
    let open = context.tool.open_folds.contains(&row.item_id);
    let id = row.item_id.as_str();
    let handle = ensure_focus_in(&context.focus, &format!("fold:{id}"), cx);
    let mut container = div()
        .debug_selector({
            let id = id.to_string();
            move || format!("timeline-fold-row-{id}")
        })
        .w_full()
        .flex()
        .flex_col()
        .gap(px(CONTENT_GAP / 2.0));
    if let Some(above) = &row.above {
        container = container.child(fold_above(id, above, &context.theme));
    }
    let header = fold_header(row, open, &handle, context, context.weak.clone());
    container.child(header).into_any_element()
}

fn fold_above(id: &str, above: &str, theme: &Theme) -> Div {
    let selector = format!("timeline-fold-above-{id}");
    div()
        .debug_selector(move || selector.clone())
        .w_full()
        .truncate()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.muted_foreground))
        .child(above.to_string())
}

fn fold_header(
    row: &FoldRow,
    open: bool,
    handle: &gpui::FocusHandle,
    context: &RenderContext,
    weak: WeakEntity<TimelineView>,
) -> Stateful<Div> {
    let id = row.item_id.as_str();
    let selector_id = id.to_string();
    let key = row.item_id.clone();
    let muted = context.theme.palette.muted_foreground;
    let header = div()
        .id(format!("timeline-fold-header-{id}"))
        .debug_selector(move || format!("timeline-fold-header-{selector_id}"))
        .accessibility_id(format!("timeline-fold-header-{id}"))
        .flex()
        .items_center()
        .gap(px(CONTENT_GAP))
        .w_full()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(context.theme.palette.foreground))
        .child(
            div()
                .w(px(TIMELINE_TOOL_ICON_WIDTH))
                .flex_none()
                .text_color(rgb(muted))
                .child(texts::disclosure_mark(open)),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .child(row.label.clone()),
        )
        .children(
            row.state_mark
                .and_then(|mark| mark_element(mark, &context.theme)),
        )
        .role(Role::Button)
        .aria_label(row.aria_label.clone())
        .aria_expanded(open)
        .aria_description(fold_state_text(open))
        .on_click(
            move |_event: &ClickEvent, _window: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |view, cx| view.toggle_fold_key(&key, cx));
            },
        );
    apply_control_look(
        header,
        Some(handle),
        ControlLook::row(context.theme.palette, context.focus_origin, true),
    )
}

fn fold_state_text(open: bool) -> &'static str {
    if open {
        texts::ROW_OPEN_STATE
    } else {
        texts::ROW_CLOSED_STATE
    }
}

fn time_element(row: &ToolRow, context: &RenderContext) -> Option<AnyElement> {
    let time = row
        .time
        .as_deref()
        .and_then(|value| context.clock.display(value))?;
    Some(
        div()
            .flex_none()
            .text_color(rgb(context.theme.palette.muted_foreground))
            .child(time.time)
            .into_any_element(),
    )
}

fn click_listener(
    id: &str,
    weak: &WeakEntity<TimelineView>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let weak = weak.clone();
    let item_id = id.to_string();
    move |_event: &ClickEvent, _window: &mut Window, cx: &mut App| {
        let _ = weak.update(cx, |view, cx| view.toggle_tool_row(&item_id, cx));
    }
}

fn row_aria_label_for(row: &ToolRow, text: &str) -> String {
    let mut label = text.to_string();
    if row.kind == ToolRowKind::Notice {
        label = format!("{}, {}", texts::WARNING_WORD, label);
    }
    if let Some(mark) = row.state_mark {
        label.push_str(", ");
        label.push_str(mark.word());
    }
    label
}

fn plain_text_block(selector: &str, text: &Arc<str>, theme: &Theme) -> Div {
    let selector = selector.to_string();
    div()
        .debug_selector(move || selector.clone())
        .w_full()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .child(SharedString::from(text.clone()))
}

fn detail_shell(id: &str, aria_label: SharedString, context: &RenderContext) -> Stateful<Div> {
    let selector = id.to_string();
    div()
        .id(format!("timeline-tool-detail-{id}"))
        .debug_selector(move || format!("timeline-tool-detail-{selector}"))
        .role(Role::Label)
        .aria_label(aria_label)
        .relative()
        .w_full()
        .flex()
        .flex_col()
        .border_1()
        .border_color(rgb(context.theme.palette.border))
        .bg(rgb(context.theme.palette.code_background))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(context.theme.palette.foreground))
}

fn detail_content_width(context: &RenderContext) -> f32 {
    (context.column_width - CONTROL_PADDING_X * 2.0 - TIMELINE_MESSAGE_PADDING_X).max(0.0)
}

fn scroll_handle(context: &RenderContext, id: &str) -> ScrollHandle {
    context
        .tool
        .scroll
        .borrow_mut()
        .entry(id.to_string())
        .or_default()
        .clone()
}

fn has_file_change_diffs(row: &ToolRow) -> bool {
    row.kind == ToolRowKind::FileChange && !row.changed_files.is_empty()
}

fn ensure_tool_bar(
    context: &RenderContext,
    id: &str,
    handle: &ScrollHandle,
    cx: &mut App,
) -> Entity<ScrollBarView> {
    if let Some(bar) = context.tool.scroll_bars.borrow().get(id).cloned() {
        return bar;
    }
    let weak = context.weak.clone();
    let callback: ScrollBarCallback = Rc::new(move |_, cx| {
        let _ = weak.update(cx, |_view, cx| cx.notify());
    });
    let bar_id = format!("scroll-bar-tool-detail-{id}");
    let source = ScrollSource::Handle(handle.clone());
    let bar = cx.new(|_| ScrollBarView::new(source, bar_id, Some(callback)));
    context
        .tool
        .scroll_bars
        .borrow_mut()
        .insert(id.to_string(), bar.clone());
    bar
}

fn cancel_tool_bar(context: &RenderContext, id: &str, cx: &mut App) {
    let existing = context.tool.scroll_bars.borrow().get(id).cloned();
    if let Some(bar) = existing {
        bar.update(cx, |bar, cx| bar.cancel_drag(cx));
    }
}

struct ScrollBoxSpec<'a> {
    id: &'a str,
    aria_label: SharedString,
    focus_key: &'a str,
    overflows: bool,
    tab_stop: bool,
    handle: &'a ScrollHandle,
}

fn render_scroll_box(
    spec: ScrollBoxSpec<'_>,
    body: Div,
    context: &RenderContext,
    cx: &mut App,
) -> AnyElement {
    let shell = detail_shell(spec.id, spec.aria_label.clone(), context);
    if !spec.overflows {
        context.focus.borrow_mut().remove(spec.focus_key);
        cancel_tool_bar(context, spec.id, cx);
        return shell
            .child(
                div()
                    .w_full()
                    .px(px(CONTROL_PADDING_X))
                    .py(px(CONTROL_PADDING_Y))
                    .child(body),
            )
            .into_any_element();
    }
    overflowing_scroll_box(shell, spec, body, context, cx)
}

fn overflowing_scroll_box(
    shell: Stateful<Div>,
    spec: ScrollBoxSpec<'_>,
    body: Div,
    context: &RenderContext,
    cx: &mut App,
) -> AnyElement {
    let bar = ensure_tool_bar(context, spec.id, spec.handle, cx);
    let source = ScrollSource::Handle(spec.handle.clone());
    let key_bar = bar.clone();
    let element = shell
        .h(px(TIMELINE_TOOL_DETAIL_MAX_HEIGHT))
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if handle_scroll_key(&source, &key_bar, event, window, cx) {
                cx.stop_propagation();
            }
        })
        // Stop wheel propagation so an overflowing box does not scroll the timeline list.
        .on_scroll(|_event, _window, cx| cx.stop_propagation())
        .child(
            div()
                .id(format!("timeline-tool-detail-scroll-{}", spec.id))
                .size_full()
                .overflow_y_scroll()
                .track_scroll(spec.handle)
                .px(px(CONTROL_PADDING_X))
                .py(px(CONTROL_PADDING_Y))
                .child(body),
        )
        .child(bar);
    if spec.tab_stop {
        let focus = ensure_focus_in(&context.focus, spec.focus_key, cx);
        apply_control_look(
            element,
            Some(&focus),
            ControlLook::scroll_box(context.theme.palette, context.focus_origin),
        )
        .into_any_element()
    } else {
        context.focus.borrow_mut().remove(spec.focus_key);
        element.into_any_element()
    }
}

fn planned_or_plain_detail(
    row: &ToolRow,
    detail: Option<&ToolDetail>,
    context: &RenderContext,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let id = row.item_id.as_str();
    let handle = scroll_handle(context, id);
    let width = detail_content_width(context);
    let diff_items = if has_file_change_diffs(row) {
        build_diff_displays(&row.changed_files, &context.theme)
    } else {
        Vec::new()
    };
    let has_diff_controls = !diff_items.is_empty();
    let overflows = detail_overflows(context, window, id, detail, &diff_items, width);
    let body = detail_body(id, detail, diff_items, context, cx);
    let focus_key = format!("tool-detail:{id}");
    let spec = ScrollBoxSpec {
        id,
        aria_label: SharedString::from(row.label.clone()),
        focus_key: &focus_key,
        overflows,
        tab_stop: overflows && !has_diff_controls,
        handle: &handle,
    };
    render_scroll_box(spec, body, context, cx)
}

fn detail_overflows(
    context: &RenderContext,
    window: &Window,
    id: &str,
    detail: Option<&ToolDetail>,
    diff_items: &[(String, ApprovalDisplay)],
    width: f32,
) -> bool {
    let detail_h = detail.map_or(0.0, |content| {
        cached_detail_height(context, window, id, content, width)
    });
    let diff_h = changed_files_block_height(window, diff_items, width);
    let gap = if detail.is_some() && !diff_items.is_empty() {
        TIMELINE_TEXT_LINE_HEIGHT
    } else {
        0.0
    };
    detail_h + gap + diff_h > TIMELINE_TOOL_DETAIL_MAX_HEIGHT
}

fn detail_body(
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

fn build_diff_displays(paths: &[String], theme: &Theme) -> Vec<(String, ApprovalDisplay)> {
    paths
        .iter()
        .map(|path| {
            let parsed = ApprovalText::parse(path);
            let display = approval_display(&parsed, theme);
            (path.clone(), display)
        })
        .collect()
}

fn changed_files_block_height(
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

fn changed_files_block(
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
    div()
        .id(button_id.clone())
        .debug_selector(move || selector_id.clone())
        .accessibility_id(button_id)
        .role(Role::Button)
        .aria_label(aria_label)
        .track_focus(&handle)
        .tab_stop(true)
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
        })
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

fn detail_section(section: &DetailSection) -> Div {
    let mut block = div().flex().flex_col();
    if let Some(label) = &section.label {
        block = block.child(div().child(SharedString::from(label.clone())));
    }
    let mut text = div().child(SharedString::from(section.text.clone()));
    if section.code {
        text = text.font(code_font());
    }
    block.child(text)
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
                measured_text_height_in_font(window, text, width, &code_font())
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

fn reasoning_detail(row: &ToolRow, context: &RenderContext, cx: &mut App) -> AnyElement {
    let id = row.item_id.as_str();
    let handle = scroll_handle(context, id);
    let overflows = handle.max_offset().y > px(0.0)
        || context
            .tool
            .reasoning_overflow
            .borrow()
            .get(id)
            .copied()
            .unwrap_or(false);
    let view = context.tool.reasoning.get(id).cloned();
    let has_controls = view
        .as_ref()
        .is_some_and(|entity| entity.read(cx).has_interactive_controls());
    let text_selector = format!("timeline-tool-detail-text-{id}");
    let mut body = div().debug_selector(move || text_selector.clone()).w_full();
    if let Some(view) = view {
        body = body.child(view);
    }
    let focus_key = format!("thought-detail:{id}");
    let observe_handle = handle.clone();
    let observe_weak = context.weak.clone();
    let observe_id = id.to_string();
    let scroll_inner = div()
        .id(format!("timeline-tool-detail-scroll-{id}"))
        .w_full()
        .max_h(px(TIMELINE_TOOL_DETAIL_MAX_HEIGHT))
        .overflow_y_scroll()
        .track_scroll(&handle)
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .child(body);
    let scroll_wrap =
        div()
            .w_full()
            .child(scroll_inner)
            .on_children_prepainted(move |_bounds, window, cx| {
                let next = observe_handle.max_offset().y > px(0.0);
                let weak = observe_weak.clone();
                let item_id = observe_id.clone();
                window.defer(cx, move |_window, cx| {
                    let _ = weak.update(cx, |view, cx| {
                        view.set_reasoning_overflow(&item_id, next, cx);
                    });
                });
            });
    let shell = detail_shell(id, SharedString::from(texts::KIND_REASONING), context)
        .max_h(px(TIMELINE_TOOL_DETAIL_MAX_HEIGHT))
        .child(scroll_wrap);
    if !overflows {
        context.focus.borrow_mut().remove(&focus_key);
        cancel_tool_bar(context, id, cx);
        return shell.into_any_element();
    }
    let bar = ensure_tool_bar(context, id, &handle, cx);
    let source = ScrollSource::Handle(handle);
    let key_bar = bar.clone();
    let element = shell
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if handle_scroll_key(&source, &key_bar, event, window, cx) {
                cx.stop_propagation();
            }
        })
        .on_scroll(|_event, _window, cx| cx.stop_propagation())
        .child(bar);
    if !has_controls {
        let focus = ensure_focus_in(&context.focus, &focus_key, cx);
        apply_control_look(
            element,
            Some(&focus),
            ControlLook::scroll_box(context.theme.palette, context.focus_origin),
        )
        .into_any_element()
    } else {
        context.focus.borrow_mut().remove(&focus_key);
        element.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b16_running_mark_is_words_for_a_screen_reader_and_ids_use_a_prefix() {
        let row = ToolRow {
            item_id: "item-1".to_string(),
            run_id: Some("r1".to_string()),
            kind: ToolRowKind::Command,
            icon: texts::ICON_COMMAND,
            label: "cargo test".to_string(),
            state_mark: Some(ToolStateMark::Running),
            has_detail: true,
            time: None,
            text: None,
            changed_files: Vec::new(),
            item_status: Some("running".to_string()),
            thought: None,
            plan_open: false,
        };
        assert!(row_aria_label_for(&row, &row.label).contains(texts::STATE_RUNNING));
    }

    #[test]
    fn b76_h9_open_thought_row_keeps_the_kind_label() {
        let row = ToolRow {
            item_id: "r1".to_string(),
            run_id: Some("r1".to_string()),
            kind: ToolRowKind::Reasoning,
            icon: texts::ICON_REASONING,
            label: "First sentence.".to_string(),
            state_mark: Some(ToolStateMark::Running),
            has_detail: true,
            time: None,
            text: None,
            changed_files: Vec::new(),
            item_status: Some("completed".to_string()),
            thought: None,
            plan_open: false,
        };
        assert_eq!(display_label(&row, false), "First sentence.");
        assert_eq!(display_label(&row, true), texts::KIND_REASONING);
        assert!(row_aria_label_for(&row, &row.label).contains("First sentence."));
    }
}
