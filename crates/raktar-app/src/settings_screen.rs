//! GPUI settings screen modal of spec 15 B1 to B4, B213 to B218 and B39 to B40.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, FocusHandle, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseUpEvent, Render, Role, ScrollHandle, Subscription, Window,
    div, px, rgb, rgba,
};

use crate::app_lifecycle::save_preferences_now;
use crate::appearance::apply_theme;
use crate::control_look::{
    ControlLook, apply_control_look, control_focus_handle, current_focus_origin,
    cycle_focus_handles, is_plain_tab_key, restore_pending_focus_if_returned, sync_focus_origin,
};
use crate::dialog::{Dialog, DialogEvent, DialogView};
use crate::focus_return::FocusReturn;
use crate::main_window::{current_theme, heading_text};
use crate::open_parts_state::{CloseHandler, OpenPartsState};
use crate::preferences::{DevicePreferences, DeviceSetting};
use crate::providers_page::ProvidersPage;
use crate::scroll_bar_view::{ScrollBarView, ScrollSource};
use crate::settings_basic_page;
use crate::settings_composer_page;
use crate::settings_look_page;
use crate::settings_model::{
    APPEARANCE_MODES, CLOCK_FORMATS, INTERFACE_LANGUAGES, PreferenceChoice, SEND_SHORTCUTS,
    SettingsFrame, SettingsGroup, SettingsModel, SettingsPageDef, SettingsPageId, available_pages,
    is_narrow_navigation, pages_in_group, restore_dialog_text,
};
use crate::settings_scroll;
use crate::settings_texts as texts;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, OVERLAY_DIM_RGBA, SETTINGS_CONTENT_PADDING,
    SETTINGS_HEADER_HEIGHT, SETTINGS_NAV_ITEM_HEIGHT, SETTINGS_NAV_STRIP_WIDTH, SETTINGS_NAV_WIDTH,
    TEXT_SIZE_BODY, TOP_BAR_HEIGHT, Theme,
};

const SETTINGS_PART_ID: &str = "settings-screen";
const SETTINGS_SCREEN_ID: &str = "settings-screen";
const SETTINGS_BACKDROP_ID: &str = "settings-backdrop";
const SETTINGS_HEADER_ID: &str = "settings-header";
const SETTINGS_CLOSE_ID: &str = "settings-close";

type PageDraw =
    fn(&SettingsScreen, &Theme, &DevicePreferences, &mut Context<SettingsScreen>) -> AnyElement;

struct SettingsPageEntry {
    def: SettingsPageDef,
    draw: PageDraw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrollTarget {
    Nav(usize),
    Page(usize),
}

struct FocusEntry {
    handle: FocusHandle,
    scroll: Option<ScrollTarget>,
}

fn page_entries() -> Vec<SettingsPageEntry> {
    available_pages()
        .iter()
        .copied()
        .map(|def| SettingsPageEntry {
            def,
            draw: page_drawer(def.id),
        })
        .collect()
}

fn page_drawer(id: SettingsPageId) -> PageDraw {
    match id {
        SettingsPageId::BasicPreferences => settings_basic_page::render,
        SettingsPageId::LookSettings => settings_look_page::render,
        SettingsPageId::ComposerPreferences => settings_composer_page::render,
        SettingsPageId::KeyboardBindings => render_missing_page,
        SettingsPageId::Providers => render_providers_page,
    }
}

fn render_missing_page(
    _screen: &SettingsScreen,
    _theme: &Theme,
    _preferences: &DevicePreferences,
    _cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    div().into_any_element()
}

fn render_providers_page(
    screen: &SettingsScreen,
    _theme: &Theme,
    _preferences: &DevicePreferences,
    _cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    screen.providers_page.clone().into_any_element()
}

pub struct SettingsScreen {
    pub(crate) model: SettingsModel,
    pub(crate) dialog: Entity<DialogView>,
    providers_page: Entity<ProvidersPage>,
    focus_handle: FocusHandle,
    close_focus: FocusHandle,
    nav_focus: Vec<FocusHandle>,
    pub(crate) look_focus: Vec<FocusHandle>,
    pub(crate) language_focus: Vec<FocusHandle>,
    pub(crate) clock_focus: Vec<FocusHandle>,
    pub(crate) send_focus: Vec<FocusHandle>,
    pub(crate) restore_focus: FocusHandle,
    pub(crate) page_scroll: ScrollHandle,
    nav_scroll: ScrollHandle,
    page_bar: Entity<ScrollBarView>,
    nav_bar: Entity<ScrollBarView>,
    fallback_focus: FocusHandle,
    focus_return: FocusReturn,
    open_parts: Entity<OpenPartsState>,
    press_on_dim: bool,
    _subscriptions: Vec<Subscription>,
}

impl SettingsScreen {
    pub fn new(
        cx: &mut Context<Self>,
        open_parts: Entity<OpenPartsState>,
        fallback_focus: FocusHandle,
    ) -> Self {
        let dialog_parts = open_parts.clone();
        let dialog = cx.new(move |cx| DialogView::new(cx, dialog_parts));
        let page_parts = open_parts.clone();
        let providers_page = cx.new(move |cx| ProvidersPage::new(cx, page_parts));
        let (page_scroll, nav_scroll, page_bar, nav_bar) = settings_scroll::scroll_parts(cx);
        Self {
            model: SettingsModel::new(),
            dialog,
            providers_page,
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

    pub fn has_keyboard_focus(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    pub(crate) fn dialog_is_open(&self, cx: &App) -> bool {
        self.dialog.read(cx).is_open()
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
        let was_providers = self.model.is_open() && self.model.page() == SettingsPageId::Providers;
        if !self.model.is_open() {
            self.focus_return.remember(window, cx);
        }
        self.model = SettingsModel::new().open(entry);
        if was_providers && self.model.page() != SettingsPageId::Providers {
            self.providers_page
                .update(cx, |page, cx| page.leave_page(cx));
        }
        self.press_on_dim = false;
        self.ensure_subscription(window, cx);
        self.open_part(cx);
        if self.model.page() == SettingsPageId::Providers {
            self.providers_page
                .update(cx, |page, cx| page.open_page(cx));
        }
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.model.is_open() {
            return;
        }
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
        let left_providers = self.model.is_open() && self.model.page() == SettingsPageId::Providers;
        self.model = self.model.close();
        if left_providers {
            self.providers_page
                .update(cx, |page, cx| page.leave_page(cx));
        }
        self.press_on_dim = false;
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

    fn select_page(&mut self, page: SettingsPageId, cx: &mut Context<Self>) {
        let previous = self.model.page();
        self.model = self.model.select(page);
        let next = self.model.page();
        if previous != next {
            if previous == SettingsPageId::Providers {
                self.providers_page
                    .update(cx, |page, cx| page.leave_page(cx));
            }
            if next == SettingsPageId::Providers {
                self.providers_page
                    .update(cx, |page, cx| page.open_page(cx));
            }
        }
        cx.notify();
    }

    fn on_capture_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dialog.read(cx).is_open() || !is_plain_tab_key(event) {
            return;
        }
        cx.stop_propagation();
        self.cycle_focus(window, cx, event.keystroke.modifiers.shift);
    }

    fn cycle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>, backwards: bool) {
        let preferences = current_preferences(cx);
        let entries = self.focus_entries(&preferences, cx);
        let handles: Vec<FocusHandle> = entries.iter().map(|entry| entry.handle.clone()).collect();
        let Some(next) = cycle_focus_handles(&handles, backwards, window, cx) else {
            return;
        };
        if let Some(entry) = entries.get(next) {
            match entry.scroll {
                Some(ScrollTarget::Nav(index)) => self.nav_scroll.scroll_to_item(index),
                Some(ScrollTarget::Page(index)) => self.page_scroll.scroll_to_item(index),
                None => {}
            }
            cx.notify();
        }
    }

    fn focus_entries(&self, preferences: &DevicePreferences, cx: &App) -> Vec<FocusEntry> {
        let mut entries = vec![FocusEntry {
            handle: self.close_focus.clone(),
            scroll: None,
        }];
        let mut nav_child = 0;
        for group in SettingsGroup::ALL {
            let pages = pages_in_group(group);
            if pages.is_empty() {
                continue;
            }
            nav_child += 1;
            for page in pages {
                entries.push(FocusEntry {
                    handle: self.nav_focus_for(page.id).clone(),
                    scroll: Some(ScrollTarget::Nav(nav_child)),
                });
                nav_child += 1;
            }
        }
        entries.extend(self.page_focus_entries(preferences));
        if self.model.page() == SettingsPageId::Providers {
            let stops = self
                .providers_page
                .read_with(cx, |page, cx| page.tab_stops(cx));
            entries.extend(stops.into_iter().map(|handle| FocusEntry {
                handle,
                scroll: None,
            }));
        }
        entries
    }

    fn page_focus_entries(&self, preferences: &DevicePreferences) -> Vec<FocusEntry> {
        let mut entries = Vec::new();
        match self.model.page() {
            SettingsPageId::BasicPreferences => {
                entries.extend(self.language_focus.iter().map(|handle| FocusEntry {
                    handle: handle.clone(),
                    scroll: Some(ScrollTarget::Page(1)),
                }));
                entries.extend(self.clock_focus.iter().map(|handle| FocusEntry {
                    handle: handle.clone(),
                    scroll: Some(ScrollTarget::Page(2)),
                }));
                if preferences.can_restore_defaults() {
                    entries.push(FocusEntry {
                        handle: self.restore_focus.clone(),
                        scroll: Some(ScrollTarget::Page(3)),
                    });
                }
            }
            SettingsPageId::LookSettings => {
                entries.extend(self.look_focus.iter().map(|handle| FocusEntry {
                    handle: handle.clone(),
                    scroll: Some(ScrollTarget::Page(1)),
                }));
            }
            SettingsPageId::ComposerPreferences => {
                entries.extend(self.send_focus.iter().map(|handle| FocusEntry {
                    handle: handle.clone(),
                    scroll: Some(ScrollTarget::Page(1)),
                }));
            }
            SettingsPageId::KeyboardBindings | SettingsPageId::Providers => {}
        }
        entries
    }

    fn nav_focus_for(&self, id: SettingsPageId) -> &FocusHandle {
        available_pages()
            .iter()
            .zip(self.nav_focus.iter())
            .find(|(def, _)| def.id == id)
            .map(|(_, focus)| focus)
            .unwrap_or(&self.focus_handle)
    }

    fn render_nav(&self, theme: &Theme, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let width = if narrow {
            SETTINGS_NAV_STRIP_WIDTH
        } else {
            SETTINGS_NAV_WIDTH
        };
        let mut column = div()
            .id("settings-nav-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .min_h(px(0.0))
            .py(px(SETTINGS_CONTENT_PADDING))
            .overflow_y_scroll()
            .track_scroll(&self.nav_scroll);
        for group in SettingsGroup::ALL {
            let pages = pages_in_group(group);
            if pages.is_empty() {
                continue;
            }
            column = column.child(render_group_heading(theme, group, narrow));
            for page in pages {
                let focus = self.nav_focus_for(page.id);
                column = column.child(self.render_nav_item(theme, page, focus, narrow, cx));
            }
        }
        settings_scroll::nav_wrapper(
            theme,
            width,
            column,
            ScrollSource::Handle(self.nav_scroll.clone()),
            self.nav_bar.clone(),
            cx,
        )
    }

    fn render_nav_item(
        &self,
        theme: &Theme,
        page: SettingsPageDef,
        focus: &FocusHandle,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = self.model.page() == page.id;
        let key = page.id.key();
        let click = cx.listener(
            move |this: &mut SettingsScreen, _: &ClickEvent, _window, cx| {
                this.select_page(page.id, cx);
            },
        );
        let background = if selected {
            theme.palette.selection_background
        } else {
            theme.palette.panel
        };
        let content = nav_item_content(page, narrow);
        let origin = current_focus_origin(cx);
        let element = div()
            .id(format!("settings-nav-{key}"))
            .debug_selector(move || format!("settings-nav-{key}"))
            .role(Role::Button)
            .aria_label(page.title)
            .aria_selected(selected)
            .flex()
            .items_center()
            .h(px(SETTINGS_NAV_ITEM_HEIGHT))
            .w_full()
            .px(px(CONTROL_PADDING_X))
            .bg(rgb(background))
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.foreground))
            .on_click(click)
            .child(content);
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
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = self.model.page();
        let entries = page_entries();
        let body = match entries.iter().find(|entry| entry.def.id == page) {
            Some(entry) => (entry.draw)(self, theme, preferences, cx),
            None => div().into_any_element(),
        };
        if page == SettingsPageId::Providers {
            return body;
        }
        settings_scroll::page_wrapper(
            body,
            ScrollSource::Handle(self.page_scroll.clone()),
            self.page_bar.clone(),
            cx,
        )
    }

    fn render_close_button(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let click = cx.listener(|this: &mut SettingsScreen, _: &ClickEvent, window, cx| {
            this.close(window, cx);
        });
        let border = theme.palette.border;
        let origin = current_focus_origin(cx);
        let element = div()
            .id(SETTINGS_CLOSE_ID)
            .debug_selector(|| SETTINGS_CLOSE_ID.to_string())
            .role(Role::Button)
            .aria_label(texts::CLOSE_ARIA_LABEL)
            .px(px(CONTROL_PADDING_X))
            .py(px(CONTROL_PADDING_Y))
            .border_1()
            .border_color(rgb(border))
            .rounded_sm()
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.foreground))
            .on_click(click)
            .child(texts::CLOSE_LABEL);
        apply_control_look(
            element,
            Some(&self.close_focus),
            ControlLook::button(theme.palette, origin, true),
        )
        .into_any_element()
    }

    fn render_header(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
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
            .child(self.render_close_button(theme, cx))
            .into_any_element()
    }

    fn render_screen(
        &self,
        theme: &Theme,
        preferences: &DevicePreferences,
        frame: SettingsFrame,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let screen_down = cx.listener(
            |this: &mut SettingsScreen, _: &MouseDownEvent, _window, _cx| {
                this.press_on_dim = false;
            },
        );
        let screen_up = cx.listener(
            |this: &mut SettingsScreen, _: &MouseUpEvent, _window, _cx| {
                this.press_on_dim = false;
            },
        );
        let body = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .child(self.render_nav(theme, narrow, cx))
            .child(self.render_page(theme, preferences, cx));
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
            .on_mouse_down(MouseButton::Left, screen_down)
            .on_mouse_up(MouseButton::Left, screen_up)
            .flex()
            .flex_col()
            .bg(rgb(theme.palette.panel))
            .border_1()
            .border_color(rgb(theme.palette.border))
            .child(self.render_header(theme, cx))
            .child(body)
            .into_any_element()
    }

    fn render_layer(
        &self,
        theme: &Theme,
        preferences: &DevicePreferences,
        frame: SettingsFrame,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let backdrop_down = cx.listener(
            |this: &mut SettingsScreen, _: &MouseDownEvent, _window, _cx| {
                this.press_on_dim = true;
            },
        );
        let backdrop_up = cx.listener(|this: &mut SettingsScreen, _: &MouseUpEvent, window, cx| {
            if this.press_on_dim {
                this.press_on_dim = false;
                this.close(window, cx);
            }
        });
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
            .on_mouse_down(MouseButton::Left, backdrop_down)
            .on_mouse_up(MouseButton::Left, backdrop_up);
        let screen = self.render_screen(theme, preferences, frame, narrow, cx);
        div()
            .absolute()
            .top(px(0.0))
            .left(px(0.0))
            .size_full()
            .child(backdrop)
            .child(screen)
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
        window.defer(cx, |window, cx| {
            let _ = restore_pending_focus_if_returned(window, cx);
        });
        let theme = current_theme(cx);
        let preferences = current_preferences(cx);
        let width = window.viewport_size().width.as_f32();
        let height = window.viewport_size().height.as_f32();
        let frame = SettingsFrame::for_window(width, height);
        let narrow = is_narrow_navigation(width);
        self.render_layer(&theme, &preferences, frame, narrow, cx)
    }
}

fn focus_list(count: usize, cx: &mut App) -> Vec<FocusHandle> {
    (0..count).map(|_| control_focus_handle(cx)).collect()
}

fn nav_item_content(page: SettingsPageDef, narrow: bool) -> AnyElement {
    if narrow {
        return div().child(page.icon).into_any_element();
    }
    div()
        .flex()
        .items_center()
        .gap(px(CONTENT_GAP))
        .child(page.icon)
        .child(page.title)
        .into_any_element()
}

fn render_group_heading(theme: &Theme, group: SettingsGroup, narrow: bool) -> AnyElement {
    if group.has_visible_heading() && !narrow {
        return div()
            .id(format!("settings-group-visible-{}", group.title()))
            .role(Role::Heading)
            .aria_label(group.title())
            .px(px(CONTROL_PADDING_X))
            .py(px(CONTROL_PADDING_Y))
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.muted_foreground))
            .child(group.title())
            .into_any_element();
    }
    div()
        .id(format!("settings-group-{}", group.title()))
        .role(Role::Heading)
        .aria_label(group.title())
        .h(px(0.0))
        .overflow_hidden()
        .into_any_element()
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
