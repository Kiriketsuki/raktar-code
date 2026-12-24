//! GPUI view for the file preview of spec 16 B17 to B23.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Div, FocusHandle, Font, HighlightStyle,
    InteractiveElement, IntoElement, ListAlignment, ListHorizontalSizingBehavior, ListOffset,
    ListState, ParentElement, Pixels, Role, ScrollStrategy, SharedString, Stateful,
    StatefulInteractiveElement, Styled, StyledText, Toggled, UniformListScrollHandle, Window, div,
    list, px, rgb, uniform_list,
};

use crate::code_tokenizer::CodeLanguage;
use crate::control_look::{ControlLook, apply_control_look, apply_selectable_text_cursor};
use crate::control_look_rule::FocusOrigin;
use crate::file_preview_model::{
    FilePreviewError, FilePreviewTab, FilePreviewText, PreviewLine, effective_marked_line,
    language_for_path, visible_text_lines,
};
use crate::file_preview_texts;
use crate::theme::{
    self, CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, Theme, code_color,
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

const FILE_PREVIEW_LINE_HEIGHT: f32 = 18.0;
const FILE_PREVIEW_LINE_NUMBER_WIDTH: f32 = 40.0;
const FILE_PREVIEW_GUTTER_GAP: f32 = 12.0;
const FILE_PREVIEW_ERROR_PADDING: f32 = 12.0;
const FILE_PREVIEW_TARGET_CENTER_ROWS: usize = 10;
const FILE_PREVIEW_OVERDRAW: f32 = 80.0;
const FILE_PREVIEW_TARGET_FRAMES_LIMIT: u8 = 8;
const FILE_PREVIEW_TARGET_TOLERANCE: f32 = 1.0;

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

pub fn preview_line_font() -> Font {
    theme::code_font()
}

#[derive(Clone)]
pub struct FilePreviewLists {
    wrapped: ListState,
    plain: UniformListScrollHandle,
    pending_target: Rc<Cell<Option<PendingTarget>>>,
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
            synced_read: 0,
            synced_lines: 0,
            synced_wrap: true,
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
    pub lists: FilePreviewLists,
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
    div()
        .id(FILE_PREVIEW_ID)
        .debug_selector(|| FILE_PREVIEW_ID.to_string())
        .flex()
        .flex_col()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .gap(px(CONTENT_GAP))
        .child(content)
        .into_any_element()
}

fn render_loading(theme: &Theme) -> AnyElement {
    div()
        .id(FILE_PREVIEW_LOADING_ID)
        .debug_selector(|| FILE_PREVIEW_LOADING_ID.to_string())
        .role(Role::Label)
        .aria_label(file_preview_texts::LOADING_TEXT)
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
    let mut details = div()
        .id(FILE_PREVIEW_ERROR_ID)
        .debug_selector(|| FILE_PREVIEW_ERROR_ID.to_string())
        .role(Role::Label)
        .aria_label(file_preview_texts::ERROR_ARIA_LABEL)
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
            div()
                .id(FILE_PREVIEW_REASON_ID)
                .debug_selector(|| FILE_PREVIEW_REASON_ID.to_string())
                .role(Role::Label)
                .aria_label(reason_label)
                .child(reason),
        );
    if error.shows_attempted_path() {
        let text = file_preview_texts::attempted_path_text(&error.attempted_path);
        let label = text.clone();
        details = details.child(
            div()
                .id("file-preview-attempted")
                .role(Role::Label)
                .aria_label(label)
                .child(text),
        );
    }
    if let Some(folder) = error.folder_path.as_deref() {
        let text = file_preview_texts::folder_path_text(folder);
        let label = text.clone();
        details = details.child(
            div()
                .id("file-preview-folder")
                .role(Role::Label)
                .aria_label(label)
                .child(text),
        );
    }
    if let Some(resolved) = error.resolved_path.as_deref() {
        let text = file_preview_texts::resolved_path_text(resolved);
        let label = text.clone();
        details = details.child(
            div()
                .id("file-preview-resolved")
                .role(Role::Label)
                .aria_label(label)
                .child(text),
        );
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
            div()
                .id(FILE_PREVIEW_LIMIT_ID)
                .debug_selector(|| FILE_PREVIEW_LIMIT_ID.to_string())
                .role(Role::Label)
                .aria_label(file_preview_texts::LIMIT_NOTICE_TEXT)
                .text_size(px(TEXT_SIZE_BODY))
                .text_color(rgb(theme.palette.muted_foreground))
                .child(file_preview_texts::LIMIT_NOTICE_TEXT),
        );
    }
    if text.contents.is_empty() {
        return body
            .child(
                div()
                    .id(FILE_PREVIEW_EMPTY_ID)
                    .debug_selector(|| FILE_PREVIEW_EMPTY_ID.to_string())
                    .role(Role::Label)
                    .aria_label(file_preview_texts::EMPTY_FILE_TEXT)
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
        render_wrapped_lines(theme, text, language, marked, total_lines, handlers)
    } else {
        render_plain_lines(theme, text, language, marked, total_lines, handlers)
    };
    div()
        .id(FILE_PREVIEW_LINES_ID)
        .debug_selector(|| FILE_PREVIEW_LINES_ID.to_string())
        .role(Role::Code)
        .aria_label(file_path.to_string())
        .flex()
        .flex_col()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .child(body)
        .into_any_element()
}

fn render_wrapped_lines(
    theme: &Theme,
    text: &FilePreviewText,
    language: CodeLanguage,
    marked: Option<u32>,
    total_lines: usize,
    handlers: &FilePreviewHandlers,
) -> AnyElement {
    let state = handlers.lists.wrapped.clone();
    let check_state = state.clone();
    let pending_target = handlers.lists.pending_target.clone();
    let check_target = pending_target.clone();
    let text_rows = text.clone();
    let theme = *theme;
    let body = list(state, move |index, _window, _cx| {
        let line = visible_text_lines(language, &text_rows, index, 1, marked)
            .into_iter()
            .next();
        match line {
            Some(line) => render_line_row(&theme, &line, true, total_lines),
            None => div().into_any_element(),
        }
    })
    .flex_1()
    .w_full()
    .into_any_element();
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

fn render_plain_lines(
    theme: &Theme,
    text: &FilePreviewText,
    language: CodeLanguage,
    marked: Option<u32>,
    total_lines: usize,
    handlers: &FilePreviewHandlers,
) -> AnyElement {
    let handle = handlers.lists.plain.clone();
    let text_rows = text.clone();
    let theme = *theme;
    let longest_line = text.longest_line_index();
    uniform_list(
        FILE_PREVIEW_LIST_ID,
        total_lines,
        move |range, _window, _cx| {
            let lines = visible_text_lines(language, &text_rows, range.start, range.len(), marked);
            render_line_rows(&theme, &lines, false, total_lines)
        },
    )
    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
    .with_width_from_item(longest_line)
    .track_scroll(&handle)
    .h_full()
    .w_full()
    .into_any_element()
}

fn render_line_rows(
    theme: &Theme,
    lines: &[PreviewLine],
    wrap_on: bool,
    total_lines: usize,
) -> Vec<AnyElement> {
    lines
        .iter()
        .map(|line| render_line_row(theme, line, wrap_on, total_lines))
        .collect()
}

fn render_line_row(
    theme: &Theme,
    line: &PreviewLine,
    wrap_on: bool,
    total_lines: usize,
) -> AnyElement {
    let palette = theme.palette;
    let mut text = String::new();
    let mut highlights = Vec::new();
    for token in &line.tokens {
        let start = text.len();
        text.push_str(&token.text);
        let end = text.len();
        highlights.push((
            start..end,
            HighlightStyle {
                color: Some(rgb(code_color(palette, token.kind)).into()),
                ..HighlightStyle::default()
            },
        ));
    }
    let label = SharedString::from(text);
    let styled = StyledText::new(label.clone()).with_highlights(highlights);
    let row_bg = if line.marked {
        palette.selection_background
    } else {
        palette.code_background
    };
    let text_element = div()
        .id(("file-preview-line-text", line.number as usize))
        .debug_selector(|| FILE_PREVIEW_LINE_TEXT_ID.to_string());
    let text_element = if wrap_on {
        text_element.flex_1().min_w(px(0.0))
    } else {
        text_element.flex_none().whitespace_nowrap()
    };
    let text_element = apply_selectable_text_cursor(text_element)
        .role(Role::Label)
        .aria_label(label)
        .child(styled);
    let row = div()
        .id(("file-preview-line", line.number as usize))
        .flex()
        .flex_row()
        .items_start()
        .min_h(px(FILE_PREVIEW_LINE_HEIGHT))
        .bg(rgb(row_bg))
        .font(preview_line_font())
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(palette.foreground))
        .child(
            div()
                .id(("file-preview-line-number", line.number as usize))
                .debug_selector(|| FILE_PREVIEW_LINE_NUMBER_ID.to_string())
                .w(px(FILE_PREVIEW_LINE_NUMBER_WIDTH))
                .flex_none()
                .flex()
                .justify_end()
                .pr(px(FILE_PREVIEW_GUTTER_GAP))
                .text_color(rgb(palette.muted_foreground))
                .child(format!("{}", line.number)),
        )
        .child(text_element);
    let row = if wrap_on {
        row.w_full()
    } else {
        row.flex_none()
    };
    let is_last = line.number as usize == total_lines;
    if line.marked {
        row.debug_selector(|| FILE_PREVIEW_MARKED_LINE_ID.to_string())
            .into_any_element()
    } else if is_last {
        row.debug_selector(|| FILE_PREVIEW_LAST_LINE_ID.to_string())
            .into_any_element()
    } else {
        row.into_any_element()
    }
}
