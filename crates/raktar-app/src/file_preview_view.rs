//! GPUI view for the file preview of spec 16 B17 to B23.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Div, FocusHandle, Font, InteractiveElement, IntoElement,
    KeyDownEvent, ListAlignment, ListHorizontalSizingBehavior, ListOffset, ListState, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Point, Role, ScrollStrategy, Stateful,
    StatefulInteractiveElement, Styled, Toggled, UniformListScrollHandle, Window, div, list, point,
    px, rgb, uniform_list,
};

use crate::a11y_label::as_accessible_label;
use crate::code_tokenizer::CodeLanguage;
use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::file_preview_geometry::VisiblePreviewLayouts;
use crate::file_preview_model::{
    FilePreviewError, FilePreviewTab, FilePreviewText, effective_marked_line, language_for_path,
    visible_text_lines,
};
use crate::file_preview_rows::{
    RowRenderContext, preview_pointer_watcher, render_line_row, render_line_rows,
};
use crate::file_preview_selection::{FilePreviewSelection, PreviewPoint, drag_scroll_delta};
use crate::file_preview_texts;
use crate::theme::{
    self, CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, Theme,
};

pub const FILE_PREVIEW_ID: &str = "file-preview";
pub const FILE_PREVIEW_LOADING_ID: &str = "file-preview-loading";
pub const FILE_PREVIEW_EMPTY_ID: &str = "file-preview-empty";
pub const FILE_PREVIEW_ERROR_ID: &str = "file-preview-error";
pub const FILE_PREVIEW_LIMIT_ID: &str = "file-preview-limit";
pub const FILE_PREVIEW_LINES_ID: &str = "file-preview-lines";
const FILE_PREVIEW_LIST_ID: &str = "file-preview-lines-list";
pub const FILE_PREVIEW_WRAP_ID: &str = "file-preview-wrap";
pub const FILE_PREVIEW_COPY_ID: &str = "file-preview-copy";
pub const FILE_PREVIEW_REASON_ID: &str = "file-preview-reason";
pub const FILE_PREVIEW_MARKED_LINE_ID: &str = "file-preview-marked-line";
pub const FILE_PREVIEW_LAST_LINE_ID: &str = "file-preview-last-line";
pub const FILE_PREVIEW_LINE_TEXT_ID: &str = "file-preview-line-text";
pub const FILE_PREVIEW_LINE_NUMBER_ID: &str = "file-preview-line-number";

pub(crate) const FILE_PREVIEW_LINE_HEIGHT: f32 = 18.0;
const FILE_PREVIEW_ERROR_PADDING: f32 = 12.0;
const FILE_PREVIEW_TARGET_CENTER_ROWS: usize = 10;
const FILE_PREVIEW_OVERDRAW: f32 = 80.0;
const FILE_PREVIEW_TARGET_FRAMES_LIMIT: u8 = 8;
const FILE_PREVIEW_TARGET_TOLERANCE: f32 = 1.0;
const FILE_PREVIEW_SCROLL_EPSILON: f32 = 0.5;
const ZERO_SCROLL_DELTA: f32 = 0.0;
const ZERO_SCROLL_OFFSET: f32 = 0.0;
const LIST_VIEWPORT_CHILD_INDEX: usize = 1;

#[derive(Clone, Copy)]
struct ScrollSnapshot {
    top: ListOffset,
    item_y: f32,
}

#[derive(Clone, Copy)]
struct PendingTarget {
    index: usize,
    frames: u8,
    last_scroll: Option<ScrollSnapshot>,
}

/// Click closure of one preview control.
pub type PreviewClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
/// Selection press on a resolved line point.
pub type PreviewPointPress = Rc<dyn Fn(PreviewPoint, usize, bool, &mut Window, &mut App)>;
/// Selection press on a window position inside the preview lines area.
pub type PreviewPositionPress = Rc<dyn Fn(Point<Pixels>, usize, bool, &mut Window, &mut App)>;
/// Pointer move callback during active preview selection drag.
pub type PreviewPointerMove = Rc<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;
/// Unit callback for preview selection lifecycle events.
pub type PreviewUnitAction = Rc<dyn Fn(&mut Window, &mut App)>;
/// Copy-selection callback returning true when text was copied.
pub type PreviewBoolAction = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

pub fn preview_line_font(cx: &App) -> Font {
    theme::code_font(cx)
}

#[derive(Clone)]
pub struct FilePreviewLists {
    wrapped: ListState,
    plain: UniformListScrollHandle,
    pending_target: Rc<Cell<Option<PendingTarget>>>,
    visible: Rc<RefCell<VisiblePreviewLayouts>>,
    synced_read: u64,
    synced_lines: usize,
    synced_wrap: bool,
}

impl FilePreviewLists {
    pub fn new() -> Self {
        Self {
            wrapped: ListState::new(0, ListAlignment::Top, px(FILE_PREVIEW_OVERDRAW)),
            plain: UniformListScrollHandle::new(),
            pending_target: Rc::new(Cell::new(None)),
            visible: Rc::new(RefCell::new(VisiblePreviewLayouts::default())),
            synced_read: 0,
            synced_lines: 0,
            synced_wrap: true,
        }
    }

    pub(crate) fn visible_layouts(&self) -> &Rc<RefCell<VisiblePreviewLayouts>> {
        &self.visible
    }

    pub(crate) fn cancel_pending_target(&self) {
        self.pending_target.set(None);
    }

    pub(crate) fn scroll_vertical(&self, wrap_on: bool, delta: f32) -> bool {
        if !delta.is_finite() || delta == ZERO_SCROLL_DELTA {
            return false;
        }
        if wrap_on {
            self.wrapped.scroll_by(px(delta));
            true
        } else {
            let base = &self.plain.0.borrow().base_handle;
            let current = base.offset();
            let max_y = base.max_offset().y.as_f32().max(ZERO_SCROLL_OFFSET);
            let current_offset = (-current.y.as_f32()).clamp(ZERO_SCROLL_OFFSET, max_y);
            let next_offset = (current_offset + delta).clamp(ZERO_SCROLL_OFFSET, max_y);
            if (next_offset - current_offset).abs() <= FILE_PREVIEW_SCROLL_EPSILON {
                return false;
            }
            base.set_offset(point(current.x, px(-next_offset)));
            true
        }
    }

    pub fn sync(&mut self, wrap_on: bool, line_count: usize, read_number: u64) {
        if wrap_on != self.synced_wrap || line_count != self.synced_lines {
            if wrap_on {
                self.wrapped
                    .reset_with_uniform_height(line_count, px(FILE_PREVIEW_LINE_HEIGHT));
            }
            self.synced_wrap = wrap_on;
            self.synced_lines = line_count;
        } else if wrap_on && read_number != self.synced_read {
            self.wrapped.remeasure();
        }
        self.synced_read = read_number;
    }

    pub fn scroll_to_line(&self, wrap_on: bool, marked_line: u32, line_count: usize) {
        let index = usize::try_from(marked_line.saturating_sub(1))
            .unwrap_or(0)
            .min(line_count.saturating_sub(1));
        if wrap_on {
            self.wrapped.scroll_to(ListOffset {
                item_ix: index.saturating_sub(FILE_PREVIEW_TARGET_CENTER_ROWS),
                offset_in_item: px(0.0),
            });
            self.pending_target.set(Some(PendingTarget {
                index,
                frames: 0,
                last_scroll: None,
            }));
        } else {
            self.pending_target.set(None);
            self.plain
                .scroll_to_item_strict(index, ScrollStrategy::Center);
        }
    }
}

impl Default for FilePreviewLists {
    fn default() -> Self {
        Self::new()
    }
}

/// Closures and handles owned by the work panel runtime for one preview tab.
#[derive(Clone)]
pub struct FilePreviewHandlers {
    pub wrap_click: PreviewClick,
    pub copy_click: PreviewClick,
    pub wrap_focus: FocusHandle,
    pub copy_focus: FocusHandle,
    pub text_focus: FocusHandle,
    pub lists: FilePreviewLists,
    pub on_line_mouse_down: PreviewPointPress,
    pub on_area_mouse_down: PreviewPositionPress,
    pub on_drag_move: PreviewPointerMove,
    pub on_drag_end: PreviewUnitAction,
    pub on_prepainted: PreviewUnitAction,
    pub on_copy_selection: PreviewBoolAction,
    pub on_select_all: PreviewUnitAction,
}

pub fn render_file_preview(
    theme: &Theme,
    origin: FocusOrigin,
    file_path: &str,
    line_target: Option<u32>,
    preview: &FilePreviewTab,
    handlers: &FilePreviewHandlers,
) -> AnyElement {
    let content = if let Some(error) = &preview.error {
        render_error(theme, error)
    } else if preview.text.is_some() {
        render_loaded(theme, origin, file_path, line_target, preview, handlers)
    } else {
        render_loading(theme)
    };
    let copy_selection = handlers.on_copy_selection.clone();
    let select_all = handlers.on_select_all.clone();
    div()
        .id(FILE_PREVIEW_ID)
        .debug_selector(|| FILE_PREVIEW_ID.to_string())
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            handle_preview_key_down(event, &copy_selection, &select_all, window, cx);
        })
        .flex()
        .flex_col()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .gap(px(CONTENT_GAP))
        .child(content)
        .into_any_element()
}

fn handle_preview_key_down(
    event: &KeyDownEvent,
    copy_selection: &PreviewBoolAction,
    select_all: &PreviewUnitAction,
    window: &mut Window,
    cx: &mut App,
) {
    let modifiers = event.keystroke.modifiers;
    let other_primary = if cfg!(target_os = "macos") {
        modifiers.control
    } else {
        modifiers.platform
    };
    if !modifiers.secondary(cx)
        || other_primary
        || modifiers.alt
        || modifiers.shift
        || modifiers.function
    {
        return;
    }
    if event.keystroke.key.eq_ignore_ascii_case("c") {
        if copy_selection(window, cx) {
            cx.stop_propagation();
        }
    } else if event.keystroke.key.eq_ignore_ascii_case("a") {
        select_all(window, cx);
        cx.stop_propagation();
    }
}

fn render_loading(theme: &Theme) -> AnyElement {
    as_accessible_label(
        div()
            .id(FILE_PREVIEW_LOADING_ID)
            .debug_selector(|| FILE_PREVIEW_LOADING_ID.to_string()),
        file_preview_texts::LOADING_TEXT,
    )
    .flex()
    .flex_1()
    .w_full()
    .min_h(px(0.0))
    .items_center()
    .justify_center()
    .text_size(px(TEXT_SIZE_BODY))
    .text_color(rgb(theme.palette.muted_foreground))
    .child(file_preview_texts::LOADING_TEXT)
    .into_any_element()
}

fn render_error(theme: &Theme, error: &FilePreviewError) -> AnyElement {
    let reason = file_preview_texts::reason_text(&error.reason);
    let reason_label = reason.clone();
    let mut details = as_accessible_label(
        div()
            .id(FILE_PREVIEW_ERROR_ID)
            .debug_selector(|| FILE_PREVIEW_ERROR_ID.to_string()),
        file_preview_texts::ERROR_ARIA_LABEL,
    )
    .flex()
    .flex_col()
    .flex_1()
    .w_full()
    .min_h(px(0.0))
    .gap(px(CONTENT_GAP))
    .p(px(FILE_PREVIEW_ERROR_PADDING))
    .text_size(px(TEXT_SIZE_BODY))
    .text_color(rgb(theme.palette.foreground))
    .child(
        as_accessible_label(
            div()
                .id(FILE_PREVIEW_REASON_ID)
                .debug_selector(|| FILE_PREVIEW_REASON_ID.to_string()),
            reason_label,
        )
        .child(reason),
    );
    if error.shows_attempted_path() {
        let text = file_preview_texts::attempted_path_text(&error.attempted_path);
        let label = text.clone();
        details = details
            .child(as_accessible_label(div().id("file-preview-attempted"), label).child(text));
    }
    if let Some(folder) = error.folder_path.as_deref() {
        let text = file_preview_texts::folder_path_text(folder);
        let label = text.clone();
        details =
            details.child(as_accessible_label(div().id("file-preview-folder"), label).child(text));
    }
    if let Some(resolved) = error.resolved_path.as_deref() {
        let text = file_preview_texts::resolved_path_text(resolved);
        let label = text.clone();
        details = details
            .child(as_accessible_label(div().id("file-preview-resolved"), label).child(text));
    }
    details.into_any_element()
}

fn render_loaded(
    theme: &Theme,
    origin: FocusOrigin,
    file_path: &str,
    line_target: Option<u32>,
    preview: &FilePreviewTab,
    handlers: &FilePreviewHandlers,
) -> AnyElement {
    let Some(text) = preview.text.as_ref() else {
        return render_loading(theme);
    };
    let toolbar = render_toolbar(theme, origin, preview, handlers);
    let mut body = div()
        .flex()
        .flex_col()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .gap(px(CONTENT_GAP))
        .child(toolbar);
    if preview.is_truncated() {
        body = body.child(
            as_accessible_label(
                div()
                    .id(FILE_PREVIEW_LIMIT_ID)
                    .debug_selector(|| FILE_PREVIEW_LIMIT_ID.to_string()),
                file_preview_texts::LIMIT_NOTICE_TEXT,
            )
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.muted_foreground))
            .child(file_preview_texts::LIMIT_NOTICE_TEXT),
        );
    }
    if text.contents.is_empty() {
        return body
            .child(
                as_accessible_label(
                    div()
                        .id(FILE_PREVIEW_EMPTY_ID)
                        .debug_selector(|| FILE_PREVIEW_EMPTY_ID.to_string()),
                    file_preview_texts::EMPTY_FILE_TEXT,
                )
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_size(px(TEXT_SIZE_BODY))
                .text_color(rgb(theme.palette.muted_foreground))
                .child(file_preview_texts::EMPTY_FILE_TEXT),
            )
            .into_any_element();
    }
    let lines = render_lines(theme, file_path, line_target, preview, text, handlers);
    body.child(lines).into_any_element()
}

fn render_toolbar(
    theme: &Theme,
    origin: FocusOrigin,
    preview: &FilePreviewTab,
    handlers: &FilePreviewHandlers,
) -> Div {
    let mut buttons = div().flex().flex_row().items_center().gap(px(CONTENT_GAP));
    let look = ControlLook::button(theme.palette, origin, true);
    let wrap_click = handlers.wrap_click.clone();
    buttons = buttons.child(control_button(
        look.clone(),
        FILE_PREVIEW_WRAP_ID,
        &handlers.wrap_focus,
        file_preview_texts::WRAP_TOGGLE_LABEL,
        file_preview_texts::wrap_label(preview.wrap_on),
        Some(preview.wrap_on),
        move |event, window, cx| wrap_click(event, window, cx),
    ));
    if preview.is_copy_visible() {
        let copy_click = handlers.copy_click.clone();
        buttons = buttons.child(control_button(
            look,
            FILE_PREVIEW_COPY_ID,
            &handlers.copy_focus,
            file_preview_texts::copy_control_label(preview.copied),
            file_preview_texts::copy_label(preview.copied),
            None,
            move |event, window, cx| copy_click(event, window, cx),
        ));
    }
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .flex_none()
        .w_full()
        .child(buttons)
}

fn control_button(
    look: ControlLook,
    id: &'static str,
    focus: &FocusHandle,
    aria_label: &'static str,
    visible: &'static str,
    toggled: Option<bool>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut button = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(aria_label)
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(look.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(look.palette.foreground))
        .on_click(on_click)
        .child(visible);
    if let Some(value) = toggled {
        button = button.aria_toggled(Toggled::from(value));
    }
    apply_control_look(button, Some(focus), look)
}

fn render_lines(
    theme: &Theme,
    file_path: &str,
    line_target: Option<u32>,
    preview: &FilePreviewTab,
    text: &FilePreviewText,
    handlers: &FilePreviewHandlers,
) -> AnyElement {
    let total_lines = text.line_count();
    let marked = effective_marked_line(line_target, total_lines);
    let language = language_for_path(file_path);
    let body = if preview.wrap_on {
        render_wrapped_lines(
            theme,
            text,
            language,
            marked,
            total_lines,
            preview.selection,
            handlers,
        )
    } else {
        render_plain_lines(
            theme,
            text,
            language,
            marked,
            total_lines,
            preview.selection,
            handlers,
        )
    };
    wrap_preview_lines_area(file_path, total_lines, body, handlers)
}

fn wrap_preview_lines_area(
    file_path: &str,
    total_lines: usize,
    body: AnyElement,
    handlers: &FilePreviewHandlers,
) -> AnyElement {
    let area_down = handlers.on_area_mouse_down.clone();
    let inner = build_preview_lines_inner(total_lines, body, handlers);
    div()
        .id(FILE_PREVIEW_LINES_ID)
        .debug_selector(|| FILE_PREVIEW_LINES_ID.to_string())
        .role(Role::Code)
        .aria_label(file_path.to_string())
        .track_focus(&handlers.text_focus)
        .flex()
        .flex_col()
        .flex_1()
        .w_full()
        .min_h(px(ZERO_SCROLL_OFFSET))
        .on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| {
                area_down(
                    event.position,
                    event.click_count,
                    event.modifiers.shift,
                    window,
                    cx,
                );
                cx.stop_propagation();
            },
        )
        .child(inner)
        .into_any_element()
}

fn build_preview_lines_inner(
    total_lines: usize,
    body: AnyElement,
    handlers: &FilePreviewHandlers,
) -> Div {
    let watcher = preview_pointer_watcher(handlers);
    let prepaint_layouts = handlers.lists.visible_layouts().clone();
    let on_prepainted = handlers.on_prepainted.clone();
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .w_full()
        .min_h(px(ZERO_SCROLL_OFFSET))
        .on_children_prepainted(move |bounds, window, _cx| {
            if finish_lines_prepaint(&prepaint_layouts, &bounds, total_lines) {
                let clear_pending = prepaint_layouts.clone();
                let step = on_prepainted.clone();
                window.on_next_frame(move |window, cx| {
                    clear_pending.borrow_mut().set_drag_frame_pending(false);
                    step(window, cx);
                });
            }
        })
        .child(watcher)
        .child(body)
}

fn finish_lines_prepaint(
    prepaint_layouts: &Rc<RefCell<VisiblePreviewLayouts>>,
    bounds: &[Bounds<Pixels>],
    total_lines: usize,
) -> bool {
    let mut layouts = prepaint_layouts.borrow_mut();
    if let Some(&viewport) = bounds.get(LIST_VIEWPORT_CHILD_INDEX) {
        layouts.set_viewport(viewport);
    }
    layouts.sort_lines();
    let keep_scrolling = layouts.drag_pointer().is_some_and(|position| {
        layouts.viewport().is_some_and(|viewport| {
            let delta = drag_scroll_delta(
                position.y.as_f32(),
                viewport.origin.y.as_f32(),
                viewport.bottom().as_f32(),
            );
            delta != ZERO_SCROLL_DELTA && layouts.can_scroll_vertical(delta, total_lines)
        })
    });
    let needs_sync = layouts.take_needs_post_scroll_sync();
    let should_schedule = (keep_scrolling || needs_sync) && !layouts.drag_frame_pending();
    if should_schedule {
        layouts.set_drag_frame_pending(true);
    }
    should_schedule
}

#[allow(clippy::too_many_arguments)]
fn render_wrapped_lines(
    theme: &Theme,
    text: &FilePreviewText,
    language: CodeLanguage,
    marked: Option<u32>,
    total_lines: usize,
    selection: FilePreviewSelection,
    handlers: &FilePreviewHandlers,
) -> AnyElement {
    let state = handlers.lists.wrapped.clone();
    let check_state = state.clone();
    let pending_target = handlers.lists.pending_target.clone();
    let check_target = pending_target.clone();
    let text_rows = text.clone();
    let visible = handlers.lists.visible_layouts().clone();
    let on_line_down = handlers.on_line_mouse_down.clone();
    let theme = *theme;
    let body = list(state, move |index, _window, cx| {
        let line = visible_text_lines(language, &text_rows, index, 1, marked)
            .into_iter()
            .next();
        match line {
            Some(line) => {
                let row_ctx = RowRenderContext {
                    theme: &theme,
                    code_font: preview_line_font(cx),
                    text: &text_rows,
                    wrap_on: true,
                    total_lines,
                    selection,
                    visible: &visible,
                    on_line_down: &on_line_down,
                };
                render_line_row(&row_ctx, &line)
            }
            None => div().into_any_element(),
        }
    })
    .flex_1()
    .w_full()
    .into_any_element();
    attach_pending_target_watcher(body, check_state, pending_target, check_target)
}

fn attach_pending_target_watcher(
    body: AnyElement,
    check_state: ListState,
    pending_target: Rc<Cell<Option<PendingTarget>>>,
    check_target: Rc<Cell<Option<PendingTarget>>>,
) -> AnyElement {
    let wrapper = div().flex().flex_col().flex_1().w_full().min_h(px(0.0));
    let wrapper = if pending_target.get().is_some() {
        wrapper.on_children_prepainted(move |_bounds, window, _cx| {
            let Some(mut target) = check_target.get() else {
                return;
            };
            let done = advance_pending_target(&check_state, &mut target, window);
            if done {
                check_target.set(None);
            } else {
                check_target.set(Some(target));
            }
        })
    } else {
        wrapper
    };
    wrapper.child(body).into_any_element()
}

fn advance_pending_target(
    state: &ListState,
    target: &mut PendingTarget,
    window: &mut Window,
) -> bool {
    if target.frames >= FILE_PREVIEW_TARGET_FRAMES_LIMIT {
        return true;
    }
    if settle_target_center(state, target) {
        return true;
    }
    target.frames = target.frames.saturating_add(1);
    window.request_animation_frame();
    false
}

fn settle_target_center(state: &ListState, target: &mut PendingTarget) -> bool {
    let viewport = state.viewport_bounds();
    let Some(bounds) = state.bounds_for_item(target.index) else {
        target.last_scroll = None;
        state.scroll_to(ListOffset {
            item_ix: target.index,
            offset_in_item: px(0.0),
        });
        return false;
    };
    let offset = target_scroll_offset(viewport, bounds);
    if offset.abs() <= FILE_PREVIEW_TARGET_TOLERANCE {
        return true;
    }
    let current = ScrollSnapshot {
        top: state.logical_scroll_top(),
        item_y: bounds.origin.y.as_f32() - viewport.origin.y.as_f32(),
    };
    if target
        .last_scroll
        .is_some_and(|previous| scroll_unchanged(previous, current))
    {
        return true;
    }
    target.last_scroll = Some(current);
    state.scroll_by(px(offset));
    false
}

fn target_scroll_offset(viewport: Bounds<Pixels>, bounds: Bounds<Pixels>) -> f32 {
    let view_height = viewport.size.height.as_f32();
    let line_height = bounds.size.height.as_f32();
    if line_height >= view_height {
        bounds.origin.y.as_f32() - viewport.origin.y.as_f32()
    } else {
        let line_middle = bounds.origin.y.as_f32() + line_height / 2.0;
        let view_middle = viewport.origin.y.as_f32() + view_height / 2.0;
        line_middle - view_middle
    }
}

fn scroll_unchanged(previous: ScrollSnapshot, current: ScrollSnapshot) -> bool {
    previous.top.item_ix == current.top.item_ix
        && (previous.top.offset_in_item.as_f32() - current.top.offset_in_item.as_f32()).abs()
            <= FILE_PREVIEW_TARGET_TOLERANCE
        && (previous.item_y - current.item_y).abs() <= FILE_PREVIEW_TARGET_TOLERANCE
}

#[allow(clippy::too_many_arguments)]
fn render_plain_lines(
    theme: &Theme,
    text: &FilePreviewText,
    language: CodeLanguage,
    marked: Option<u32>,
    total_lines: usize,
    selection: FilePreviewSelection,
    handlers: &FilePreviewHandlers,
) -> AnyElement {
    let handle = handlers.lists.plain.clone();
    let text_rows = text.clone();
    let visible = handlers.lists.visible_layouts().clone();
    let on_line_down = handlers.on_line_mouse_down.clone();
    let theme = *theme;
    let longest_line = text.longest_line_index();
    uniform_list(
        FILE_PREVIEW_LIST_ID,
        total_lines,
        move |range, _window, cx| {
            let lines = visible_text_lines(language, &text_rows, range.start, range.len(), marked);
            let row_ctx = RowRenderContext {
                theme: &theme,
                code_font: preview_line_font(cx),
                text: &text_rows,
                wrap_on: false,
                total_lines,
                selection,
                visible: &visible,
                on_line_down: &on_line_down,
            };
            render_line_rows(&row_ctx, &lines)
        },
    )
    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
    .with_width_from_item(longest_line)
    .track_scroll(&handle)
    .h_full()
    .w_full()
    .into_any_element()
}
