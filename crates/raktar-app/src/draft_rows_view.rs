//! GPUI view of the sidebar draft rows of spec 09 B66 to B69 and A35.

use std::sync::Arc;

use gpui::{
    AnyElement, App, ClickEvent, Context, FocusHandle, HoverListenerMode, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, Role, StatefulInteractiveElement,
    Styled, Window, div, point, px, rgb,
};
use raktar_client::CatalogPhase;

use crate::app_lifecycle::{drafts_revision, with_drafts};
use crate::catalog_data::ProjectRow;
use crate::draft_rows_model::{DraftRow, DraftRowsInput, build_draft_rows};
use crate::draft_rows_texts;
use crate::main_window::MainWindow;
use crate::route_view::Route;
use crate::sidebar_discard_host::DiscardControlKind;
use crate::texts;
use crate::theme::{
    RULE_THICKNESS, SIDEBAR_DISCARD_GAP, SIDEBAR_DRAFT_PROJECT_MAX_WIDTH, SIDEBAR_OPEN_BAR_WIDTH,
    SIDEBAR_ROW_GAP, SIDEBAR_ROW_HEIGHT, SIDEBAR_ROW_PADDING_X, SIDEBAR_STATUS_FONT_SIZE,
    TEXT_SIZE_BODY, Theme,
};
use crate::thread_list_view::{EMPTY_NOTE_ID, thread_row_id};

const DRAFT_ROW_ID_PREFIX: &str = "draft-row:";
pub const DRAFT_ROWS_SEPARATOR_ID: &str = "draft-rows-separator";
pub const DRAFT_ROW_FIRST_LINE_ID: &str = "draft-row-first-line";

struct DraftRowsSourceKey {
    drafts_revision: u64,
    catalog_phase: CatalogPhase,
    projects: Arc<Vec<ProjectRow>>,
    environment_id: Option<String>,
    open_draft_id: Option<String>,
    open_draft_text: Option<Arc<str>>,
}

impl PartialEq for DraftRowsSourceKey {
    fn eq(&self, other: &Self) -> bool {
        self.drafts_revision == other.drafts_revision
            && self.catalog_phase == other.catalog_phase
            && Arc::ptr_eq(&self.projects, &other.projects)
            && self.environment_id == other.environment_id
            && self.open_draft_id == other.open_draft_id
            && same_open_draft_text(&self.open_draft_text, &other.open_draft_text)
    }
}

fn same_open_draft_text(left: &Option<Arc<str>>, right: &Option<Arc<str>>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => Arc::ptr_eq(left, right),
        (None, None) => true,
        _ => false,
    }
}

pub(crate) struct DraftRowsView {
    rows: Arc<Vec<DraftRow>>,
    source: Option<DraftRowsSourceKey>,
    revision: u64,
}

pub(crate) struct ListScrollAnchor {
    keys: Vec<String>,
    within: f32,
    x: f32,
}

impl DraftRowsView {
    pub(crate) fn new() -> Self {
        Self {
            rows: Arc::new(Vec::new()),
            source: None,
            revision: 0,
        }
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn row_keys(&self) -> impl Iterator<Item = String> + '_ {
        self.rows.iter().map(|row| draft_row_id(&row.draft_id))
    }

    fn source_matches(&self, source: &DraftRowsSourceKey) -> bool {
        self.source.as_ref() == Some(source)
    }

    fn set_rows(&mut self, rows: Vec<DraftRow>, source: DraftRowsSourceKey) {
        self.rows = Arc::new(rows);
        self.source = Some(source);
        self.revision = self.revision.wrapping_add(1);
    }
}

pub fn draft_row_id(draft_id: &str) -> String {
    format!("{DRAFT_ROW_ID_PREFIX}{draft_id}")
}

impl MainWindow {
    pub fn draft_row_focus_handle(&self, draft_id: &str) -> Option<FocusHandle> {
        self.thread_list
            .focus_handles
            .get(&draft_row_id(draft_id))
            .cloned()
    }

    pub fn draft_rows_revision(&self) -> u64 {
        self.thread_list.drafts.revision()
    }

    pub fn thread_list_first_visible_thread(&self) -> Option<String> {
        let offset = self
            .thread_list
            .scroll_handle
            .0
            .borrow()
            .base_handle
            .offset();
        let scroll_top = (-offset.y.as_f32()).max(0.0);
        let index = (scroll_top / SIDEBAR_ROW_HEIGHT).floor() as usize;
        let thread_index = index.checked_sub(self.sidebar_thread_offset())?;
        self.thread_list
            .rows
            .get(thread_index)
            .map(|row| row.thread_id.clone())
    }

    pub(crate) fn update_draft_rows(&mut self, cx: &mut Context<Self>) {
        let source = self.draft_rows_source(cx);
        if self.thread_list.drafts.source_matches(&source) {
            return;
        }
        let rows = self.build_draft_rows_for(cx);
        self.thread_list.drafts.set_rows(rows, source);
    }

    fn draft_rows_source(&self, cx: &App) -> DraftRowsSourceKey {
        let catalog = self.view.catalog();
        DraftRowsSourceKey {
            drafts_revision: drafts_revision(cx),
            catalog_phase: catalog.phase,
            projects: Arc::clone(&catalog.projects),
            environment_id: self.state.connection.identity.clone(),
            open_draft_id: self.view.route().draft_id().map(str::to_string),
            open_draft_text: self.drafts.open_draft_text.clone(),
        }
    }

    fn build_draft_rows_for(&self, cx: &App) -> Vec<DraftRow> {
        with_drafts(cx, |drafts| {
            build_draft_rows(DraftRowsInput {
                drafts,
                catalog: self.view.catalog(),
                environment_id: self.state.connection.identity.as_deref(),
                open_draft_id: self.view.route().draft_id(),
                open_draft_text: self.drafts.open_draft_text.as_deref(),
            })
        })
        .unwrap_or_default()
    }

    pub(crate) fn sidebar_list_len(&self) -> usize {
        let draft_count = self.thread_list.drafts.rows.len();
        let thread_count = self.thread_list.rows.len();
        if thread_count == 0 && draft_count > 0 {
            draft_count + 1
        } else {
            self.sidebar_thread_offset() + thread_count
        }
    }

    fn sidebar_thread_offset(&self) -> usize {
        let draft_count = self.thread_list.drafts.rows.len();
        let separator = usize::from(draft_count > 0 && !self.thread_list.rows.is_empty());
        draft_count + separator
    }

    pub(crate) fn render_sidebar_list_row(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let draft_count = self.thread_list.drafts.rows.len();
        if let Some(row) = self.thread_list.drafts.rows.get(index).cloned() {
            return self.render_draft_row(&row, window, cx);
        }
        let separator = draft_count > 0 && !self.thread_list.rows.is_empty();
        if separator && index == draft_count {
            let theme = crate::main_window::current_theme(cx);
            return separator_row(&theme);
        }
        if draft_count == index && self.thread_list.rows.is_empty() {
            let theme = crate::main_window::current_theme(cx);
            return self.render_empty_note_row(&theme);
        }
        let Some(thread_index) = index.checked_sub(self.sidebar_thread_offset()) else {
            return div().into_any_element();
        };
        let Some(row) = self.thread_list.rows.get(thread_index).cloned() else {
            return div().into_any_element();
        };
        self.render_thread_row(&row, window, cx)
    }

    fn render_draft_row(
        &mut self,
        row: &DraftRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = crate::main_window::current_theme(cx);
        let row_id = draft_row_id(&row.draft_id);
        let handle = self.sidebar_row_focus(row_id.clone(), window, cx);
        let show_discard = self.should_show_discard_control(&row_id, &handle, window);
        let button = self.draft_row_open_button(row, &row_id, &handle, show_discard, &theme, cx);
        let discard = show_discard.then(|| {
            self.render_row_discard_control(
                row_id.clone(),
                DiscardControlKind::Draft(row.draft_id.clone()),
                &theme,
                window,
                cx,
            )
        });
        let right_edge = show_discard.then(|| self.draft_row_right_edge(row, &row_id, cx));
        let hover_row = row_id;
        let mut wrapper = div()
            .id(format!("draft-row-wrap:{}", row.draft_id))
            .flex()
            .items_center()
            .h(px(SIDEBAR_ROW_HEIGHT))
            .w_full()
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                this.set_sidebar_row_hovered(hover_row.clone(), *hovered, cx);
            }))
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent);
        if row.selected {
            wrapper = wrapper
                .bg(rgb(theme.palette.selection_background))
                .relative()
                .child(open_bar(&theme));
        }
        wrapper
            .child(button)
            .children(discard)
            .children(right_edge)
            .into_any_element()
    }

    fn draft_row_open_button(
        &self,
        row: &DraftRow,
        row_id: &str,
        handle: &FocusHandle,
        has_discard: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let debug_id = row_id.to_string();
        let press_row = row_id.to_string();
        let click_draft = row.draft_id.clone();
        let right_pad = if has_discard {
            SIDEBAR_DISCARD_GAP
        } else {
            SIDEBAR_ROW_PADDING_X
        };
        let button = div()
            .id(row_id.to_string())
            .debug_selector(move || debug_id.clone())
            .track_focus(handle)
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(row.screen_reader_name.clone())
            .aria_selected(row.selected)
            .flex()
            .flex_1()
            .min_w(px(0.0))
            .items_center()
            .gap(px(SIDEBAR_ROW_GAP))
            .h_full()
            .pl(px(SIDEBAR_ROW_PADDING_X))
            .pr(px(right_pad))
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.foreground))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _window, cx| {
                    this.thread_list.row_focus_from_pointer = Some(press_row.clone());
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.open_sidebar_draft(click_draft.clone(), window, cx);
            }));
        attach_draft_content(button, row, theme)
    }

    fn draft_row_right_edge(
        &self,
        row: &DraftRow,
        row_id: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let press_row = row_id.to_string();
        let click_draft = row.draft_id.clone();
        div()
            .id(format!("draft-row-edge:{}", row.draft_id))
            .flex_none()
            .w(px(SIDEBAR_ROW_PADDING_X))
            .h_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _window, cx| {
                    this.thread_list.row_focus_from_pointer = Some(press_row.clone());
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.open_sidebar_draft(click_draft.clone(), window, cx);
            }))
            .into_any_element()
    }

    fn render_empty_note_row(&self, theme: &Theme) -> AnyElement {
        div()
            .id(EMPTY_NOTE_ID)
            .debug_selector(|| EMPTY_NOTE_ID.to_string())
            .role(Role::Label)
            .aria_label(texts::SIDEBAR_LIST_PLACEHOLDER)
            .flex()
            .items_center()
            .h(px(SIDEBAR_ROW_HEIGHT))
            .w_full()
            .px(px(SIDEBAR_ROW_PADDING_X))
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.muted_foreground))
            .child(texts::SIDEBAR_LIST_PLACEHOLDER)
            .into_any_element()
    }

    pub(crate) fn open_sidebar_draft(
        &mut self,
        draft_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_route(Route::Draft { draft_id }, window, cx);
    }

    pub(crate) fn thread_list_scroll_anchor(&self) -> Option<ListScrollAnchor> {
        let (offset_y, offset_x, viewport_height) = {
            let state = self.thread_list.scroll_handle.0.borrow();
            let offset = state.base_handle.offset();
            let viewport_height = state
                .last_item_size
                .map_or(SIDEBAR_ROW_HEIGHT, |size| size.item.height.as_f32());
            (offset.y.as_f32(), offset.x.as_f32(), viewport_height)
        };
        let scroll_top = -offset_y;
        if scroll_top <= 0.0 {
            return None;
        }
        let index = (scroll_top / SIDEBAR_ROW_HEIGHT).floor() as usize;
        let within = scroll_top - index as f32 * SIDEBAR_ROW_HEIGHT;
        let visible_rows =
            (((viewport_height + within) / SIDEBAR_ROW_HEIGHT).ceil() as usize).max(1);
        let keys: Vec<String> = (index..index.saturating_add(visible_rows))
            .filter_map(|row_index| self.sidebar_list_row_key(row_index))
            .collect();
        if keys.is_empty() {
            return None;
        }
        Some(ListScrollAnchor {
            keys,
            within,
            x: offset_x,
        })
    }

    pub(crate) fn restore_thread_list_scroll(&self, anchor: Option<ListScrollAnchor>) {
        let Some(anchor) = anchor else {
            return;
        };
        let Some((position, index)) = anchor.keys.iter().enumerate().find_map(|(position, key)| {
            self.sidebar_list_index_of_key(key)
                .map(|index| (position, index))
        }) else {
            return;
        };
        let scroll_top =
            ((index as f32 - position as f32) * SIDEBAR_ROW_HEIGHT + anchor.within).max(0.0);
        let base = self
            .thread_list
            .scroll_handle
            .0
            .borrow()
            .base_handle
            .clone();
        base.set_offset(point(px(anchor.x), px(-scroll_top)));
    }

    fn sidebar_list_row_key(&self, index: usize) -> Option<String> {
        if let Some(row) = self.thread_list.drafts.rows.get(index) {
            return Some(draft_row_id(&row.draft_id));
        }
        let draft_count = self.thread_list.drafts.rows.len();
        let separator = draft_count > 0 && !self.thread_list.rows.is_empty();
        if separator && index == draft_count {
            return Some(DRAFT_ROWS_SEPARATOR_ID.to_string());
        }
        if draft_count == index && self.thread_list.rows.is_empty() && draft_count > 0 {
            return Some(EMPTY_NOTE_ID.to_string());
        }
        let thread_index = index.checked_sub(self.sidebar_thread_offset())?;
        self.thread_list
            .rows
            .get(thread_index)
            .map(|row| thread_row_id(&row.thread_id))
    }

    pub(crate) fn sidebar_list_index_of_key(&self, key: &str) -> Option<usize> {
        if let Some(index) = self
            .thread_list
            .drafts
            .rows
            .iter()
            .position(|row| draft_row_id(&row.draft_id) == key)
        {
            return Some(index);
        }
        let draft_count = self.thread_list.drafts.rows.len();
        if key == DRAFT_ROWS_SEPARATOR_ID && draft_count > 0 && !self.thread_list.rows.is_empty() {
            return Some(draft_count);
        }
        if key == EMPTY_NOTE_ID && self.thread_list.rows.is_empty() && draft_count > 0 {
            return Some(draft_count);
        }
        let index = self
            .thread_list
            .rows
            .iter()
            .position(|row| thread_row_id(&row.thread_id) == key)?;
        Some(self.sidebar_thread_offset() + index)
    }
}

fn attach_draft_content(
    element: gpui::Stateful<gpui::Div>,
    row: &DraftRow,
    theme: &Theme,
) -> gpui::Stateful<gpui::Div> {
    element
        .child(
            div()
                .flex_none()
                .text_size(px(SIDEBAR_STATUS_FONT_SIZE))
                .text_color(rgb(theme.palette.accent))
                .child(draft_rows_texts::DRAFT_ROW_MARK),
        )
        .child(
            div()
                .id(format!("draft-row-first-line:{}", row.draft_id))
                .debug_selector(|| DRAFT_ROW_FIRST_LINE_ID.to_string())
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .child(row.first_line.clone()),
        )
        .child(
            div()
                .flex_none()
                .max_w(px(SIDEBAR_DRAFT_PROJECT_MAX_WIDTH))
                .truncate()
                .text_size(px(SIDEBAR_STATUS_FONT_SIZE))
                .text_color(rgb(theme.palette.muted_foreground))
                .child(row.project_name.clone()),
        )
}

fn open_bar(theme: &Theme) -> gpui::Div {
    div()
        .absolute()
        .left(px(0.0))
        .top(px(0.0))
        .bottom(px(0.0))
        .w(px(SIDEBAR_OPEN_BAR_WIDTH))
        .bg(rgb(theme.palette.accent))
}

fn separator_row(theme: &Theme) -> AnyElement {
    div()
        .id(DRAFT_ROWS_SEPARATOR_ID)
        .debug_selector(|| DRAFT_ROWS_SEPARATOR_ID.to_string())
        .flex()
        .items_center()
        .h(px(SIDEBAR_ROW_HEIGHT))
        .w_full()
        .child(
            div()
                .w_full()
                .h(px(RULE_THICKNESS))
                .bg(rgb(theme.palette.border)),
        )
        .into_any_element()
}

#[cfg(test)]
#[path = "draft_rows_view_tests.rs"]
mod tests;
