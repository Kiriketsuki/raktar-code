//! GPUI view for the file preview of spec 16 B17 to B23.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, FocusHandle, HighlightStyle, InteractiveElement, IntoElement,
    ParentElement, Role, ScrollHandle, SharedString, Stateful, StatefulInteractiveElement, Styled,
    StyledText, Toggled, Window, div, px, rgb,
};

use crate::file_preview_model::{
    FilePreviewError, FilePreviewTab, FilePreviewText, PreviewLine, centered_scroll_line,
    effective_marked_line, language_for_path, visible_line_count, visible_lines,
};
use crate::file_preview_texts;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, Theme, code_color,
};

pub const FILE_PREVIEW_ID: &str = "file-preview";
pub const FILE_PREVIEW_LOADING_ID: &str = "file-preview-loading";
pub const FILE_PREVIEW_EMPTY_ID: &str = "file-preview-empty";
pub const FILE_PREVIEW_ERROR_ID: &str = "file-preview-error";
pub const FILE_PREVIEW_LIMIT_ID: &str = "file-preview-limit";
pub const FILE_PREVIEW_LINES_ID: &str = "file-preview-lines";
pub const FILE_PREVIEW_WRAP_ID: &str = "file-preview-wrap";
pub const FILE_PREVIEW_COPY_ID: &str = "file-preview-copy";
pub const FILE_PREVIEW_REASON_ID: &str = "file-preview-reason";

const FILE_PREVIEW_LINE_HEIGHT: f32 = 18.0;
const FILE_PREVIEW_LINE_NUMBER_WIDTH: f32 = 40.0;
const FILE_PREVIEW_GUTTER_GAP: f32 = 12.0;
const FILE_PREVIEW_DEFAULT_VIEWPORT_HEIGHT: f32 = 560.0;
const FILE_PREVIEW_BUFFER_ROWS: usize = 4;
const FILE_PREVIEW_ERROR_PADDING: f32 = 12.0;

/// Click closure of one preview control.
pub type PreviewClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
/// Scroll notify closure of one preview tab.
pub type PreviewScrollNotify = Rc<dyn Fn(&mut Window, &mut App)>;

/// Closures and handles owned by the work panel runtime for one preview tab.
#[derive(Clone)]
pub struct FilePreviewHandlers {
    pub wrap_click: PreviewClick,
    pub copy_click: PreviewClick,
    pub wrap_focus: FocusHandle,
    pub copy_focus: FocusHandle,
    pub scroll: ScrollHandle,
    pub scroll_notify: PreviewScrollNotify,
}

pub fn render_file_preview(
    theme: &Theme,
    file_path: &str,
    line_target: Option<u32>,
    preview: &FilePreviewTab,
    handlers: &FilePreviewHandlers,
) -> AnyElement {
    let content = if let Some(error) = &preview.error {
        render_error(theme, error)
    } else if preview.text.is_some() {
        render_loaded(theme, file_path, line_target, preview, handlers)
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
    file_path: &str,
    line_target: Option<u32>,
    preview: &FilePreviewTab,
    handlers: &FilePreviewHandlers,
) -> AnyElement {
    let Some(text) = preview.text.as_ref() else {
        return render_loading(theme);
    };
    let toolbar = render_toolbar(theme, preview, handlers);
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

fn render_toolbar(theme: &Theme, preview: &FilePreviewTab, handlers: &FilePreviewHandlers) -> Div {
    let mut buttons = div().flex().flex_row().items_center().gap(px(CONTENT_GAP));
    let wrap_click = handlers.wrap_click.clone();
    buttons = buttons.child(control_button(
        theme,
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
            theme,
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
    theme: &Theme,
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
        .track_focus(focus)
        .tab_stop(true)
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .on_click(on_click)
        .child(visible);
    if let Some(value) = toggled {
        button = button.aria_toggled(Toggled::from(value));
    }
    button
}

struct PreviewWindow {
    first_line: usize,
    row_count: usize,
    total_lines: usize,
}

fn preview_window(total_lines: usize, handlers: &FilePreviewHandlers) -> PreviewWindow {
    let bounds = handlers.scroll.bounds();
    let viewport_height = if bounds.size.height.as_f32() > 0.0 {
        bounds.size.height.as_f32()
    } else {
        FILE_PREVIEW_DEFAULT_VIEWPORT_HEIGHT
    };
    let row_count = visible_line_count(
        viewport_height,
        FILE_PREVIEW_LINE_HEIGHT,
        FILE_PREVIEW_BUFFER_ROWS,
    );
    let offset = handlers.scroll.offset().y.as_f32().max(0.0);
    let first_line =
        ((offset / FILE_PREVIEW_LINE_HEIGHT).floor() as usize).min(total_lines.saturating_sub(1));
    PreviewWindow {
        first_line,
        row_count,
        total_lines,
    }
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
    let window = preview_window(total_lines, handlers);
    let lines = visible_lines(
        language_for_path(file_path),
        text.contents.as_ref(),
        window.first_line,
        window.row_count,
        marked,
    );
    let rows = render_line_rows(theme, &lines, preview.wrap_on);
    let block_top = window.first_line as f32 * FILE_PREVIEW_LINE_HEIGHT;
    let total_height =
        (window.total_lines as f32 * FILE_PREVIEW_LINE_HEIGHT).max(FILE_PREVIEW_LINE_HEIGHT);
    let notify = handlers.scroll_notify.clone();
    let mut scroller = div()
        .id(FILE_PREVIEW_LINES_ID)
        .debug_selector(|| FILE_PREVIEW_LINES_ID.to_string())
        .role(Role::Code)
        .aria_label(file_path.to_string())
        .flex()
        .flex_col()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .track_scroll(&handlers.scroll)
        .on_scroll(move |_, window, cx| notify(window, cx));
    if !preview.wrap_on {
        scroller = scroller.overflow_x_scroll();
    }
    scroller
        .child(
            div()
                .relative()
                .flex_none()
                .w_full()
                .h(px(total_height))
                .child(
                    div()
                        .absolute()
                        .left(px(0.0))
                        .right(px(0.0))
                        .top(px(block_top))
                        .flex()
                        .flex_col()
                        .children(rows),
                ),
        )
        .into_any_element()
}

fn render_line_rows(theme: &Theme, lines: &[PreviewLine], wrap_on: bool) -> Vec<AnyElement> {
    lines
        .iter()
        .map(|line| render_line_row(theme, line, wrap_on))
        .collect()
}

fn render_line_row(theme: &Theme, line: &PreviewLine, wrap_on: bool) -> AnyElement {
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
    let mut text_element = div()
        .id(("file-preview-line-text", line.number as usize))
        .flex_1()
        .min_w(px(0.0));
    if !wrap_on {
        text_element = text_element.whitespace_nowrap();
    }
    let text_element = text_element
        .role(Role::Label)
        .aria_label(label)
        .child(styled);
    div()
        .flex()
        .flex_row()
        .items_start()
        .w_full()
        .min_h(px(FILE_PREVIEW_LINE_HEIGHT))
        .bg(rgb(row_bg))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(palette.foreground))
        .child(
            div()
                .w(px(FILE_PREVIEW_LINE_NUMBER_WIDTH))
                .flex_none()
                .flex()
                .justify_end()
                .pr(px(FILE_PREVIEW_GUTTER_GAP))
                .text_color(rgb(palette.muted_foreground))
                .child(format!("{}", line.number)),
        )
        .child(text_element)
        .into_any_element()
}

pub fn scroll_offset_for_line(marked_line: u32, line_count: usize, visible_rows: usize) -> f32 {
    centered_scroll_line(marked_line, line_count, visible_rows) as f32 * FILE_PREVIEW_LINE_HEIGHT
}

pub fn preview_visible_rows(viewport_height: f32) -> usize {
    visible_line_count(
        viewport_height.max(FILE_PREVIEW_DEFAULT_VIEWPORT_HEIGHT),
        FILE_PREVIEW_LINE_HEIGHT,
        FILE_PREVIEW_BUFFER_ROWS,
    )
}
