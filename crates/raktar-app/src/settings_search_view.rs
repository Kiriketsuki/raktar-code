//! GPUI settings search rendering for wide navigation and narrow overlay.
//! Spec 15 B5, B6, B218, E7, A2 and A67.

use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, Context, Entity, FocusHandle, KeyDownEvent, MouseButton, Role,
    ScrollHandle, Window, div, px, rgb,
};

use crate::control_hint::with_sign_control_hint;
use crate::control_look::{ControlLook, apply_control_look, window_focus_origin};
use crate::scroll_bar_view::{ScrollBarView, ScrollSource, handle_scroll_key};
use crate::settings_controls::render_group_heading;
use crate::settings_model::{SettingsFrame, SettingsGroup, pages_in_group};
use crate::settings_screen::SettingsScreen;
use crate::settings_scroll::{self, ScrollRowKey};
use crate::settings_search_model::{SearchOutcome, SearchResult};
use crate::settings_search_state::{narrow_overlay_max_height, narrow_overlay_width};
use crate::settings_search_texts as search_texts;
use crate::theme::{
    COMPOSER_GAP, CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, SETTINGS_CONTENT_PADDING,
    SETTINGS_NAV_ITEM_HEIGHT, SETTINGS_NAV_STRIP_WIDTH, SETTINGS_SEARCH_DESCRIPTION_FONT_SIZE,
    SETTINGS_SEARCH_RESULTS_GAP, TEXT_SIZE_BODY, Theme,
};

const SETTINGS_SEARCH_OVERLAY_SCROLL_ID: &str = "settings-search-overlay-scroll";

impl SettingsScreen {
    pub(crate) fn render_search_nav_body(
        &self,
        theme: &Theme,
        narrow: bool,
        scroll: &ScrollHandle,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let header = self.render_search_nav_header(theme, narrow, window, cx);
        let column = self.render_nav_scroll_column(theme, narrow, scroll, window, cx);
        let source = ScrollSource::Handle(scroll.clone());
        let key_bar = self.nav_bar.clone();
        let key_pending = self.nav_pending_scroll.clone();
        let wheel_pending = self.nav_pending_scroll.clone();
        let scroll_area = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .min_h(px(0.0))
            .on_scroll(move |_, _, _| wheel_pending.clear())
            .on_key_down(cx.listener(
                move |_this: &mut SettingsScreen, event: &KeyDownEvent, window, cx| {
                    if handle_scroll_key(&source, &key_bar, event, window, cx) {
                        key_pending.clear();
                        cx.stop_propagation();
                    }
                },
            ))
            .child(column)
            .child(self.nav_bar.clone());
        div()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .min_h(px(0.0))
            .child(header)
            .child(scroll_area)
            .into_any_element()
    }

    fn render_nav_scroll_column(
        &self,
        theme: &Theme,
        narrow: bool,
        scroll: &ScrollHandle,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut column = div()
            .id("settings-nav-scroll")
            .debug_selector(|| "settings-nav-scroll".to_string())
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .min_h(px(0.0))
            .pb(px(SETTINGS_CONTENT_PADDING))
            .overflow_y_scroll()
            .track_scroll(scroll);
        if !narrow && !matches!(self.search.outcome, SearchOutcome::Inactive) {
            column = column.child(self.render_wide_results_section(theme, window, cx));
        }
        for group in SettingsGroup::ALL {
            let pages = pages_in_group(group);
            if pages.is_empty() {
                continue;
            }
            column = column.child(render_group_heading(theme, group, narrow));
            for page in pages {
                let focus = self.nav_focus_for(page.id);
                column = column.child(self.render_nav_item(theme, page, focus, narrow, window, cx));
            }
        }
        column.into_any_element()
    }

    fn render_wide_results_section(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = self.render_results_content(theme, window, cx);
        div()
            .flex()
            .flex_col()
            .w_full()
            .pb(px(CONTENT_GAP))
            .border_b_1()
            .border_color(rgb(theme.palette.border))
            .child(content)
            .into_any_element()
    }

    fn render_results_content(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if matches!(self.search.outcome, SearchOutcome::NoMatch) {
            return self.render_empty_message(theme);
        }
        let mut list = div()
            .id(search_texts::SEARCH_RESULTS_ID)
            .debug_selector(|| search_texts::SEARCH_RESULTS_ID.to_string())
            .role(Role::List)
            .aria_label(search_texts::SEARCH_RESULTS_LABEL)
            .flex()
            .flex_col()
            .w_full()
            .gap(px(SETTINGS_SEARCH_RESULTS_GAP));
        for (index, result) in self.search.results.iter().copied().enumerate() {
            if let Some(focus) = self.search.result_focus.get(index) {
                list = list.child(self.render_result_row(theme, result, focus, true, window, cx));
            }
        }
        div()
            .flex()
            .flex_col()
            .w_full()
            .child(self.render_match_status(theme, self.search.results.len()))
            .child(list)
            .into_any_element()
    }

    fn render_search_nav_header(
        &self,
        theme: &Theme,
        narrow: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if narrow {
            return self.render_narrow_search_trigger(theme, window, cx);
        }
        self.render_search_box()
    }

    fn render_search_box(&self) -> AnyElement {
        div()
            .flex_none()
            .px(px(CONTROL_PADDING_X))
            .pt(px(SETTINGS_CONTENT_PADDING))
            .pb(px(CONTENT_GAP))
            .child(
                div()
                    .id(search_texts::SEARCH_BOX_ID)
                    .debug_selector(|| search_texts::SEARCH_BOX_ID.to_string())
                    .children(self.search.field.clone()),
            )
            .into_any_element()
    }

    fn on_narrow_trigger_mouse_down(
        &mut self,
        _: &gpui::MouseDownEvent,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        if self.search.overlay_open {
            self.search.suppress_trigger_click = true;
        }
    }

    fn on_narrow_trigger_mouse_up_out(
        &mut self,
        _: &gpui::MouseUpEvent,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.search.suppress_trigger_click = false;
    }

    fn render_narrow_search_trigger(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let origin = window_focus_origin(window, cx);
        let element = div()
            .id(search_texts::SEARCH_TRIGGER_ID)
            .debug_selector(|| search_texts::SEARCH_TRIGGER_ID.to_string())
            .role(Role::Button)
            .aria_expanded(self.search.overlay_open)
            .flex()
            .items_center()
            .justify_center()
            .h(px(SETTINGS_NAV_ITEM_HEIGHT))
            .w_full()
            .mt(px(SETTINGS_CONTENT_PADDING))
            .px(px(CONTROL_PADDING_X))
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.foreground))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(Self::on_narrow_trigger_mouse_down),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(Self::on_narrow_trigger_mouse_up_out),
            )
            .on_click(cx.listener(SettingsScreen::on_narrow_trigger_click))
            .child(search_texts::SEARCH_ICON);
        let element = with_sign_control_hint(
            element,
            search_texts::SEARCH_TRIGGER_ID,
            search_texts::SEARCH_TRIGGER_LABEL,
            None,
            Some(&self.search.trigger_focus),
            true,
        );
        apply_control_look(
            element,
            Some(&self.search.trigger_focus),
            ControlLook::row(theme.palette, origin, true),
        )
        .into_any_element()
    }

    pub(crate) fn render_narrow_search_overlay(
        &self,
        theme: &Theme,
        frame: SettingsFrame,
        narrow: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !narrow || !self.search.overlay_open {
            return div().into_any_element();
        }
        let width = narrow_overlay_width(frame.width);
        let max_height = narrow_overlay_max_height(frame.height);
        let source = ScrollSource::Handle(self.search.overlay_scroll.clone());
        let key_bar = self.search.overlay_bar.clone();
        let results_box = self.render_overlay_results_area(theme, source, key_bar, window, cx);
        let status = matches!(self.search.outcome, SearchOutcome::Matches(_))
            .then(|| self.render_match_status(theme, self.search.results.len()));
        div()
            .id(search_texts::SEARCH_OVERLAY_ID)
            .debug_selector(|| search_texts::SEARCH_OVERLAY_ID.to_string())
            .occlude()
            .role(Role::Region)
            .aria_label(search_texts::SEARCH_OVERLAY_LABEL)
            .absolute()
            .left(px(SETTINGS_NAV_STRIP_WIDTH))
            .top(px(0.0))
            .w(px(width))
            .max_h(px(max_height))
            .bg(rgb(theme.palette.panel))
            .border_1()
            .border_color(rgb(theme.palette.border))
            .rounded_sm()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(SettingsScreen::on_search_overlay_mouse_down_out))
            .child(self.render_search_box())
            .children(status)
            .child(results_box)
            .into_any_element()
    }

    fn render_overlay_results_area(
        &self,
        theme: &Theme,
        source: ScrollSource,
        key_bar: Entity<ScrollBarView>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if matches!(self.search.outcome, SearchOutcome::Inactive) {
            return div().into_any_element();
        }
        let scroll = self.render_scrollable_results(
            theme,
            SETTINGS_SEARCH_OVERLAY_SCROLL_ID,
            &self.search.overlay_scroll,
            CONTENT_GAP,
            window,
            cx,
        );
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .on_key_down(cx.listener(
                move |_this: &mut SettingsScreen, event: &KeyDownEvent, window, cx| {
                    if handle_scroll_key(&source, &key_bar, event, window, cx) {
                        cx.stop_propagation();
                    }
                },
            ))
            .child(scroll)
            .child(self.search.overlay_bar.clone())
            .into_any_element()
    }

    fn render_scrollable_results(
        &self,
        theme: &Theme,
        scroll_id: &'static str,
        scroll: &ScrollHandle,
        bottom_padding: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if matches!(self.search.outcome, SearchOutcome::NoMatch) {
            return div()
                .id(scroll_id)
                .flex()
                .flex_col()
                .flex_1()
                .w_full()
                .min_h(px(0.0))
                .pb(px(bottom_padding))
                .overflow_y_scroll()
                .track_scroll(scroll)
                .child(self.render_empty_message(theme))
                .into_any_element();
        }
        let mut list = div()
            .id(scroll_id)
            .debug_selector(|| search_texts::SEARCH_RESULTS_ID.to_string())
            .role(Role::List)
            .aria_label(search_texts::SEARCH_RESULTS_LABEL)
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .min_h(px(0.0))
            .pb(px(bottom_padding))
            .gap(px(SETTINGS_SEARCH_RESULTS_GAP))
            .overflow_y_scroll()
            .track_scroll(scroll);
        for (index, result) in self.search.results.iter().copied().enumerate() {
            if let Some(focus) = self.search.result_focus.get(index) {
                list = list.child(self.render_result_row(theme, result, focus, false, window, cx));
            }
        }
        list.into_any_element()
    }

    fn render_match_status(&self, theme: &Theme, count: usize) -> AnyElement {
        let status = search_texts::search_status_text(Some(count));
        div()
            .id(search_texts::SEARCH_STATUS_ID)
            .debug_selector(|| search_texts::SEARCH_STATUS_ID.to_string())
            .role(Role::Status)
            .aria_label(status.clone())
            .px(px(CONTROL_PADDING_X))
            .py(px(COMPOSER_GAP))
            .text_size(px(SETTINGS_SEARCH_DESCRIPTION_FONT_SIZE))
            .text_color(rgb(theme.palette.muted_foreground))
            .child(status)
            .into_any_element()
    }

    fn render_empty_message(&self, theme: &Theme) -> AnyElement {
        div()
            .id(search_texts::SEARCH_EMPTY_ID)
            .debug_selector(|| search_texts::SEARCH_EMPTY_ID.to_string())
            .role(Role::Status)
            .aria_label(search_texts::NO_MATCH_MESSAGE)
            .px(px(CONTROL_PADDING_X))
            .py(px(CONTROL_PADDING_Y))
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.muted_foreground))
            .child(search_texts::NO_MATCH_MESSAGE)
            .into_any_element()
    }

    fn render_result_row(
        &self,
        theme: &Theme,
        result: SearchResult,
        focus: &FocusHandle,
        with_nav_probe: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let origin = window_focus_origin(window, cx);
        let id = search_texts::result_element_id(result.row_id);
        let selector = id.clone();
        let aria =
            search_texts::result_aria_label(result.name, result.page_title, result.description);
        let click = cx.listener(
            move |this: &mut SettingsScreen, event: &ClickEvent, window, cx| {
                this.select_search_result(result, event.is_keyboard(), window, cx);
            },
        );
        let mut element = div()
            .id(id)
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(aria)
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .px(px(CONTROL_PADDING_X))
            .py(px(CONTROL_PADDING_Y))
            .on_click(click)
            .child(result_row_text(theme, result));
        if with_nav_probe {
            element = element.child(settings_scroll::row_scroll_probe_key(
                ScrollRowKey::NavResult(result.row_id),
                self.nav_scroll.clone(),
                self.nav_bar.clone(),
                self.nav_pending_scroll.clone(),
                CONTENT_GAP,
            ));
        }
        apply_control_look(
            element,
            Some(focus),
            ControlLook::row(theme.palette, origin, true),
        )
        .into_any_element()
    }
}

fn result_row_text(theme: &Theme, result: SearchResult) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .w_full()
        .child(
            div()
                .text_size(px(TEXT_SIZE_BODY))
                .text_color(rgb(theme.palette.foreground))
                .child(result.name),
        )
        .child(
            div()
                .text_size(px(SETTINGS_SEARCH_DESCRIPTION_FONT_SIZE))
                .text_color(rgb(theme.palette.muted_foreground))
                .child(result.page_title),
        )
        .child(
            div()
                .text_size(px(SETTINGS_SEARCH_DESCRIPTION_FONT_SIZE))
                .text_color(rgb(theme.palette.muted_foreground))
                .child(result.description),
        )
        .into_any_element()
}
