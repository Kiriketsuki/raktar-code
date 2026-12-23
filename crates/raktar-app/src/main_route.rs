//! Route screen rendering and main window route wiring of spec 08 B15 to B20.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{
    App, AppContext, ClickEvent, Context, Div, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Role, StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use crate::add_step;
use crate::client_ids::{new_draft_id, random_id_source};
use crate::draft_view::{DraftViewContent, draft_content, render_draft_view};
use crate::error_notice::ErrorOrigin;
use crate::home_route::{HomeContent, HomeDraftRequest};
use crate::home_view::{HomeActions, render_home_content};
use crate::local_state::open_or_create_project_draft;
use crate::main_window::{AppRuntime, MainWindow, body_text, heading_text, open_error_window};
use crate::notice_view::StandingNoticeView;
use crate::route_view::{
    CatalogData, Route, RouteContent, RouteHistory, RouteResult, RouteView, ThreadData,
};
use crate::storage::LocalStateStore;
use crate::texts;
use crate::theme::{CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, Theme};

const RUNTIME_MISSING_MESSAGE: &str = "the app runtime is not available";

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
        self.maybe_start_home_draft(cx);
        cx.notify();
    }

    pub fn replace_route(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        self.set_app_shown();
        self.close_overlay_for_navigation(window, cx);
        let before = self.current_thread_id();
        self.view = self.view.clone().replace(route);
        self.sync_thread(before, cx);
        self.maybe_start_home_draft(cx);
        cx.notify();
    }

    pub fn apply_catalog_data(&mut self, data: CatalogData, cx: &mut Context<Self>) {
        self.set_app_shown();
        let before = self.current_thread_id();
        self.view = self.view.clone().apply_catalog(data);
        self.sync_thread(before, cx);
        self.maybe_start_home_draft(cx);
        cx.notify();
    }

    pub fn apply_thread_data(&mut self, data: Option<ThreadData>, cx: &mut Context<Self>) {
        self.set_app_shown();
        let before = self.current_thread_id();
        self.view = self.view.clone().apply_thread(data);
        self.sync_thread(before, cx);
        self.maybe_start_home_draft(cx);
        cx.notify();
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

    pub(crate) fn render_route_area(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let home_click = cx
            .listener(|this: &mut MainWindow, _: &ClickEvent, window, cx| this.go_home(window, cx));
        let add_click = cx.listener(|this: &mut MainWindow, _: &ClickEvent, _window, cx| {
            add_step::open_add_project(this, cx);
        });
        let retry_click = cx.listener(|this: &mut MainWindow, _: &ClickEvent, _window, cx| {
            this.retry_home_draft_open(cx);
        });
        let input = RouteRenderInput {
            home_focus: &self.home_focus,
            home_click: Box::new(home_click),
            add_click: Box::new(add_click),
            retry_click: Box::new(retry_click),
            draft_content: self.draft_content(cx),
            home_note: self.home_note,
        };
        render_route_content(theme, self.view.result(), input)
    }

    fn draft_content(&self, cx: &App) -> DraftViewContent {
        let Some(draft_id) = self.view.route().draft_id() else {
            return DraftViewContent {
                project_title: None,
            };
        };
        let Some(runtime) = cx.try_global::<AppRuntime>() else {
            return DraftViewContent {
                project_title: None,
            };
        };
        draft_content(
            draft_id,
            self.view.catalog(),
            &runtime.state_writer.state().drafts,
        )
    }

    fn maybe_start_home_draft(&mut self, cx: &mut Context<Self>) {
        if self.view.route() != &Route::Home {
            return;
        }
        if self.view.home_state().content(self.view.catalog()) != HomeContent::Opening {
            return;
        }
        let (next_view, request) = self.view.clone().begin_home_draft();
        self.view = next_view;
        let Some(request) = request else {
            return;
        };
        self.run_home_draft_request(request, cx);
    }

    fn retry_home_draft_open(&mut self, cx: &mut Context<Self>) {
        let (next_view, request) = self.view.clone().retry_home_draft();
        self.view = next_view;
        match request {
            Some(request) => self.run_home_draft_request(request, cx),
            None => cx.notify(),
        }
    }

    fn run_home_draft_request(&mut self, request: HomeDraftRequest, cx: &mut Context<Self>) {
        let result = self.open_project_draft(&request.project_id, cx);
        let before = self.current_thread_id();
        self.view = self
            .view
            .clone()
            .complete_home_draft(request.request_id, result);
        self.sync_thread(before, cx);
        cx.notify();
    }

    fn open_project_draft(
        &self,
        project_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let environment_id = self.state.connection.identity.clone().unwrap_or_default();
        let state = match cx.try_global::<AppRuntime>() {
            Some(runtime) => runtime.state_writer.state().clone(),
            None => return Err(RUNTIME_MISSING_MESSAGE.to_string()),
        };
        let (next, draft) = open_or_create_project_draft(
            state,
            &environment_id,
            project_id,
            wall_clock_ms(),
            || new_draft_id(random_id_source),
        )
        .map_err(|error| error.message().to_string())?;
        if let Some(runtime) = cx.try_global::<AppRuntime>()
            && let Some(store) = runtime.store.as_ref()
        {
            store
                .save_drafts(&next.drafts)
                .map_err(|error| error.message().to_string())?;
        }
        if cx.has_global::<AppRuntime>() {
            cx.global_mut::<AppRuntime>()
                .state_writer
                .replace_drafts(next.drafts);
        }
        Ok(draft.draft_id)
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

fn wall_clock_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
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

pub(crate) struct RouteRenderInput<'a> {
    pub home_focus: &'a FocusHandle,
    pub home_click: Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
    pub add_click: Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
    pub retry_click: Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
    pub draft_content: DraftViewContent,
    pub home_note: Option<&'static str>,
}

pub(crate) fn render_route_content(
    theme: &Theme,
    result: RouteResult,
    input: RouteRenderInput<'_>,
) -> Div {
    match result {
        RouteResult::Loading => plain_route_view(theme, texts::ROUTE_LOADING_TEXT),
        RouteResult::Ready(RouteContent::Home(content)) => render_home_content(
            theme,
            content,
            HomeActions {
                focus: input.home_focus,
                add_click: input.add_click,
                retry_click: input.retry_click,
                note: input.home_note,
            },
        ),
        RouteResult::Ready(RouteContent::Draft { .. }) => {
            render_draft_view(theme, &input.draft_content)
        }
        RouteResult::Ready(RouteContent::Thread { .. }) => {
            plain_route_view(theme, texts::THREAD_PLACEHOLDER_TEXT)
        }
        RouteResult::Failed(failure) => render_thread_failure(theme, failure),
        RouteResult::NotFound => render_not_found(theme, input.home_focus, input.home_click),
        // RouteView settle replaces ReturnHome with Route::Home before render.
        RouteResult::ReturnHome => div(),
    }
}

fn render_thread_failure(theme: &Theme, failure: crate::route_view::ThreadFailure) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(CONTENT_GAP))
        .child(heading_text(theme, texts::THREAD_LOAD_FAILED_HEADING))
        .child(body_text(theme, failure.cause))
}

fn render_not_found(
    theme: &Theme,
    home_focus: &FocusHandle,
    home_click: Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(CONTENT_GAP))
        .child(heading_text(theme, texts::PAGE_NOT_FOUND_HEADING))
        .child(body_text(theme, texts::PAGE_NOT_FOUND_TEXT))
        .child(home_button(theme, home_focus, home_click))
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
    home_click: Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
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
