//! Settings search state, Escape / open-parts stack, resize sync and focus wiring.
//! Spec 15 B5, B6, B215, B218, E7, A2 and A67.

use gpui::{
    App, AppContext, ClickEvent, Context, Entity, FocusHandle, MouseDownEvent, ScrollHandle,
    Subscription, Window,
};

use crate::control_look::{
    control_focus_handle, record_keyboard_focus_step, record_pointer_focus_step,
};
use crate::focus_return::FocusReturn;
use crate::open_parts_state::CloseHandler;
use crate::preferences::DevicePreferences;
use crate::scroll_bar_view::{ScrollBarView, ScrollSource};
use crate::settings_basic_page::{ROW_CLOCK_ID, ROW_LANGUAGE_ID};
use crate::settings_composer_page::ROW_SEND_ID;
use crate::settings_look_page::ROW_APPEARANCE_ID;
use crate::settings_model::{SettingsFrame, SettingsGroup, SettingsPageId, pages_in_group};
use crate::settings_screen::{FocusEntry, SETTINGS_PART_ID, ScrollTarget, SettingsScreen};
use crate::settings_scroll::ScrollRowKey;
use crate::settings_search_model::{
    SearchOutcome, SearchPartsInput, SearchPartsPlan, SearchResult, has_search_text,
    resolve_search_parts, search_available_settings,
};
use crate::settings_search_texts as search_texts;
use crate::text_field::{TextConfig, TextEvent, TextFieldProps, TextFieldView, TextKey, TextModel};
use crate::theme::{
    CONTROL_PADDING_X, SETTINGS_HEADER_HEIGHT, SETTINGS_NAV_STRIP_WIDTH, SETTINGS_NAV_WIDTH,
    SETTINGS_SEARCH_OVERLAY_MAX_HEIGHT, SETTINGS_SEARCH_OVERLAY_WIDTH,
};

const SETTINGS_SEARCH_PANEL_PART_ID: &str = "settings-search-panel";
const SETTINGS_SEARCH_QUERY_PART_ID: &str = "settings-search-query";
const SEARCH_PART_IDS: &[&str] = &[SETTINGS_SEARCH_PANEL_PART_ID, SETTINGS_SEARCH_QUERY_PART_ID];
const SETTINGS_SEARCH_OVERLAY_BAR_ID: &str = "scroll-bar-settings-search-overlay";
const WIDTH_EPSILON: f32 = 0.01;
const OVERLAY_RIGHT_MARGIN: f32 = 8.0;
const OVERLAY_VERTICAL_MARGIN: f32 = 8.0;
const MIN_WIDTH_PX: f32 = 1.0;

pub(crate) struct PendingSearchFocus {
    page: SettingsPageId,
    row_id: &'static str,
    by_keyboard: bool,
}

pub(crate) struct SettingsSearchState {
    pub(crate) field: Option<Entity<TextFieldView>>,
    field_subscription: Option<Subscription>,
    pub(crate) query: String,
    pub(crate) results: Vec<SearchResult>,
    pub(crate) outcome: SearchOutcome,
    pub(crate) trigger_focus: FocusHandle,
    pub(crate) result_focus: Vec<FocusHandle>,
    pub(crate) overlay_open: bool,
    overlay_focus_return: FocusReturn,
    pub(crate) suppress_trigger_click: bool,
    last_narrow: Option<bool>,
    pub(crate) overlay_scroll: ScrollHandle,
    pub(crate) overlay_bar: Entity<ScrollBarView>,
    pub(crate) pending_focus: Option<PendingSearchFocus>,
}

impl SettingsSearchState {
    pub(crate) fn new(cx: &mut Context<SettingsScreen>) -> Self {
        let owner = cx.entity_id();
        let overlay_scroll = ScrollHandle::new();
        let overlay_bar = ScrollBarView::spawn(
            ScrollSource::Handle(overlay_scroll.clone()),
            SETTINGS_SEARCH_OVERLAY_BAR_ID,
            owner,
            cx,
        );
        Self {
            field: None,
            field_subscription: None,
            query: String::new(),
            results: Vec::new(),
            outcome: SearchOutcome::Inactive,
            trigger_focus: control_focus_handle(cx),
            result_focus: Vec::new(),
            overlay_open: false,
            overlay_focus_return: FocusReturn::new(),
            suppress_trigger_click: false,
            last_narrow: None,
            overlay_scroll,
            overlay_bar,
            pending_focus: None,
        }
    }

    pub(crate) fn clear_query_and_results(&mut self) {
        self.query.clear();
        self.results.clear();
        self.result_focus.clear();
        self.outcome = SearchOutcome::Inactive;
    }

    pub(crate) fn visible_result_handles(&self) -> &[FocusHandle] {
        if matches!(self.outcome, SearchOutcome::Matches(_)) {
            let count = self.results.len().min(self.result_focus.len());
            self.result_focus.get(..count).unwrap_or(&[])
        } else {
            &[]
        }
    }
}

pub(crate) fn narrow_overlay_width(frame_width: f32) -> f32 {
    let available =
        (frame_width - SETTINGS_NAV_STRIP_WIDTH - OVERLAY_RIGHT_MARGIN).max(MIN_WIDTH_PX);
    SETTINGS_SEARCH_OVERLAY_WIDTH.min(available)
}

pub(crate) fn narrow_overlay_max_height(frame_height: f32) -> f32 {
    let available = (frame_height - SETTINGS_HEADER_HEIGHT - OVERLAY_VERTICAL_MARGIN).max(1.0);
    SETTINGS_SEARCH_OVERLAY_MAX_HEIGHT.min(available)
}

fn wide_field_width() -> f32 {
    (SETTINGS_NAV_WIDTH - 2.0 * CONTROL_PADDING_X).max(MIN_WIDTH_PX)
}

fn overlay_field_width(frame_width: f32) -> f32 {
    (narrow_overlay_width(frame_width) - 2.0 * CONTROL_PADDING_X).max(MIN_WIDTH_PX)
}

impl SettingsScreen {
    pub fn search_field(&self) -> Option<Entity<TextFieldView>> {
        self.search.field.clone()
    }

    pub fn search_trigger_focus(&self) -> &FocusHandle {
        &self.search.trigger_focus
    }

    pub fn search_query(&self) -> &str {
        &self.search.query
    }

    pub fn search_overlay_open(&self) -> bool {
        self.search.overlay_open
    }

    pub(crate) fn clear_search_parts(&mut self, cx: &mut Context<Self>) {
        self.open_parts.update(cx, |state, _| {
            state.close(SETTINGS_SEARCH_QUERY_PART_ID);
            state.close(SETTINGS_SEARCH_PANEL_PART_ID);
        });
    }

    pub(crate) fn reset_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_search_parts(cx);
        self.search.clear_query_and_results();
        self.search.overlay_open = false;
        self.search.suppress_trigger_click = false;
        self.search.last_narrow = None;
        self.search.pending_focus = None;
        self.pending_scroll.clear();
        self.nav_pending_scroll.clear();
        let bar = self.search.overlay_bar.clone();
        bar.update(cx, |bar, cx| bar.cancel_drag(cx));
        if let Some(field) = self.search.field.clone() {
            field.update(cx, |field, cx| field.set_value("", window, cx));
        }
    }

    fn has_part_above_settings(&self, cx: &App) -> bool {
        self.open_parts
            .read(cx)
            .has_part_above(SETTINGS_PART_ID, SEARCH_PART_IDS)
            || self.keyboard_bindings_page.read(cx).is_recording()
    }

    pub(crate) fn sync_search_for_render(
        &mut self,
        narrow: bool,
        frame: SettingsFrame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let width = if narrow {
            overlay_field_width(frame.width)
        } else {
            wide_field_width()
        };
        self.ensure_search_field(width, window, cx);
        let previous = self.search.last_narrow;
        self.search.last_narrow = Some(narrow);
        let part_above = self.has_part_above_settings(cx);
        let plan = resolve_search_parts(SearchPartsInput {
            previous_narrow: previous,
            narrow,
            has_text: has_search_text(&self.search.query),
            overlay_open: self.search.overlay_open,
            part_above_settings: part_above,
        });
        if self.search.overlay_open && !plan.overlay_open {
            self.search.suppress_trigger_click = false;
            let bar = self.search.overlay_bar.clone();
            bar.update(cx, |bar, cx| bar.cancel_drag(cx));
        } else if !self.search.overlay_open && plan.overlay_open {
            self.search.overlay_focus_return = FocusReturn::new();
        }
        self.search.overlay_open = plan.overlay_open;
        self.sync_search_open_parts(plan, cx);
        if self.search.pending_focus.is_some() {
            let weak = cx.entity().downgrade();
            window.defer(cx, move |window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.apply_pending_search_focus(window, cx);
                });
            });
        }
    }

    fn sync_search_open_parts(&self, plan: SearchPartsPlan, cx: &mut Context<Self>) {
        if plan.panel_part {
            self.register_narrow_panel_part(cx);
        } else {
            self.open_parts
                .update(cx, |state, _| state.close(SETTINGS_SEARCH_PANEL_PART_ID));
        }
        if plan.query_part {
            let anchor = if plan.panel_part {
                SETTINGS_SEARCH_PANEL_PART_ID
            } else {
                SETTINGS_PART_ID
            };
            self.register_query_part(anchor, cx);
        } else {
            self.open_parts
                .update(cx, |state, _| state.close(SETTINGS_SEARCH_QUERY_PART_ID));
        }
    }

    fn ensure_search_field(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.search.field.clone() {
            field.update(cx, |field, cx| {
                if (field.width() - width).abs() > WIDTH_EPSILON {
                    field.set_width_quiet(width, cx);
                }
            });
            return;
        }
        let open_parts = self.open_parts.clone();
        let props = TextFieldProps::new(search_texts::SEARCH_FIELD_LABEL)
            .placeholder(search_texts::SEARCH_FIELD_LABEL)
            .width(width);
        let model = TextModel::new(TextConfig::single_line());
        let field = cx.new(|cx| TextFieldView::new(window, cx, open_parts, model, props));
        let subscription = cx.subscribe_in(
            &field,
            window,
            |this: &mut SettingsScreen,
             field: &Entity<TextFieldView>,
             event: &TextEvent,
             window: &mut Window,
             cx: &mut Context<SettingsScreen>| {
                this.on_search_field_event(field, event, window, cx);
            },
        );
        self.search.field = Some(field);
        self.search.field_subscription = Some(subscription);
    }

    fn on_search_field_event(
        &mut self,
        field: &Entity<TextFieldView>,
        event: &TextEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TextEvent::Changed => {
                let query = field.read(cx).value();
                self.apply_search_query(query, cx);
            }
            TextEvent::Key(key)
                if key.key == TextKey::Enter
                    && !key.shift
                    && !key.alt
                    && !key.repeat
                    && !key.composition_open =>
            {
                if let Some(first) = self.search.results.first().copied() {
                    self.select_search_result(first, true, window, cx);
                }
            }
            _ => {}
        }
    }

    fn apply_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.pending_scroll.clear();
        self.nav_pending_scroll.clear();
        self.search.pending_focus = None;
        if !has_search_text(&query) {
            self.search.clear_query_and_results();
            self.sync_current_search_parts(cx);
            cx.notify();
            return;
        }
        let outcome = search_available_settings(&query);
        let results = match &outcome {
            SearchOutcome::Matches(list) => list.clone(),
            SearchOutcome::Inactive | SearchOutcome::NoMatch => Vec::new(),
        };
        while self.search.result_focus.len() < results.len() {
            self.search.result_focus.push(control_focus_handle(cx));
        }
        self.search.result_focus.truncate(results.len());
        self.search.query = query;
        self.search.results = results;
        self.search.outcome = outcome;
        self.sync_current_search_parts(cx);
        cx.notify();
    }

    fn sync_current_search_parts(&self, cx: &mut Context<Self>) {
        let narrow = self.search.last_narrow.unwrap_or(false);
        let part_above = self.has_part_above_settings(cx);
        let plan = resolve_search_parts(SearchPartsInput {
            previous_narrow: Some(narrow),
            narrow,
            has_text: has_search_text(&self.search.query),
            overlay_open: self.search.overlay_open,
            part_above_settings: part_above,
        });
        self.sync_search_open_parts(plan, cx);
    }

    fn register_query_part(&self, anchor: &str, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let handler: CloseHandler = Box::new(move |window, cx| {
            let updated = weak.update(cx, |view, cx| view.clear_search_from_escape(window, cx));
            if updated.is_err() {
                // The screen is gone, so no query stays to clear.
            }
        });
        self.open_parts.update(cx, |state, _| {
            state.open_above(SETTINGS_SEARCH_QUERY_PART_ID.to_string(), anchor, handler)
        });
    }

    fn register_narrow_panel_part(&self, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let handler: CloseHandler = Box::new(move |window, cx| {
            let updated = weak.update(cx, |view, cx| {
                view.close_narrow_search_from_state(window, cx)
            });
            if updated.is_err() {
                // The screen is gone, so no overlay stays open.
            }
        });
        self.open_parts.update(cx, |state, _| {
            state.open_above(
                SETTINGS_SEARCH_PANEL_PART_ID.to_string(),
                SETTINGS_PART_ID,
                handler,
            )
        });
    }

    fn clear_search_from_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result_was_focused = self
            .search
            .result_focus
            .iter()
            .any(|handle| handle.is_focused(window));
        self.search.clear_query_and_results();
        self.pending_scroll.clear();
        self.nav_pending_scroll.clear();
        self.search.pending_focus = None;
        if let Some(field) = self.search.field.clone() {
            field.update(cx, |field, cx| field.set_value("", window, cx));
            if result_was_focused {
                let handle = field.read(cx).focus_handle().clone();
                window.focus(&handle, cx);
                record_keyboard_focus_step(window, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn on_narrow_trigger_click(
        &mut self,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keyboard_bindings_page
            .update(cx, |page, cx| page.cancel_recording(cx));
        let suppress = std::mem::take(&mut self.search.suppress_trigger_click);
        if suppress && !event.is_keyboard() {
            return;
        }
        if self.search.overlay_open {
            self.close_narrow_search(true, event.is_keyboard(), window, cx);
            return;
        }
        if !self.search.trigger_focus.is_focused(window) {
            window.focus(&self.search.trigger_focus, cx);
            if event.is_keyboard() {
                record_keyboard_focus_step(window, cx);
            } else {
                record_pointer_focus_step(window, cx);
            }
        }
        self.search.overlay_focus_return.remember(window, cx);
        self.search.overlay_open = true;
        self.sync_current_search_parts(cx);
        let vp = window.viewport_size();
        let frame = SettingsFrame::for_window(vp.width.as_f32(), vp.height.as_f32());
        self.ensure_search_field(overlay_field_width(frame.width), window, cx);
        if let Some(field) = self.search.field.clone() {
            field.update(cx, |field, cx| field.focus(window, cx));
        }
        cx.notify();
    }

    fn close_narrow_search(
        &mut self,
        restore_focus: bool,
        by_keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.search.overlay_open {
            return;
        }
        self.open_parts.update(cx, |state, _| {
            state.close(SETTINGS_SEARCH_QUERY_PART_ID);
            state.close(SETTINGS_SEARCH_PANEL_PART_ID);
        });
        let bar = self.search.overlay_bar.clone();
        bar.update(cx, |bar, cx| bar.cancel_drag(cx));
        self.search.overlay_open = false;
        if restore_focus {
            self.restore_narrow_trigger_focus(by_keyboard, window, cx);
        }
        cx.notify();
    }

    fn close_narrow_search_from_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.search.overlay_open {
            return;
        }
        self.pending_scroll.clear();
        self.search.pending_focus = None;
        let bar = self.search.overlay_bar.clone();
        bar.update(cx, |bar, cx| bar.cancel_drag(cx));
        self.search.overlay_open = false;
        self.restore_narrow_trigger_focus(true, window, cx);
        cx.notify();
    }

    fn restore_narrow_trigger_focus(
        &mut self,
        by_keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search
            .overlay_focus_return
            .restore_visible_or(&self.search.trigger_focus, window, cx);
        if by_keyboard {
            record_keyboard_focus_step(window, cx);
        }
    }

    pub(crate) fn on_search_overlay_mouse_down_out(
        &mut self,
        _event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.search.overlay_open {
            return;
        }
        self.press_on_dim = false;
        self.close_narrow_search(true, false, window, cx);
        cx.stop_propagation();
    }

    pub(crate) fn select_search_result(
        &mut self,
        result: SearchResult,
        by_keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keyboard_bindings_page
            .update(cx, |page, cx| page.cancel_recording(cx));
        if self.search.overlay_open {
            self.clear_search_parts(cx);
            self.search.overlay_open = false;
            self.search.clear_query_and_results();
            let bar = self.search.overlay_bar.clone();
            bar.update(cx, |bar, cx| bar.cancel_drag(cx));
            if let Some(field) = self.search.field.clone() {
                field.update(cx, |field, cx| field.set_value("", window, cx));
            }
        }
        self.select_page(result.page, cx);
        self.pending_scroll.request(result.page, result.row_id);
        self.search.pending_focus = Some(PendingSearchFocus {
            page: result.page,
            row_id: result.row_id,
            by_keyboard,
        });
        cx.notify();
    }

    fn apply_pending_search_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.search.pending_focus.take() else {
            return;
        };
        if !self.model.is_open() || self.model.page() != pending.page {
            return;
        }
        let target = self
            .focus_target_for_row(pending.page, pending.row_id, cx)
            .filter(|handle| handle.is_rendered(window))
            .unwrap_or_else(|| self.focus_handle.clone());
        window.focus(&target, cx);
        if pending.by_keyboard {
            record_keyboard_focus_step(window, cx);
        } else {
            record_pointer_focus_step(window, cx);
        }
        cx.notify();
    }

    fn focus_target_for_row(
        &self,
        page: SettingsPageId,
        row_id: &str,
        cx: &App,
    ) -> Option<FocusHandle> {
        match (page, row_id) {
            (SettingsPageId::BasicPreferences, ROW_LANGUAGE_ID) => {
                self.language_focus.first().cloned()
            }
            (SettingsPageId::BasicPreferences, ROW_CLOCK_ID) => self.clock_focus.first().cloned(),
            (SettingsPageId::LookSettings, ROW_APPEARANCE_ID) => self.look_focus.first().cloned(),
            (SettingsPageId::ComposerPreferences, ROW_SEND_ID) => self.send_focus.first().cloned(),
            (SettingsPageId::KeyboardBindings, row_id) => self
                .keyboard_bindings_page
                .read(cx)
                .focus_target_for_row(row_id),
            (SettingsPageId::Providers, row_id) => self
                .providers_page
                .read_with(cx, |page, cx| page.focus_target_for_row(row_id, cx)),
            _ => None,
        }
    }

    pub(crate) fn search_focus_entries(
        &self,
        preferences: &DevicePreferences,
        cx: &App,
    ) -> Vec<FocusEntry> {
        let narrow = self.search.last_narrow.unwrap_or(false);
        if narrow && self.search.overlay_open {
            return self.overlay_focus_entries(cx);
        }
        let mut entries = vec![FocusEntry {
            handle: self.close_focus.clone(),
            scroll: None,
        }];
        if narrow {
            entries.push(FocusEntry {
                handle: self.search.trigger_focus.clone(),
                scroll: None,
            });
            self.push_nav_focus_entries(&mut entries);
        } else {
            self.push_wide_search_focus_entries(&mut entries, cx);
        }
        entries.extend(self.page_focus_entries(preferences));
        let extra_stops = match self.model.page() {
            SettingsPageId::Providers => self
                .providers_page
                .read_with(cx, |page, cx| page.tab_stops(cx)),
            SettingsPageId::KeyboardBindings => self.keyboard_bindings_page.read(cx).tab_stops(),
            _ => Vec::new(),
        };
        entries.extend(extra_stops.into_iter().map(|handle| FocusEntry {
            handle,
            scroll: None,
        }));
        entries
    }

    fn overlay_focus_entries(&self, cx: &App) -> Vec<FocusEntry> {
        let mut entries = Vec::new();
        if let Some(field) = self.search.field.as_ref() {
            entries.push(FocusEntry {
                handle: field.read(cx).focus_handle().clone(),
                scroll: None,
            });
        }
        for (index, handle) in self.search.visible_result_handles().iter().enumerate() {
            entries.push(FocusEntry {
                handle: handle.clone(),
                scroll: Some(ScrollTarget::Overlay(index)),
            });
        }
        entries
    }

    fn push_wide_search_focus_entries(&self, entries: &mut Vec<FocusEntry>, cx: &App) {
        if let Some(field) = self.search.field.as_ref() {
            entries.push(FocusEntry {
                handle: field.read(cx).focus_handle().clone(),
                scroll: None,
            });
        }
        if matches!(self.search.outcome, SearchOutcome::Matches(_)) {
            for (result, handle) in self
                .search
                .results
                .iter()
                .zip(self.search.visible_result_handles().iter())
            {
                entries.push(FocusEntry {
                    handle: handle.clone(),
                    scroll: Some(ScrollTarget::Nav(ScrollRowKey::NavResult(result.row_id))),
                });
            }
        }
        self.push_nav_focus_entries(entries);
    }

    fn push_nav_focus_entries(&self, entries: &mut Vec<FocusEntry>) {
        for group in SettingsGroup::ALL {
            for page in pages_in_group(group) {
                entries.push(FocusEntry {
                    handle: self.nav_focus_for(page.id).clone(),
                    scroll: Some(ScrollTarget::Nav(ScrollRowKey::NavPage(page.id))),
                });
            }
        }
    }
}
