//! Route screen rendering and main window route wiring of spec 08 B15 to B20.

use std::time::Duration;

use gpui::{
    App, AppContext, ClickEvent, Context, Div, Entity, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, Role, StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use crate::error_notice::ErrorOrigin;
use crate::main_window::{AppRuntime, MainWindow, body_text, heading_text, open_error_window};
use crate::notice_view::StandingNoticeView;
use crate::route_view::{
    CatalogData, Route, RouteContent, RouteHistory, RouteResult, RouteView, ThreadData,
};
use crate::texts;
use crate::theme::{CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, Theme};
use crate::timeline_rows::EarlyMessage;
use crate::timeline_view::TimelineView;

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

    pub fn notice_focus(&self) -> &FocusHandle {
        &self.notice_focus
    }

    pub fn root_focus(&self) -> &FocusHandle {
        &self.root_focus
    }

    pub fn open_route(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        self.set_app_shown();
        self.close_overlay_for_navigation(window, cx);
        let before = self.current_thread_id();
        self.view = self.view.clone().open(route);
        self.sync_thread(before, cx);
        cx.notify();
    }

    pub fn replace_route(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        self.set_app_shown();
        self.close_overlay_for_navigation(window, cx);
        let before = self.current_thread_id();
        self.view = self.view.clone().replace(route);
        self.sync_thread(before, cx);
        cx.notify();
    }

    pub fn apply_catalog_data(&mut self, data: CatalogData, cx: &mut Context<Self>) {
        self.set_app_shown();
        let before = self.current_thread_id();
        self.view = self.view.clone().apply_catalog(data);
        self.sync_thread(before, cx);
    }

    pub fn apply_thread_data(&mut self, data: Option<ThreadData>, cx: &mut Context<Self>) {
        self.set_app_shown();
        let before = self.current_thread_id();
        self.view = self.view.clone().apply_thread(data);
        self.sync_thread(before, cx);
    }

    pub fn set_early_message(&mut self, early: Option<EarlyMessage>, cx: &mut Context<Self>) {
        let timeline = self.timeline.clone();
        timeline.update(cx, |timeline, cx| timeline.set_early(early, cx));
    }

    pub(crate) fn go_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_route(Route::Home, window, cx);
    }

    pub(crate) fn refresh_connection_notice(&mut self, now: Duration, cx: &mut Context<Self>) {
        let (model, notice) = self.notice_model.observe(&self.state.connection, now);
        self.notice_model = model;
        if self.current_notice == notice {
            return;
        }
        let next = notice
            .as_ref()
            .map(|item| (item.kind, item.label(), item.retry_visible));
        self.current_notice = notice;
        self.notice_view = match next {
            Some((kind, label, retry_visible)) => {
                let retry_focus = self.notice_focus.clone();
                let view = StandingNoticeView::new(kind, label);
                let view = if retry_visible {
                    view.with_retry(
                        retry_focus,
                        texts::RETRY_LABEL,
                        texts::RETRY_ARIA_LABEL,
                        retry_click,
                    )
                } else {
                    view
                };
                Some(cx.new(move |_cx: &mut Context<StandingNoticeView>| view))
            }
            None => None,
        };
    }

    fn current_thread_id(&self) -> Option<String> {
        self.view.route().thread_id().map(str::to_string)
    }

    fn sync_thread(&mut self, before: Option<String>, cx: &mut Context<Self>) {
        let after = self.current_thread_id();
        if before != after {
            let result = match cx.try_global::<AppRuntime>() {
                Some(runtime) => match runtime.shell.as_ref() {
                    Some(shell) => shell.set_thread(after.clone()),
                    None => Ok(()),
                },
                None => Ok(()),
            };
            if let Err(error) = result {
                open_error_window(cx, ErrorOrigin::Running, error.message().to_string());
            }
            let route = after;
            self.timeline
                .update(cx, |timeline, cx| timeline.set_thread_route(route, cx));
        }
        let data = self.view.thread().cloned();
        self.timeline
            .update(cx, |timeline, cx| timeline.apply_thread_data(data, cx));
    }
}

fn retry_click(_event: &ClickEvent, _window: &mut Window, cx: &mut App) {
    let result = match cx.try_global::<AppRuntime>() {
        Some(runtime) => match runtime.shell.as_ref() {
            Some(shell) => shell.request_retry(),
            None => return,
        },
        None => return,
    };
    if let Err(error) = result {
        open_error_window(cx, ErrorOrigin::Running, error.message().to_string());
    }
}

pub(crate) fn render_route_content(
    theme: &Theme,
    result: RouteResult,
    home_focus: &FocusHandle,
    home_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    timeline: &Entity<TimelineView>,
) -> Div {
    match result {
        RouteResult::Loading => plain_route_view(theme, texts::ROUTE_LOADING_TEXT),
        RouteResult::Ready(RouteContent::Home) => {
            plain_route_view(theme, texts::HOME_PLACEHOLDER_TEXT)
        }
        RouteResult::Ready(RouteContent::Thread { .. }) => div()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .child(timeline.clone()),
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
        // RouteView settle replaces ReturnHome with Route::Home before render.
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
