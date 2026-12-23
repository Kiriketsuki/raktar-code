//! GPUI settings screen modal of spec 15 B1 to B4, B213 to B218 and B39 to B40.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, FocusHandle, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseUpEvent, Render, Role, Subscription, Window, div, px, rgb,
    rgba,
};

use crate::appearance::apply_theme;
use crate::dialog::{Dialog, DialogEvent, DialogView};
use crate::focus_return::FocusReturn;
use crate::main_window::{AppRuntime, current_theme, heading_text};
use crate::open_parts_state::{CloseHandler, OpenPartsState};
use crate::preferences::{DevicePreferences, DeviceSetting};
use crate::settings_basic_page;
use crate::settings_composer_page;
use crate::settings_look_page;
use crate::settings_model::{
    APPEARANCE_MODES, CLOCK_FORMATS, INTERFACE_LANGUAGES, PreferenceChoice, SEND_SHORTCUTS,
    SettingsFrame, SettingsGroup, SettingsModel, SettingsPageDef, SettingsPageId, available_pages,
    is_narrow_navigation, pages_in_group, restore_dialog_text,
};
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
const SETTINGS_NAV_ID: &str = "settings-nav";
const SETTINGS_CLOSE_ID: &str = "settings-close";

type PageDraw =
    fn(&SettingsScreen, &Theme, &DevicePreferences, &mut Context<SettingsScreen>) -> AnyElement;

struct SettingsPageEntry {
    def: SettingsPageDef,
    draw: PageDraw,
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
        SettingsPageId::KeyboardBindings | SettingsPageId::Providers => render_missing_page,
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

pub struct SettingsScreen {
    pub(crate) model: SettingsModel,
    pub(crate) dialog: Entity<DialogView>,
    focus_handle: FocusHandle,
    close_focus: FocusHandle,
    nav_focus: Vec<FocusHandle>,
    pub(crate) look_focus: Vec<FocusHandle>,
    pub(crate) language_focus: Vec<FocusHandle>,
    pub(crate) clock_focus: Vec<FocusHandle>,
    pub(crate) send_focus: Vec<FocusHandle>,
    pub(crate) restore_focus: FocusHandle,
    fallback_focus: FocusHandle,
    focus_return: FocusReturn,
    open_parts: Entity<OpenPartsState>,
    press_on_dim: bool,
    restore_pending: bool,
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
        let subscription = cx.subscribe(
            &dialog,
            |this: &mut SettingsScreen, _dialog: Entity<DialogView>, event: &DialogEvent, cx| {
                if matches!(event, DialogEvent::Confirmed) {
                    this.restore_pending = true;
                    cx.notify();
                }
            },
        );
        Self {
            model: SettingsModel::new(),
            dialog,
            focus_handle: cx.focus_handle().tab_stop(true),
            close_focus: cx.focus_handle(),
            nav_focus: available_pages()
                .iter()
                .map(|_| cx.focus_handle())
                .collect(),
            look_focus: APPEARANCE_MODES.iter().map(|_| cx.focus_handle()).collect(),
            language_focus: INTERFACE_LANGUAGES
                .iter()
                .map(|_| cx.focus_handle())
                .collect(),
            clock_focus: CLOCK_FORMATS.iter().map(|_| cx.focus_handle()).collect(),
            send_focus: SEND_SHORTCUTS.iter().map(|_| cx.focus_handle()).collect(),
            restore_focus: cx.focus_handle(),
            fallback_focus,
            focus_return: FocusReturn::new(),
            open_parts,
            press_on_dim: false,
            restore_pending: false,
            _subscriptions: vec![subscription],
        }
    }

    pub const fn is_open(&self) -> bool {
        self.model.is_open()
    }

    pub fn has_keyboard_focus(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    pub fn open(
        &mut self,
        entry: Option<SettingsPageId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.model.is_open() {
            self.focus_return.remember(window, cx);
        }
        self.model = SettingsModel::new().open(entry);
        self.press_on_dim = false;
        self.restore_pending = false;
        self.open_part(cx);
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

    pub(crate) fn check_pending_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.restore_pending {
            return;
        }
        self.restore_pending = false;
        self.restore_defaults(cx);
        self.close_dialog(window, cx);
    }

    pub(crate) fn change_preference(&mut self, choice: PreferenceChoice, cx: &mut Context<Self>) {
        let previous = current_preferences(cx);
        let next = choice.apply(previous);
        if next == previous {
            return;
        }
        apply_preferences(previous, next, choice.setting(), cx);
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
        let updated = dialog.update(cx, |dialog, cx| dialog.open(model, window, cx));
        if updated.is_err() {
            // The dialog entity is gone, so there is no dialog to open.
        }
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
        apply_preferences(previous, next, changed, cx);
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
            .unwrap_or(false)
    }

    fn close_from_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_dialog(window, cx);
        self.finish_close(window, cx, true);
    }

    fn finish_close(&mut self, window: &mut Window, cx: &mut Context<Self>, restore: bool) {
        self.model = self.model.close();
        self.press_on_dim = false;
        self.restore_pending = false;
        if restore {
            self.focus_return
                .restore_visible_or(&self.fallback_focus, window, cx);
        }
        cx.notify();
    }

    fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = self.dialog.clone();
        if dialog
            .read_with(cx, |dialog, _| dialog.is_open())
            .unwrap_or(false)
        {
            let updated = dialog.update(cx, |dialog, cx| dialog.close(window, cx));
            if updated.is_err() {
                // The dialog entity is gone, so there is no dialog to close.
            }
        }
    }

    fn select_page(&mut self, page: SettingsPageId, cx: &mut Context<Self>) {
        self.model = self.model.select(page);
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key.as_str() != "tab" {
            return;
        }
        cx.stop_propagation();
        let backwards = event.keystroke.modifiers.shift;
        self.cycle_focus(window, cx, backwards);
    }

    fn cycle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>, backwards: bool) {
        let preferences = current_preferences(cx);
        let order = self.focus_order(&preferences);
        if order.is_empty() {
            return;
        }
        let current = order.iter().position(|handle| handle.is_focused(window));
        let next = match current {
            Some(index) if backwards => (index + order.len() - 1) % order.len(),
            Some(index) => (index + 1) % order.len(),
            None => 0,
        };
        if let Some(handle) = order.get(next) {
            window.focus(handle, cx);
        }
    }

    fn focus_order(&self, preferences: &DevicePreferences) -> Vec<&FocusHandle> {
        let mut order = vec![&self.focus_handle, &self.close_focus];
        order.extend(self.nav_focus.iter());
        match self.model.page() {
            SettingsPageId::BasicPreferences => {
                order.extend(self.language_focus.iter());
                order.extend(self.clock_focus.iter());
                if preferences.can_restore_defaults() {
                    order.push(&self.restore_focus);
                }
            }
            SettingsPageId::LookSettings => order.extend(self.look_focus.iter()),
            SettingsPageId::ComposerPreferences => order.extend(self.send_focus.iter()),
            SettingsPageId::KeyboardBindings | SettingsPageId::Providers => {}
        }
        order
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
            .id(SETTINGS_NAV_ID)
            .debug_selector(|| SETTINGS_NAV_ID.to_string())
            .role(Role::Navigation)
            .aria_label(texts::SCREEN_TITLE)
            .flex()
            .flex_col()
            .flex_none()
            .w(px(width))
            .h_full()
            .py(px(SETTINGS_CONTENT_PADDING))
            .border_r_1()
            .border_color(rgb(theme.palette.border));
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
        column.into_any_element()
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
        div()
            .id(format!("settings-nav-{key}"))
            .debug_selector(move || format!("settings-nav-{key}"))
            .track_focus(focus)
            .tab_stop(true)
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
            .child(content)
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
        match entries.iter().find(|entry| entry.def.id == page) {
            Some(entry) => (entry.draw)(self, theme, preferences, cx),
            None => div().into_any_element(),
        }
    }

    fn render_close_button(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let click = cx.listener(|this: &mut SettingsScreen, _: &ClickEvent, window, cx| {
            this.close(window, cx);
        });
        let border = theme.palette.border;
        div()
            .id(SETTINGS_CLOSE_ID)
            .debug_selector(|| SETTINGS_CLOSE_ID.to_string())
            .track_focus(&self.close_focus)
            .tab_stop(true)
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
            .child(texts::CLOSE_LABEL)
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
            .on_key_down(cx.listener(SettingsScreen::on_key_down))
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
        self.check_pending_restore(window, cx);
        if !self.model.is_open() {
            return div().into_any_element();
        }
        let theme = current_theme(cx);
        let preferences = current_preferences(cx);
        let width = window.viewport_size().width.as_f32();
        let height = window.viewport_size().height.as_f32();
        let frame = SettingsFrame::for_window(width, height);
        let narrow = is_narrow_navigation(width);
        self.render_layer(&theme, &preferences, frame, narrow, cx)
    }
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
    previous: DevicePreferences,
    next: DevicePreferences,
    changed: DeviceSetting,
    cx: &mut Context<SettingsScreen>,
) {
    cx.set_global(next);
    apply_theme(cx, &next);
    if cx.has_global::<AppRuntime>() {
        cx.global_mut::<AppRuntime>()
            .state_writer
            .save_preferences_now(previous, next, changed);
    }
}
