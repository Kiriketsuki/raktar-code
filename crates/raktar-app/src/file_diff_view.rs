//! GPUI view for the one-file diff tab of spec 16 B30 to B42, B54, E10 to E14 and E24.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, ClickEvent, Div, FocusHandle, Font, HighlightStyle, InteractiveElement,
    IntoElement, ListAlignment, ListHorizontalSizingBehavior, ListOffset, ListState, ParentElement,
    Role, SharedString, Stateful, StatefulInteractiveElement, Styled, StyledText, Toggled,
    UniformListScrollHandle, Window, div, list, point, px, rgb, uniform_list,
};

use crate::a11y_label::as_accessible_label;
use crate::code_tokenizer::CodeLanguage;
use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::file_diff_model::{
    DiffLayout, DiffViewState, FileDiffError, FileDiffTab, ParsedDiffContent, RenderedDiff,
    tokenize_diff_text,
};
use crate::file_diff_parser::{
    DiffLineKind, DiffSideLine, DiffSplitRow, DiffUnifiedRow, ParsedHunks,
};
use crate::file_diff_texts as texts;
use crate::file_preview_model::FilePreviewText;
use crate::theme::{
    self, CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, DIFF_LINE_HEIGHT,
    DIFF_LINE_NUMBER_WIDTH, DIFF_OVERDRAW, DIFF_SIGN_WIDTH, DIFF_SPLIT_SIDE_MIN_WIDTH,
    TEXT_SIZE_BODY, Theme, code_color,
};

pub const FILE_DIFF_ID: &str = "file-diff";
pub const FILE_DIFF_LOADING_ID: &str = "file-diff-loading";
pub const FILE_DIFF_HEADER_ID: &str = "file-diff-header";
pub const FILE_DIFF_BODY_TOGGLE_ID: &str = "file-diff-body-toggle";
pub const FILE_DIFF_PATH_ID: &str = "file-diff-path";
pub const FILE_DIFF_PREVIOUS_PATH_ID: &str = "file-diff-previous-path";
pub const FILE_DIFF_KIND_ID: &str = "file-diff-kind";
pub const FILE_DIFF_COUNTS_ID: &str = "file-diff-counts";
pub const FILE_DIFF_SINCE_COMMIT_ID: &str = "file-diff-since-commit";
pub const FILE_DIFF_COPY_PATH_ID: &str = "file-diff-copy-path";
pub const FILE_DIFF_LAYOUT_ID: &str = "file-diff-layout";
pub const FILE_DIFF_WRAP_ID: &str = "file-diff-wrap";
pub const FILE_DIFF_WHITESPACE_ID: &str = "file-diff-whitespace";
pub const FILE_DIFF_BODY_ID: &str = "file-diff-body";
pub const FILE_DIFF_LINES_ID: &str = "file-diff-lines";
pub const FILE_DIFF_LAST_LINE_ID: &str = "file-diff-last-line";
pub const FILE_DIFF_FIRST_LINE_ID: &str = "file-diff-first-line";
pub const FILE_DIFF_TRUNCATED_ID: &str = "file-diff-truncated";
pub const FILE_DIFF_BINARY_ID: &str = "file-diff-binary";
pub const FILE_DIFF_RAW_NOTICE_ID: &str = "file-diff-raw-notice";
pub const FILE_DIFF_NO_CHANGE_ID: &str = "file-diff-no-change";
pub const FILE_DIFF_ERROR_ID: &str = "file-diff-error";
pub const FILE_DIFF_REASON_ID: &str = "file-diff-reason";

const UNIFIED_LIST_ID: &str = "file-diff-unified-list";
const SPLIT_LIST_ID: &str = "file-diff-split-list";
const RAW_LIST_ID: &str = "file-diff-raw-list";
const ZERO: f32 = 0.0;
const ZERO_U64: u64 = 0;
const EMPTY_ROWS: usize = 0;
const ONE_ROW: usize = 1;
const SIGN_ADDED: &str = "+";
const SIGN_REMOVED: &str = "-";
const SIGN_CONTEXT: &str = " ";
const EMPTY_TEXT: &str = "";

/// Click closure of one diff control.
pub type DiffClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub fn diff_line_font(cx: &App) -> Font {
    theme::code_font(cx)
}

/// Virtual list states shared across renders of one diff view.
#[derive(Clone)]
pub struct FileDiffLists {
    wrapped: ListState,
    plain: UniformListScrollHandle,
    synced_read: u64,
    synced_rows: usize,
    synced_wrap: bool,
    synced_layout: DiffLayout,
}

impl FileDiffLists {
    pub fn new() -> Self {
        Self {
            wrapped: ListState::new(EMPTY_ROWS, ListAlignment::Top, px(DIFF_OVERDRAW)),
            plain: UniformListScrollHandle::new(),
            synced_read: ZERO_U64,
            synced_rows: EMPTY_ROWS,
            synced_wrap: true,
            synced_layout: DiffLayout::OneColumn,
        }
    }

    /// Keep list states aligned with the current diff and start new reads at row zero.
    pub fn sync(&mut self, layout: DiffLayout, wrap_on: bool, row_count: usize, read_number: u64) {
        let new_read = read_number != self.synced_read;
        let same_shape = wrap_on == self.synced_wrap
            && layout == self.synced_layout
            && row_count == self.synced_rows;
        if new_read || (wrap_on && !same_shape) {
            self.wrapped
                .reset_with_uniform_height(row_count, px(DIFF_LINE_HEIGHT));
        }
        if new_read {
            let zero = px(ZERO);
            self.wrapped.scroll_to(ListOffset {
                item_ix: EMPTY_ROWS,
                offset_in_item: zero,
            });
            let base = &self.plain.0.borrow().base_handle;
            base.set_offset(point(zero, zero));
        }
        self.synced_wrap = wrap_on;
        self.synced_layout = layout;
        self.synced_rows = row_count;
        self.synced_read = read_number;
    }
}

impl Default for FileDiffLists {
    fn default() -> Self {
        Self::new()
    }
}

/// Closures and handles owned by the work panel runtime for one diff tab.
#[derive(Clone)]
pub struct FileDiffHandlers {
    pub layout_click: DiffClick,
    pub wrap_click: DiffClick,
    pub whitespace_click: DiffClick,
    pub body_click: DiffClick,
    pub copy_path_click: DiffClick,
    pub layout_focus: FocusHandle,
    pub wrap_focus: FocusHandle,
    pub whitespace_focus: FocusHandle,
    pub body_focus: FocusHandle,
    pub copy_path_focus: FocusHandle,
    pub focus_origin: FocusOrigin,
    pub lists: FileDiffLists,
}

#[derive(Clone, Copy)]
enum SplitSide {
    Left,
    Right,
}

#[derive(Clone, Copy)]
struct RowCtx<'a> {
    theme: Theme,
    index: usize,
    count: usize,
    wrap: bool,
    lang: CodeLanguage,
    font: &'a Font,
}

struct ListSpec {
    id: &'static str,
    count: usize,
    longest: Option<usize>,
    lang: CodeLanguage,
}

/// Render the one-file diff view for the active tab state.
pub fn render_file_diff(
    theme: &Theme,
    diff: &FileDiffTab,
    handlers: &FileDiffHandlers,
) -> AnyElement {
    let content = match &diff.state {
        DiffViewState::Loading => centered_note(theme, FILE_DIFF_LOADING_ID, texts::LOADING_TEXT),
        DiffViewState::Failed(error) => render_error(theme, error),
        DiffViewState::NoChange { is_truncated } => {
            let body = diff.body_open.then(|| {
                let note = centered_note(
                    theme,
                    FILE_DIFF_NO_CHANGE_ID,
                    texts::no_change_text(diff.ignore_white_space),
                );
                with_truncated_notice(theme, *is_truncated, note)
            });
            with_header(theme, diff, handlers, body)
        }
        DiffViewState::Rendered(rendered) => render_rendered(theme, diff, rendered, handlers),
    };
    col_fill(selected(FILE_DIFF_ID))
        .child(content)
        .into_any_element()
}

fn selected(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .accessibility_id(id)
        .debug_selector(move || id.into())
}

fn col_fill<E: Styled>(el: E) -> E {
    el.flex().flex_col().flex_1().w_full().min_h(px(ZERO))
}

fn labeled(id: &'static str, aria: impl Into<SharedString>) -> Stateful<Div> {
    as_accessible_label(selected(id), aria)
}

fn centered_note(theme: &Theme, id: &'static str, text: &'static str) -> AnyElement {
    col_fill(labeled(id, text))
        .items_center()
        .justify_center()
        .p(px(CONTROL_PADDING_X))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.muted_foreground))
        .child(text)
        .into_any_element()
}

fn render_error(theme: &Theme, error: &FileDiffError) -> AnyElement {
    let reason = texts::reason_text(&error.reason);
    col_fill(labeled(FILE_DIFF_ERROR_ID, texts::ERROR_ARIA_LABEL))
        .gap(px(CONTENT_GAP))
        .p(px(CONTROL_PADDING_X))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .child(labeled(FILE_DIFF_REASON_ID, reason.clone()).child(reason))
        .into_any_element()
}

fn with_truncated_notice(theme: &Theme, is_truncated: bool, content: AnyElement) -> AnyElement {
    if !is_truncated {
        return content;
    }
    col_fill(div())
        .child(notice_bar(
            theme,
            FILE_DIFF_TRUNCATED_ID,
            texts::TRUNCATED_NOTICE_TEXT,
        ))
        .child(content)
        .into_any_element()
}

fn render_rendered(
    theme: &Theme,
    diff: &FileDiffTab,
    rendered: &RenderedDiff,
    h: &FileDiffHandlers,
) -> AnyElement {
    let body = diff.body_open.then(|| {
        let content = match &rendered.content {
            ParsedDiffContent::Hunks(hunks) => {
                render_hunks(theme, diff, hunks, rendered.language, h)
            }
            ParsedDiffContent::Binary(notice) => render_binary_notice(theme, notice),
            ParsedDiffContent::Raw(raw) => render_raw(theme, diff, raw, rendered.language, h),
        };
        with_truncated_notice(theme, rendered.is_truncated, content)
    });
    with_header(theme, diff, h, body)
}

fn render_raw(
    theme: &Theme,
    diff: &FileDiffTab,
    raw: &FilePreviewText,
    lang: CodeLanguage,
    h: &FileDiffHandlers,
) -> AnyElement {
    let rows = raw.clone();
    let spec = ListSpec {
        id: RAW_LIST_ID,
        count: raw.line_count(),
        longest: raw.longest_line_index(),
        lang,
    };
    let list_el = render_rows(theme, diff, spec, h, move |ctx| {
        raw_row(ctx, rows.line(ctx.index).unwrap_or(EMPTY_TEXT))
    });
    col_fill(div())
        .child(notice_bar(
            theme,
            FILE_DIFF_RAW_NOTICE_ID,
            texts::UNPARSED_NOTICE_TEXT,
        ))
        .child(lines_box(diff.display_path(), list_el))
        .into_any_element()
}

fn with_header(
    theme: &Theme,
    diff: &FileDiffTab,
    h: &FileDiffHandlers,
    body: Option<AnyElement>,
) -> AnyElement {
    let mut column = col_fill(div()).child(render_header(theme, diff, h));
    if let Some(content) = body {
        column = column.child(col_fill(selected(FILE_DIFF_BODY_ID)).child(content));
    }
    column.into_any_element()
}

fn render_header(theme: &Theme, diff: &FileDiffTab, h: &FileDiffHandlers) -> Stateful<Div> {
    let p = theme.palette;
    selected(FILE_DIFF_HEADER_ID)
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .gap(px(CONTROL_PADDING_Y))
        .p(px(CONTENT_GAP))
        .bg(rgb(p.panel))
        .border_b_1()
        .border_color(rgb(p.border))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(p.foreground))
        .child(render_header_top(theme, diff, h))
        .child(render_header_meta(theme, diff))
        .child(render_header_controls(theme, diff, h))
}

fn render_header_controls(theme: &Theme, diff: &FileDiffTab, h: &FileDiffHandlers) -> Div {
    let btn = |id, focus, aria, click| button_base(theme, h.focus_origin, id, focus, aria, click);
    let copy = texts::copy_path_label(diff.copied_path);
    let c = btn(
        FILE_DIFF_COPY_PATH_ID,
        &h.copy_path_focus,
        copy,
        &h.copy_path_click,
    )
    .child(copy);
    let l = btn(
        FILE_DIFF_LAYOUT_ID,
        &h.layout_focus,
        texts::LAYOUT_ARIA_LABEL,
        &h.layout_click,
    )
    .aria_toggled(Toggled::from(diff.layout == DiffLayout::Split))
    .child(texts::layout_label(diff.layout));
    let w = btn(
        FILE_DIFF_WRAP_ID,
        &h.wrap_focus,
        texts::WRAP_ARIA_LABEL,
        &h.wrap_click,
    )
    .aria_toggled(Toggled::from(diff.wrap_on))
    .child(texts::wrap_label(diff.wrap_on));
    let s = btn(
        FILE_DIFF_WHITESPACE_ID,
        &h.whitespace_focus,
        texts::WHITESPACE_ARIA_LABEL,
        &h.whitespace_click,
    )
    .aria_toggled(Toggled::from(diff.ignore_white_space))
    .child(texts::whitespace_label(diff.ignore_white_space));
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(CONTROL_PADDING_Y))
        .child(row_pair(c, l))
        .child(row_pair(w, s))
}

fn row_pair(first: Stateful<Div>, second: Stateful<Div>) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(CONTENT_GAP))
        .child(first)
        .child(second)
}

fn render_header_top(theme: &Theme, diff: &FileDiffTab, h: &FileDiffHandlers) -> Div {
    let (fg, muted) = (theme.palette.foreground, theme.palette.muted_foreground);
    let lbl = if diff.body_open {
        texts::BODY_HIDE_LABEL
    } else {
        texts::BODY_SHOW_LABEL
    };
    let fold = button_base(
        theme,
        h.focus_origin,
        FILE_DIFF_BODY_TOGGLE_ID,
        &h.body_focus,
        lbl,
        &h.body_click,
    )
    .aria_expanded(diff.body_open)
    .child(lbl);
    let path = text_label(FILE_DIFF_PATH_ID, diff.display_path().into(), fg)
        .flex_1()
        .min_w(px(ZERO))
        .truncate();
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .min_w(px(ZERO))
        .gap(px(CONTENT_GAP))
        .child(fold)
        .child(path);
    if let Some(kind) = diff.change_kind() {
        let lbl = texts::change_kind_label(kind).into();
        row = row.child(text_label(FILE_DIFF_KIND_ID, lbl, muted).flex_none());
    }
    if let Some((a, r)) = match &diff.state {
        DiffViewState::Rendered(ren) if matches!(ren.content, ParsedDiffContent::Binary(_)) => {
            Some((ZERO_U64, ZERO_U64))
        }
        _ => diff.counts(),
    } {
        row =
            row.child(text_label(FILE_DIFF_COUNTS_ID, texts::counts_text(a, r), muted).flex_none());
    }
    row
}

fn render_header_meta(theme: &Theme, diff: &FileDiffTab) -> Div {
    let muted = theme.palette.muted_foreground;
    let since = texts::HEADER_SINCE_COMMIT_TEXT.into();
    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w(px(ZERO))
        .gap(px(CONTROL_PADDING_Y))
        .children(diff.previous_path().map(|prev| {
            text_label(
                FILE_DIFF_PREVIOUS_PATH_ID,
                texts::rename_from_text(prev),
                muted,
            )
        }))
        .child(text_label(FILE_DIFF_SINCE_COMMIT_ID, since, muted))
}

fn text_label(id: &'static str, text: String, color: u32) -> Stateful<Div> {
    let label = SharedString::from(text);
    labeled(id, label.clone())
        .min_w(px(ZERO))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(color))
        .child(label)
}

fn button_base(
    theme: &Theme,
    origin: FocusOrigin,
    id: &'static str,
    focus: &FocusHandle,
    aria: &'static str,
    click: &DiffClick,
) -> Stateful<Div> {
    let click = click.clone();
    let button = div()
        .id(id)
        .accessibility_id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(aria)
        .flex_none()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .on_click(move |e, w, cx| click(e, w, cx));
    apply_control_look(
        button,
        Some(focus),
        ControlLook::button(theme.palette, origin, true),
    )
}

fn notice_bar(theme: &Theme, id: &'static str, text: &'static str) -> Stateful<Div> {
    let p = theme.palette;
    labeled(id, text)
        .flex_none()
        .w_full()
        .px(px(CONTENT_GAP))
        .py(px(CONTROL_PADDING_Y))
        .bg(rgb(p.panel))
        .border_b_1()
        .border_color(rgb(p.border))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(p.muted_foreground))
        .child(text)
}

fn render_binary_notice(theme: &Theme, notice: &str) -> AnyElement {
    let combined = format!("{} {notice}", texts::BINARY_NOTICE_TEXT);
    col_fill(labeled(FILE_DIFF_BINARY_ID, combined))
        .gap(px(CONTENT_GAP))
        .p(px(CONTROL_PADDING_X))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.muted_foreground))
        .child(texts::BINARY_NOTICE_TEXT)
        .child(notice.to_string())
        .into_any_element()
}

fn lines_box(path: &str, body: AnyElement) -> AnyElement {
    col_fill(
        selected(FILE_DIFF_LINES_ID)
            .role(Role::Code)
            .aria_label(path.to_string()),
    )
    .child(body)
    .into_any_element()
}

fn render_rows<F>(
    theme: &Theme,
    diff: &FileDiffTab,
    spec: ListSpec,
    h: &FileDiffHandlers,
    make: F,
) -> AnyElement
where
    F: Fn(RowCtx<'_>) -> AnyElement + 'static,
{
    if spec.count == EMPTY_ROWS {
        return div().into_any_element();
    }
    let (t, wrap, count, lang) = (*theme, diff.wrap_on, spec.count, spec.lang);
    let at = move |index, cx: &App| {
        let font = diff_line_font(cx);
        let ctx = RowCtx {
            theme: t,
            index,
            count,
            wrap,
            lang,
            font: &font,
        };
        make(ctx)
    };
    if wrap {
        return list(h.lists.wrapped.clone(), move |i, _, cx| at(i, cx))
            .flex_1()
            .w_full()
            .into_any_element();
    }
    let handle = h.lists.plain.clone();
    uniform_list(spec.id, count, move |range, _, cx| {
        range.map(|i| at(i, cx)).collect()
    })
    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
    .with_width_from_item(spec.longest)
    .track_scroll(&handle)
    .h_full()
    .w_full()
    .into_any_element()
}

fn render_hunks(
    theme: &Theme,
    diff: &FileDiffTab,
    hunks: &ParsedHunks,
    lang: CodeLanguage,
    h: &FileDiffHandlers,
) -> AnyElement {
    let lines = match diff.layout {
        DiffLayout::OneColumn => {
            let rows = Arc::clone(&hunks.unified_rows);
            let spec = ListSpec {
                id: UNIFIED_LIST_ID,
                count: rows.len(),
                longest: hunks.longest_unified_index,
                lang,
            };
            render_rows(theme, diff, spec, h, move |ctx| {
                rows.get(ctx.index)
                    .map_or_else(|| div().into_any_element(), |r| unified_row(ctx, r))
            })
        }
        DiffLayout::Split => {
            let rows = Arc::clone(&hunks.split_rows);
            let spec = ListSpec {
                id: SPLIT_LIST_ID,
                count: rows.len(),
                longest: hunks.longest_split_index,
                lang,
            };
            render_rows(theme, diff, spec, h, move |ctx| {
                rows.get(ctx.index)
                    .map_or_else(|| div().into_any_element(), |r| split_row(ctx, r))
            })
        }
    };
    lines_box(diff.display_path(), lines)
}

fn row_shell(id: (&'static str, usize), bg: u32, fg: u32, font: Font) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_row()
        .min_h(px(DIFF_LINE_HEIGHT))
        .bg(rgb(bg))
        .font(font)
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(fg))
}

fn finish_row(row: Stateful<Div>, ctx: RowCtx<'_>) -> AnyElement {
    let sized = if ctx.wrap {
        row.w_full()
    } else {
        row.flex_none()
    };
    let sel = if ctx.count > EMPTY_ROWS && ctx.index == ctx.count.saturating_sub(ONE_ROW) {
        sized.debug_selector(|| FILE_DIFF_LAST_LINE_ID.into())
    } else if ctx.index == EMPTY_ROWS {
        sized.debug_selector(|| FILE_DIFF_FIRST_LINE_ID.into())
    } else {
        sized
    };
    sel.into_any_element()
}

fn unified_row(ctx: RowCtx<'_>, row: &DiffUnifiedRow) -> AnyElement {
    let (id, p) = (("file-diff-unified-row", ctx.index), ctx.theme.palette);
    match row {
        DiffUnifiedRow::HunkHeader(s) => banner_row(ctx, id, s, p.diff_hunk_background),
        DiffUnifiedRow::Note(s) => banner_row(ctx, id, s, p.code_background),
        DiffUnifiedRow::Line {
            kind,
            old_number,
            new_number,
            text,
        } => {
            let (bg, sign, sc) = line_colors(&ctx.theme, *kind);
            finish_row(
                row_shell(id, bg, p.foreground, ctx.font.clone())
                    .items_start()
                    .child(num_cell(&ctx.theme, *old_number))
                    .child(num_cell(&ctx.theme, *new_number))
                    .child(sign_cell(sign, sc))
                    .child(code_cell(ctx, ("file-diff-unified-text", ctx.index), text)),
                ctx,
            )
        }
    }
}

fn split_row(ctx: RowCtx<'_>, row: &DiffSplitRow) -> AnyElement {
    let (id, p) = (("file-diff-split-row", ctx.index), ctx.theme.palette);
    match row {
        DiffSplitRow::HunkHeader(s) => banner_row(ctx, id, s, p.diff_hunk_background),
        DiffSplitRow::Note(s) => banner_row(ctx, id, s, p.code_background),
        DiffSplitRow::Pair { left, right } => finish_row(
            row_shell(id, p.code_background, p.foreground, ctx.font.clone())
                .items_stretch()
                .child(split_pane(ctx, SplitSide::Left, left.as_ref()))
                .child(split_pane(ctx, SplitSide::Right, right.as_ref())),
            ctx,
        ),
    }
}

fn split_pane(ctx: RowCtx<'_>, column: SplitSide, side: Option<&DiffSideLine>) -> Stateful<Div> {
    let (id_p, txt_p, border) = match column {
        SplitSide::Left => ("file-diff-split-left", "file-diff-split-left-text", true),
        SplitSide::Right => ("file-diff-split-right", "file-diff-split-right-text", false),
    };
    let p = ctx.theme.palette;
    let empty = (
        p.code_background,
        SIGN_CONTEXT,
        p.muted_foreground,
        None,
        EMPTY_TEXT,
    );
    let (bg, sign, sc, num, txt) = side.map_or(empty, |l| {
        let (lbg, ls, lsc) = line_colors(&ctx.theme, l.kind);
        (lbg, ls, lsc, l.number, l.text.as_str())
    });
    let mut el = row_shell((id_p, ctx.index), bg, p.foreground, ctx.font.clone()).items_start();
    el = if ctx.wrap {
        el.flex_1().min_w(px(ZERO))
    } else {
        el.flex_none().min_w(px(DIFF_SPLIT_SIDE_MIN_WIDTH))
    };
    if border {
        el = el.border_r_1().border_color(rgb(p.border));
    }
    el.child(num_cell(&ctx.theme, num))
        .child(sign_cell(sign, sc))
        .child(code_cell(ctx, (txt_p, ctx.index), txt))
}

fn raw_row(ctx: RowCtx<'_>, text: &str) -> AnyElement {
    let num = u32::try_from(ctx.index.saturating_add(ONE_ROW)).ok();
    let (id, p) = (("file-diff-raw-row", ctx.index), ctx.theme.palette);
    finish_row(
        row_shell(id, p.code_background, p.foreground, ctx.font.clone())
            .items_start()
            .child(num_cell(&ctx.theme, num))
            .child(code_cell(ctx, ("file-diff-raw-text", ctx.index), text)),
        ctx,
    )
}

fn banner_row(ctx: RowCtx<'_>, id: (&'static str, usize), text: &str, bg: u32) -> AnyElement {
    let label = SharedString::from(text.to_string());
    let cell = wrap_el(div().id(("file-diff-banner-text", ctx.index)), ctx.wrap);
    let text_el = as_accessible_label(cell, label.clone()).child(label);
    finish_row(
        row_shell(id, bg, ctx.theme.palette.muted_foreground, ctx.font.clone())
            .items_start()
            .px(px(CONTENT_GAP))
            .child(text_el),
        ctx,
    )
}

fn num_cell(theme: &Theme, number: Option<u32>) -> Div {
    div()
        .w(px(DIFF_LINE_NUMBER_WIDTH))
        .flex_none()
        .flex()
        .justify_end()
        .pr(px(CONTROL_PADDING_Y))
        .text_color(rgb(theme.palette.muted_foreground))
        .child(number.map_or_else(|| EMPTY_TEXT.into(), |v| v.to_string()))
}

fn sign_cell(sign: &'static str, color: u32) -> Div {
    div()
        .w(px(DIFF_SIGN_WIDTH))
        .flex_none()
        .flex()
        .justify_center()
        .text_color(rgb(color))
        .child(sign)
}

fn code_cell(ctx: RowCtx<'_>, id: (&'static str, usize), text: &str) -> Stateful<Div> {
    let (label, styled) = highlighted_text(&ctx.theme, ctx.lang, text);
    let mut cell = wrap_el(div().id(id), ctx.wrap);
    if !label.is_empty() {
        cell = as_accessible_label(cell, label);
    }
    cell.child(styled)
}

fn wrap_el(el: Stateful<Div>, wrap: bool) -> Stateful<Div> {
    if wrap {
        el.flex_1().min_w(px(ZERO))
    } else {
        el.flex_none().whitespace_nowrap()
    }
}

fn highlighted_text(theme: &Theme, lang: CodeLanguage, text: &str) -> (SharedString, StyledText) {
    let (mut rendered, mut highlights) = (String::new(), Vec::new());
    for token in tokenize_diff_text(lang, text) {
        let start = rendered.len();
        rendered.push_str(&token.text);
        highlights.push((
            start..rendered.len(),
            HighlightStyle {
                color: Some(rgb(code_color(theme.palette, token.kind)).into()),
                ..HighlightStyle::default()
            },
        ));
    }
    let label = SharedString::from(rendered);
    (
        label.clone(),
        StyledText::new(label).with_highlights(highlights),
    )
}

fn line_colors(theme: &Theme, kind: DiffLineKind) -> (u32, &'static str, u32) {
    let p = theme.palette;
    match kind {
        DiffLineKind::Added => (p.diff_added_background, SIGN_ADDED, p.diff_added_foreground),
        DiffLineKind::Removed => (
            p.diff_removed_background,
            SIGN_REMOVED,
            p.diff_removed_foreground,
        ),
        DiffLineKind::Context | DiffLineKind::NoNewline => {
            (p.code_background, SIGN_CONTEXT, p.muted_foreground)
        }
    }
}
