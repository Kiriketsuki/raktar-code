//! GPUI settings screen modal of spec 15 B1 to B4, B213 to B218 and B39 to B40.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, FocusHandle, KeyDownEvent,
    MouseButton, Render, Role, ScrollHandle, Subscription, Window, div, point, px, rgb, rgba,
};

use crate::app_lifecycle::save_preferences_now;
use crate::appearance::apply_theme;
use crate::control_hint::with_sign_control_hint;
use crate::control_look::{
    ControlLook, apply_control_look, control_focus_handle, cycle_focus_handles, is_plain_tab_key,
    restore_pending_focus_if_returned, sync_focus_origin, window_focus_origin,
};
use crate::dialog::{Dialog, DialogEvent, DialogView};
use crate::focus_return::FocusReturn;
use crate::keyboard_bindings_page::KeyboardBindingsPage;
use crate::main_window::{current_theme, heading_text};
use crate::open_parts_state::{CloseHandler, OpenPartsState};
use crate::preferences::{DevicePreferences, DeviceSetting};
use crate::providers_page::ProvidersPage;
use crate::scroll_bar_view::{ScrollBarView, ScrollSource};
use crate::settings_basic_page;
use crate::settings_composer_page;
use crate::settings_controls::{focus_list, nav_item_content};
use crate::settings_look_page;
use crate::settings_model::{
    APPEARANCE_MODES, CLOCK_FORMATS, INTERFACE_LANGUAGES, PreferenceChoice, SEND_SHORTCUTS,
    SettingsFrame, SettingsModel, SettingsPageDef, SettingsPageId, available_pages,
    is_narrow_navigation, restore_dialog_text,
};
use crate::settings_scroll::{self, PendingRowScroll, ScrollRowKey};
use crate::settings_search_state::SettingsSearchState;
use crate::settings_texts as texts;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, OVERLAY_DIM_RGBA, SETTINGS_CONTENT_PADDING,
    SETTINGS_HEADER_HEIGHT, SETTINGS_NAV_ITEM_HEIGHT, SETTINGS_NAV_STRIP_WIDTH, SETTINGS_NAV_WIDTH,
    TEXT_SIZE_BODY, TOP_BAR_HEIGHT, Theme,
};

pub(crate) const SETTINGS_PART_ID: &str = "settings-screen";
const SETTINGS_SCREEN_ID: &str = "settings-screen";
const SETTINGS_BACKDROP_ID: &str = "settings-backdrop";
const SETTINGS_HEADER_ID: &str = "settings-header";
const SETTINGS_CLOSE_ID: &str = "settings-close";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScrollTarget {
    Nav(ScrollRowKey),
    Page(usize),
    Overlay(usize),
}

pub(crate) struct FocusEntry {
    pub(crate) handle: FocusHandle,
    pub(crate) scroll: Option<ScrollTarget>,
}

fn focus_entries_at(
    handles: &[FocusHandle],
    index: usize,
) -> impl Iterator<Item = FocusEntry> + '_ {
    handles.iter().map(move |handle| FocusEntry {
        handle: handle.clone(),
        scroll: Some(ScrollTarget::Page(index)),
    })
}

pub struct SettingsScreen {
    pub(crate) model: SettingsModel,
    pub(crate) dialog: Entity<DialogView>,
    pub(crate) providers_page: Entity<ProvidersPage>,
    pub(crate) keyboard_bindings_page: Entity<KeyboardBindingsPage>,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) close_focus: FocusHandle,
    nav_focus: Vec<FocusHandle>,
    pub(crate) look_focus: Vec<FocusHandle>,
    pub(crate) language_focus: Vec<FocusHandle>,
    pub(crate) clock_focus: Vec<FocusHandle>,
    pub(crate) send_focus: Vec<FocusHandle>,
    pub(crate) restore_focus: FocusHandle,
    pub(crate) page_scroll: ScrollHandle,
    pub(crate) nav_scroll: ScrollHandle,
    pub(crate) page_bar: Entity<ScrollBarView>,
    pub(crate) nav_bar: Entity<ScrollBarView>,
    pub(crate) pending_scroll: PendingRowScroll,
    pub(crate) nav_pending_scroll: PendingRowScroll,
    pub(crate) search: SettingsSearchState,
    fallback_focus: FocusHandle,
    focus_return: FocusReturn,
    pub(crate) open_parts: Entity<OpenPartsState>,
    pub(crate) press_on_dim: bool,
    _subscriptions: Vec<Subscription>,
}

impl SettingsScreen {
    fn new_pages(
        cx: &mut Context<Self>,
        open_parts: &Entity<OpenPartsState>,
        pending_scroll: &PendingRowScroll,
    ) -> (Entity<ProvidersPage>, Entity<KeyboardBindingsPage>) {
        let (page_parts, providers_pending) = (open_parts.clone(), pending_scroll.clone());
        let providers = cx.new(move |cx| {
            let mut page = ProvidersPage::new(cx, page_parts);
            page.set_pending_scroll(providers_pending, cx);
            page
        });
        let keyboard_pending = pending_scroll.clone();
        let keyboard = cx.new(move |cx| {
            let mut page = KeyboardBindingsPage::new(cx);
            page.set_pending_scroll(keyboard_pending, cx);
            page
        });
        (providers, keyboard)
    }

    pub fn new(
        cx: &mut Context<Self>,
        open_parts: Entity<OpenPartsState>,
        fallback_focus: FocusHandle,
    ) -> Self {
        let dialog_parts = open_parts.clone();
        let dialog = cx.new(move |cx| DialogView::new(cx, dialog_parts));
        let (pending_scroll, nav_pending_scroll) =
            (PendingRowScroll::new(), PendingRowScroll::new());
        let (providers_page, keyboard_bindings_page) =
            Self::new_pages(cx, &open_parts, &pending_scroll);
        let (page_scroll, nav_scroll, page_bar, nav_bar) =
            settings_scroll::scroll_parts(cx, &pending_scroll, &nav_pending_scroll);
        Self {
            model: SettingsModel::new(),
            dialog,
            providers_page,
            keyboard_bindings_page,
            focus_handle: cx.focus_handle(),
            close_focus: control_focus_handle(cx),
            nav_focus: focus_list(available_pages().len(), cx),
            look_focus: focus_list(APPEARANCE_MODES.len(), cx),
            language_focus: focus_list(INTERFACE_LANGUAGES.len(), cx),
            clock_focus: focus_list(CLOCK_FORMATS.len(), cx),
            send_focus: focus_list(SEND_SHORTCUTS.len(), cx),
            restore_focus: control_focus_handle(cx),
            page_scroll,
            nav_scroll,
            page_bar,
            nav_bar,
            pending_scroll,
            nav_pending_scroll,
            search: SettingsSearchState::new(cx),
            fallback_focus,
            focus_return: FocusReturn::new(),
            open_parts,
            press_on_dim: false,
            _subscriptions: Vec::new(),
        }
    }

    pub const fn is_open(&self) -> bool {
        self.model.is_open()
    }

    pub fn providers_page(&self) -> &Entity<ProvidersPage> {
        &self.providers_page
    }

    pub fn keyboard_bindings_page(&self) -> &Entity<KeyboardBindingsPage> {
        &self.keyboard_bindings_page
    }

    pub fn has_keyboard_focus(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    pub(crate) fn dialog_is_open(&self, cx: &App) -> bool {
        self.dialog.read(cx).is_open()
    }

    pub(crate) fn dialog_tab_stops(&self, cx: &App) -> (Vec<FocusHandle>, FocusHandle) {
        self.dialog.read_with(cx, |dialog, _| {
            (dialog.tab_stops(), dialog.container_focus().clone())
        })
    }

    pub(crate) fn cycle_tab_with_extra(
        &mut self,
        backwards: bool,
        extra: &[FocusHandle],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.model.is_open() {
            return false;
        }
        self.cycle_focus_with_extra(window, cx, backwards, extra);
        true
    }

    pub(crate) fn focus_dialog_fallback(&self, window: &mut Window, cx: &mut App) -> bool {
        if !self.dialog_is_open(cx) {
            return false;
        }
        let dialog = self.dialog.clone();
        dialog.update(cx, |dialog, cx| dialog.focus_fallback(window, cx))
    }

    pub(crate) fn focus_fallback(&self, window: &mut Window, cx: &mut App) -> bool {
        let preferences = current_preferences(cx);
        for entry in self.focus_entries(&preferences, cx) {
            if entry.handle.is_rendered(window) {
                window.focus(&entry.handle, cx);
                return true;
            }
        }
        if self.focus_handle.is_rendered(window) {
            window.focus(&self.focus_handle, cx);
            return true;
        }
        false
    }

    pub fn open(
        &mut self,
        entry: Option<SettingsPageId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self.model.is_open().then_some(self.model.page());
        if !self.model.is_open() {
            self.focus_return.remember(window, cx);
        }
        self.model = SettingsModel::new().open(entry);
        let next = self.model.page();
        self.transition_page(previous, Some(next), cx);
        self.press_on_dim = false;
        self.reset_search(window, cx);
        self.page_scroll.set_offset(point(px(0.0), px(0.0)));
        self.ensure_subscription(window, cx);
        self.open_part(cx);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.model.is_open() {
            return;
        }
        self.clear_search_parts(cx);
        let restore_focus = self.is_top(cx);
        self.remove_part(cx);
        self.close_dialog(window, cx);
        self.finish_close(window, cx, restore_focus);
    }

    pub(crate) fn change_preference(&mut self, choice: PreferenceChoice, cx: &mut Context<Self>) {
        let previous = current_preferences(cx);
        let next = choice.apply(previous);
        if next == previous {
            return;
        }
        apply_preferences(next, choice.setting(), cx);
        cx.notify();
    }

    pub(crate) fn request_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let preferences = current_preferences(cx);
        if !preferences.can_restore_defaults() {
            return;
        }
        let model = Dialog::new(
            texts::RESTORE_DIALOG_TITLE,
            restore_dialog_text(&preferences),
            texts::RESTORE_CONFIRM_LABEL,
        );
        let dialog = self.dialog.clone();
        dialog.update(cx, |dialog, cx| dialog.open(model, window, cx));
    }

    fn restore_defaults(&mut self, cx: &mut Context<Self>) {
        let previous = current_preferences(cx);
        let next = previous.restore_defaults();
        if next == previous {
            return;
        }
        let changed = if previous.appearance_mode != next.appearance_mode {
            DeviceSetting::AppearanceMode
        } else {
            previous
                .changed_settings()
                .first()
                .copied()
                .unwrap_or(DeviceSetting::AppearanceMode)
        };
        apply_preferences(next, changed, cx);
        cx.notify();
    }

    fn open_part(&mut self, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let handler: CloseHandler = Box::new(move |window, cx| {
            let updated = weak.update(cx, |view, cx| view.close_from_state(window, cx));
            if updated.is_err() {
                // The view is gone, so no part is left to close.
            }
        });
        self.open_parts.update(cx, |state, _| {
            state.open(SETTINGS_PART_ID.to_string(), handler)
        });
    }

    fn remove_part(&mut self, cx: &mut Context<Self>) {
        self.open_parts
            .update(cx, |state, _| state.close(SETTINGS_PART_ID));
    }

    fn is_top(&self, cx: &Context<Self>) -> bool {
        self.open_parts
            .read_with(cx, |state, _| state.top() == Some(SETTINGS_PART_ID))
    }

    fn close_from_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_dialog(window, cx);
        self.finish_close(window, cx, true);
    }

    fn finish_close(&mut self, window: &mut Window, cx: &mut Context<Self>, restore: bool) {
        let previous = self.model.is_open().then_some(self.model.page());
        self.model = self.model.close();
        self.transition_page(previous, None, cx);
        self.press_on_dim = false;
        self.reset_search(window, cx);
        let page_bar = self.page_bar.clone();
        page_bar.update(cx, |bar, cx| bar.cancel_drag(cx));
        let nav_bar = self.nav_bar.clone();
        nav_bar.update(cx, |bar, cx| bar.cancel_drag(cx));
        if restore {
            self.focus_return
                .restore_visible_or(&self.fallback_focus, window, cx);
        }
        cx.notify();
    }

    fn ensure_subscription(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self._subscriptions.is_empty() {
            return;
        }
        let dialog = self.dialog.clone();
        let subscription = cx.subscribe_in(
            &dialog,
            window,
            |this: &mut SettingsScreen,
             _dialog: &Entity<DialogView>,
             event: &DialogEvent,
             window: &mut Window,
             cx: &mut Context<SettingsScreen>| {
                if matches!(event, DialogEvent::Confirmed) {
                    this.restore_defaults(cx);
                    this.close_dialog(window, cx);
                }
            },
        );
        self._subscriptions.push(subscription);
    }

    fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = self.dialog.clone();
        if dialog.read_with(cx, |dialog, _| dialog.is_open()) {
            dialog.update(cx, |dialog, cx| dialog.close(window, cx));
        }
    }

    pub(crate) fn select_page(&mut self, page: SettingsPageId, cx: &mut Context<Self>) {
        let previous = self.model.page();
        self.model = self.model.select(page);
        let next = self.model.page();
        self.pending_scroll.clear();
        self.search.pending_focus = None;
        if previous != next {
            self.transition_page(Some(previous), Some(next), cx);
            if !matches!(
                next,
                SettingsPageId::Providers | SettingsPageId::KeyboardBindings
            ) {
                self.page_scroll.set_offset(point(px(0.0), px(0.0)));
            }
        }
        cx.notify();
    }

    fn transition_page(
        &mut self,
        previous: Option<SettingsPageId>,
        next: Option<SettingsPageId>,
        cx: &mut Context<Self>,
    ) {
        if previous == next {
            return;
        }
        match previous {
            Some(SettingsPageId::Providers) => {
                self.providers_page.update(cx, |p, cx| p.leave_page(cx));
            }
            Some(SettingsPageId::KeyboardBindings) => {
                self.keyboard_bindings_page
                    .update(cx, |p, cx| p.leave_page(cx));
            }
            _ => {}
        }
        match next {
            Some(SettingsPageId::Providers) => {
                self.providers_page.update(cx, |p, cx| p.open_page(cx));
            }
            Some(SettingsPageId::KeyboardBindings) => {
                self.keyboard_bindings_page
                    .update(cx, |p, cx| p.open_page(cx));
            }
            _ => {}
        }
    }

    fn on_capture_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dialog.read(cx).is_open()
            || self.keyboard_bindings_page.read(cx).is_recording()
            || !is_plain_tab_key(event)
            || crate::text_field::text_field_composition_open(window, cx)
        {
            return;
        }
        cx.stop_propagation();
        self.cycle_focus_with_extra(window, cx, event.keystroke.modifiers.shift, &[]);
    }

    fn cycle_focus_with_extra(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        backwards: bool,
        extra: &[FocusHandle],
    ) {
        let preferences = current_preferences(cx);
        let entries = self.focus_entries(&preferences, cx);
        let mut handles: Vec<FocusHandle> =
            entries.iter().map(|entry| entry.handle.clone()).collect();
        handles.extend(extra.iter().cloned());
        let Some(next) = cycle_focus_handles(&handles, backwards, window, cx) else {
            return;
        };
        if let Some(entry) = entries.get(next) {
            match entry.scroll {
                Some(ScrollTarget::Nav(key)) => self.nav_pending_scroll.request_key(key),
                Some(ScrollTarget::Page(index)) => self.page_scroll.scroll_to_item(index),
                Some(ScrollTarget::Overlay(index)) => {
                    self.search.overlay_scroll.scroll_to_item(index)
                }
                None => {}
            }
            cx.notify();
        }
    }

    fn focus_entries(&self, preferences: &DevicePreferences, cx: &App) -> Vec<FocusEntry> {
        self.search_focus_entries(preferences, cx)
    }

    pub(crate) fn page_focus_entries(&self, preferences: &DevicePreferences) -> Vec<FocusEntry> {
        match self.model.page() {
            SettingsPageId::BasicPreferences => {
                let mut entries: Vec<FocusEntry> = focus_entries_at(&self.language_focus, 1)
                    .chain(focus_entries_at(&self.clock_focus, 2))
                    .collect();
                if preferences.can_restore_defaults() {
                    entries.push(FocusEntry {
                        handle: self.restore_focus.clone(),
                        scroll: Some(ScrollTarget::Page(3)),
                    });
                }
                entries
            }
            SettingsPageId::LookSettings => focus_entries_at(&self.look_focus, 1).collect(),
            SettingsPageId::ComposerPreferences => focus_entries_at(&self.send_focus, 1).collect(),
            SettingsPageId::KeyboardBindings | SettingsPageId::Providers => Vec::new(),
        }
    }

    pub(crate) fn nav_focus_for(&self, id: SettingsPageId) -> &FocusHandle {
        available_pages()
            .iter()
            .zip(self.nav_focus.iter())
            .find(|(def, _)| def.id == id)
            .map(|(_, focus)| focus)
            .unwrap_or(&self.focus_handle)
    }

    fn render_nav(
        &self,
        theme: &Theme,
        narrow: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = if narrow {
            SETTINGS_NAV_STRIP_WIDTH
        } else {
            SETTINGS_NAV_WIDTH
        };
        let body = self.render_search_nav_body(theme, narrow, &self.nav_scroll, window, cx);
        settings_scroll::nav_wrapper(theme, width, body)
    }

    fn nav_item_scroll_probe(&self, page: SettingsPageId) -> AnyElement {
        settings_scroll::row_scroll_probe_key(
            ScrollRowKey::NavPage(page),
            self.nav_scroll.clone(),
            self.nav_bar.clone(),
            self.nav_pending_scroll.clone(),
            CONTENT_GAP,
        )
    }

    pub(crate) fn render_nav_item(
        &self,
        theme: &Theme,
        page: SettingsPageDef,
        focus: &FocusHandle,
        narrow: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = self.model.page() == page.id;
        let key = page.id.key();
        let background = if selected {
            theme.palette.selection_background
        } else {
            theme.palette.panel
        };
        let element = div()
            .id(format!("settings-nav-{key}"))
            .debug_selector(move || format!("settings-nav-{key}"))
            .role(Role::Button)
            .aria_selected(selected)
            .relative()
            .flex()
            .items_center()
            .h(px(SETTINGS_NAV_ITEM_HEIGHT))
            .w_full()
            .px(px(CONTROL_PADDING_X))
            .bg(rgb(background))
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.foreground))
            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                this.select_page(page.id, cx);
            }))
            .child(nav_item_content(page, narrow))
            .child(self.nav_item_scroll_probe(page.id));
        let element = label_nav_item(element, key, page.title, focus, narrow);
        let origin = window_focus_origin(window, cx);
        apply_control_look(
            element,
            Some(focus),
            ControlLook::row(theme.palette, origin, true),
        )
        .into_any_element()
    }

    fn render_page(
        &self,
        theme: &Theme,
        preferences: &DevicePreferences,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = match self.model.page() {
            SettingsPageId::BasicPreferences => {
                settings_basic_page::render(self, theme, preferences, window, cx)
            }
            SettingsPageId::LookSettings => {
                settings_look_page::render(self, theme, preferences, window, cx)
            }
            SettingsPageId::ComposerPreferences => {
                settings_composer_page::render(self, theme, preferences, window, cx)
            }
            SettingsPageId::KeyboardBindings => {
                return self.keyboard_bindings_page.clone().into_any_element();
            }
            SettingsPageId::Providers => {
                return self.providers_page.clone().into_any_element();
            }
        };
        let source = ScrollSource::Handle(self.page_scroll.clone());
        settings_scroll::page_wrapper(
            body,
            source,
            self.page_bar.clone(),
            self.pending_scroll.clone(),
            cx,
        )
    }

    fn render_close_button(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let origin = window_focus_origin(window, cx);
        let element = div()
            .id(SETTINGS_CLOSE_ID)
            .debug_selector(|| SETTINGS_CLOSE_ID.to_string())
            .role(Role::Button)
            .aria_label(texts::CLOSE_ARIA_LABEL)
            .px(px(CONTROL_PADDING_X))
            .py(px(CONTROL_PADDING_Y))
            .border_1()
            .border_color(rgb(theme.palette.border))
            .rounded_sm()
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.foreground))
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
            .child(texts::CLOSE_LABEL);
        let look = ControlLook::button(theme.palette, origin, true);
        apply_control_look(element, Some(&self.close_focus), look).into_any_element()
    }

    fn render_header(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id(SETTINGS_HEADER_ID)
            .debug_selector(|| SETTINGS_HEADER_ID.to_string())
            .flex()
            .items_center()
            .justify_between()
            .h(px(SETTINGS_HEADER_HEIGHT))
            .px(px(SETTINGS_CONTENT_PADDING))
            .border_b_1()
            .border_color(rgb(theme.palette.border))
            .child(heading_text(theme, texts::SCREEN_TITLE))
            .child(self.render_close_button(theme, window, cx))
            .into_any_element()
    }

    fn render_screen(
        &self,
        theme: &Theme,
        preferences: &DevicePreferences,
        frame: SettingsFrame,
        narrow: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .child(self.render_nav(theme, narrow, window, cx))
            .child(self.render_page(theme, preferences, window, cx))
            .child(self.render_narrow_search_overlay(theme, frame, narrow, window, cx));
        div()
            .id(SETTINGS_SCREEN_ID)
            .debug_selector(|| SETTINGS_SCREEN_ID.to_string())
            .occlude()
            .role(Role::Dialog)
            .aria_label(texts::SCREEN_TITLE)
            .absolute()
            .left(px(frame.x))
            .top(px(frame.y))
            .w(px(frame.width))
            .h(px(frame.height))
            .track_focus(&self.focus_handle)
            .capture_key_down(cx.listener(SettingsScreen::on_capture_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|t, _, _, _| t.press_on_dim = false),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|t, _, _, _| t.press_on_dim = false),
            )
            .flex()
            .flex_col()
            .bg(rgb(theme.palette.panel))
            .border_1()
            .border_color(rgb(theme.palette.border))
            .child(self.render_header(theme, window, cx))
            .child(body)
            .into_any_element()
    }

    fn render_layer(
        &self,
        theme: &Theme,
        preferences: &DevicePreferences,
        frame: SettingsFrame,
        narrow: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let backdrop = div()
            .id(SETTINGS_BACKDROP_ID)
            .debug_selector(|| SETTINGS_BACKDROP_ID.to_string())
            .occlude()
            .absolute()
            .top(px(TOP_BAR_HEIGHT))
            .left(px(0.0))
            .right(px(0.0))
            .bottom(px(0.0))
            .bg(rgba(OVERLAY_DIM_RGBA))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.press_on_dim = true),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if std::mem::take(&mut this.press_on_dim) {
                        this.close(window, cx);
                    }
                }),
            );
        div()
            .absolute()
            .top(px(0.0))
            .left(px(0.0))
            .size_full()
            .child(backdrop)
            .child(self.render_screen(theme, preferences, frame, narrow, window, cx))
            .child(self.dialog.clone())
            .into_any_element()
    }
}

impl Render for SettingsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.model.is_open() {
            return div().into_any_element();
        }
        sync_focus_origin(window, cx);
        window.defer(cx, |w, cx| {
            let _ = restore_pending_focus_if_returned(w, cx);
        });
        let (theme, prefs) = (current_theme(cx), current_preferences(cx));
        let vp = crate::window_frame::content_viewport_size_for_window(window, cx);
        let (w, h) = (vp.width.as_f32(), vp.height.as_f32());
        let frame = SettingsFrame::for_window(w, h);
        let narrow = is_narrow_navigation(w);
        self.sync_search_for_render(narrow, frame, window, cx);
        self.pending_scroll
            .expire_after_layout_of(self.model.page(), window, cx);
        self.nav_pending_scroll.expire_after_nav_layout(window, cx);
        self.render_layer(&theme, &prefs, frame, narrow, window, cx)
    }
}

fn label_nav_item(
    element: gpui::Stateful<gpui::Div>,
    key: &str,
    title: &'static str,
    focus: &FocusHandle,
    narrow: bool,
) -> gpui::Stateful<gpui::Div> {
    if narrow {
        with_sign_control_hint(
            element,
            format!("settings-nav-{key}"),
            title,
            None,
            Some(focus),
            true,
        )
    } else {
        element.aria_label(title)
    }
}

pub(crate) fn current_preferences(cx: &App) -> DevicePreferences {
    cx.try_global::<DevicePreferences>()
        .copied()
        .unwrap_or_default()
}

fn apply_preferences(
    next: DevicePreferences,
    changed: DeviceSetting,
    cx: &mut Context<SettingsScreen>,
) {
    cx.set_global(next);
    apply_theme(cx, &next);
    save_preferences_now(cx, next, changed);
}
