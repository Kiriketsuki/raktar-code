//! Route screen rendering and main window route wiring of spec 08 B15 to B20.

use gpui::{
    App, ClickEvent, Context, Div, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Role, StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use crate::error_notice::ErrorOrigin;
use crate::main_window::{AppRuntime, MainWindow, body_text, heading_text, open_error_window};
use crate::route_view::{
    CatalogData, Route, RouteContent, RouteHistory, RouteResult, RouteView, ThreadData,
};
use crate::texts;
use crate::theme::{CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, Theme};

impl MainWindow {
    pub fn route(&self) -> &Route {
        self.view.route()
    }

    pub fn route_history(&self) -> &RouteHistory {
        self.view.history()
    }

    pub fn route_view(&self) -> &RouteView {
        &self.view
    }

    pub fn home_focus(&self) -> &FocusHandle {
        &self.home_focus
    }

    pub fn open_route(&mut self, route: Route, cx: &mut Context<Self>) {
        self.app_shown = true;
        let before = self.current_thread_id();
        self.view = self.view.clone().open(route);
        self.sync_thread(before, cx);
        cx.notify();
    }

    pub fn replace_route(&mut self, route: Route, cx: &mut Context<Self>) {
        self.app_shown = true;
        let before = self.current_thread_id();
        self.view = self.view.clone().replace(route);
        self.sync_thread(before, cx);
        cx.notify();
    }

    pub fn apply_catalog_data(&mut self, data: CatalogData, cx: &mut Context<Self>) {
        self.app_shown = true;
        let before = self.current_thread_id();
        self.view = self.view.clone().apply_catalog(data);
        self.sync_thread(before, cx);
    }

    pub fn apply_thread_data(&mut self, data: Option<ThreadData>, cx: &mut Context<Self>) {
        self.app_shown = true;
        let before = self.current_thread_id();
        self.view = self.view.clone().apply_thread(data);
        self.sync_thread(before, cx);
    }

    pub(crate) fn go_home(&mut self, cx: &mut Context<Self>) {
        self.replace_route(Route::Home, cx);
    }

    fn current_thread_id(&self) -> Option<String> {
        self.view.route().thread_id().map(str::to_string)
    }

    fn sync_thread(&mut self, before: Option<String>, cx: &mut Context<Self>) {
        let after = self.current_thread_id();
        if before == after {
            return;
        }
        let result = match cx.try_global::<AppRuntime>() {
            Some(runtime) => match runtime.shell.as_ref() {
                Some(shell) => shell.set_thread(after),
                None => return,
            },
            None => return,
        };
        if let Err(error) = result {
            open_error_window(cx, ErrorOrigin::Running, error.message().to_string());
        }
    }
}

pub(crate) fn render_route_content(
    theme: &Theme,
    result: RouteResult,
    home_focus: &FocusHandle,
    home_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    match result {
        RouteResult::Loading => plain_route_view(theme, texts::ROUTE_LOADING_TEXT),
        RouteResult::Ready(RouteContent::Home) => {
            plain_route_view(theme, texts::HOME_PLACEHOLDER_TEXT)
        }
        RouteResult::Ready(RouteContent::Thread { .. }) => {
            plain_route_view(theme, texts::THREAD_PLACEHOLDER_TEXT)
        }
        RouteResult::Failed(failure) => div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(CONTENT_GAP))
            .child(heading_text(theme, texts::THREAD_LOAD_FAILED_HEADING))
            .child(body_text(theme, failure.cause)),
        RouteResult::NotFound => div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(CONTENT_GAP))
            .child(heading_text(theme, texts::PAGE_NOT_FOUND_HEADING))
            .child(body_text(theme, texts::PAGE_NOT_FOUND_TEXT))
            .child(home_button(theme, home_focus, home_click)),
        RouteResult::ReturnHome => div(),
    }
}

fn plain_route_view(theme: &Theme, text: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .child(body_text(theme, text))
}

fn home_button(
    theme: &Theme,
    focus: &FocusHandle,
    home_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id("route-home-control")
        .track_focus(focus)
        .tab_stop(true)
        .role(Role::Button)
        .aria_label(texts::HOME_ARIA_LABEL)
        .flex()
        .items_center()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .on_click(home_click)
        .child(texts::HOME_LABEL)
}
