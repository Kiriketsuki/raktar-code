//! Route screen rendering and main window route wiring of spec 08 B15 to B20.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, Entity, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, Role, StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use crate::add_step;
use crate::app_lifecycle::{local_state, retry_shell, set_drafts, set_shell_thread};
use crate::client_ids::{new_draft_id, random_id_source};
use crate::control_look::{ControlLook, apply_control_look, window_focus_origin};
use crate::control_look_rule::FocusOrigin;
use crate::draft_view::{DraftRenderInput, render_draft_view};
use crate::error_notice::{ErrorOrigin, prepare_display_text};
use crate::home_route::{HomeContent, HomeDraftRequest};
use crate::home_view::{ClickAction, HomeActions, render_home_content};
use crate::local_state::open_or_create_project_draft;
use crate::main_window::{MainWindow, main_content_area, open_error_window};
use crate::main_window_boot::{labeled_body_text, labeled_heading_text};
use crate::model_choice::{ProviderData, new_draft_choice};
use crate::notice_view::StandingNoticeView;
use crate::route_view::{
    CatalogData, Route, RouteContent, RouteHistory, RouteResult, RouteView, ThreadData,
};
use crate::texts;
use crate::theme::{CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, Theme};
use crate::timeline_rows::EarlyMessage;
use crate::timeline_view::TimelineView;

const RUNTIME_MISSING_MESSAGE: &str = "the app runtime is not available";
const THREAD_LOAD_FAILED_HEADING_ID: &str = "thread-load-failed-heading";
const THREAD_LOAD_FAILED_CAUSE_ID: &str = "thread-load-failed-cause";
const PAGE_NOT_FOUND_HEADING_ID: &str = "page-not-found-heading";
const PAGE_NOT_FOUND_TEXT_ID: &str = "page-not-found-text";
const ROUTE_LOADING_LABEL_ID: &str = "route-loading-label";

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
        crate::control_hint::dismiss_window_hints(window, cx);
        self.close_overlay_for_navigation(window, cx);
        self.commit_rename_for_route_change(Some(window), cx);
        let popup_open = self.chooser_popup_open(cx);
        let before = self.current_thread_key();
        self.view = self.view.clone().open(route);
        self.finish_route_change(before, popup_open, window, cx);
    }

    pub fn replace_route(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        self.set_app_shown();
        crate::control_hint::dismiss_window_hints(window, cx);
        self.close_overlay_for_navigation(window, cx);
        self.commit_rename_for_route_change(Some(window), cx);
        let popup_open = self.chooser_popup_open(cx);
        let before = self.current_thread_key();
        self.view = self.view.clone().replace(route);
        self.finish_route_change(before, popup_open, window, cx);
    }

    fn finish_route_change(
        &mut self,
        before: Option<crate::local_state::ThreadTextKey>,
        popup_open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.route_is_missing_draft(cx) {
            self.view = self.view.clone().replace(Route::Home);
        }
        self.maybe_start_home_draft(cx);
        self.sync_thread_visit(Some(window.is_window_active()), cx);
        self.sync_work_panel_overlay(Some(&mut *window), cx);
        self.sync_thread(before, cx);
        self.sync_run_failure_notice(cx);
        self.sync_composer_for_route(cx);
        if popup_open {
            self.focus_after_popup_route_change(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn apply_catalog_shell_event(
        &mut self,
        environment_id: Option<String>,
        data: CatalogData,
        cx: &mut Context<Self>,
    ) -> bool {
        if !crate::thread_data::thread_data_fits_identity(
            self.state.connection.identity.as_deref(),
            environment_id.as_deref(),
        ) {
            return false;
        }
        self.apply_catalog_data(data, cx);
        true
    }

    pub fn apply_catalog_data(&mut self, data: CatalogData, cx: &mut Context<Self>) {
        self.welcome_gate.record_catalog_data();
        self.set_app_shown();
        let before = self.current_thread_key();
        let before_route = self.view.route().clone();
        let delete_route = self.handle_delete_catalog_update(&data, cx);
        self.view = self.view.clone().apply_catalog(data);
        if *self.view.route() != before_route {
            crate::control_hint::dismiss_all_window_hints(cx);
        }
        self.prune_discard_undo_for_catalog(cx);
        self.prune_queue_removes_for_catalog();
        self.sync_rename_for_catalog(cx);
        self.sync_row_menu_for_catalog(cx);
        if let Some(route) = delete_route
            && self.apply_delete_replacement_route(route, before.clone(), cx)
        {
            self.apply_saved_text_recovery(cx);
            return;
        }
        self.maybe_start_home_draft(cx);
        if &before_route != self.view.route() {
            self.commit_rename_for_route_change(None, cx);
        }
        self.sync_thread_visit(None, cx);
        self.sync_work_panel_overlay(None, cx);
        self.sync_thread(before.clone(), cx);
        if before != self.current_thread_key() {
            self.sync_composer_for_route(cx);
        }
        self.sync_run_failure_notice(cx);
        self.apply_saved_text_recovery(cx);
        cx.notify();
    }

    pub fn apply_thread_data(&mut self, data: Option<ThreadData>, cx: &mut Context<Self>) {
        if let Some(thread) = data.as_ref()
            && !crate::thread_data::thread_data_fits_identity(
                self.state.connection.identity.as_deref(),
                thread.environment_id.as_deref(),
            )
        {
            return;
        }
        self.set_app_shown();
        let before = self.current_thread_key();
        let before_route = self.view.route().clone();
        let deleted_thread_id = data
            .as_ref()
            .filter(|thread| {
                thread.phase == raktar_client::ThreadPhase::Deleted
                    && !thread.absent
                    && self.view.route().thread_id() == Some(thread.thread_id.as_str())
            })
            .map(|thread| thread.thread_id.clone());
        let delete_route = self.handle_delete_thread_update(data.as_ref(), cx);
        self.sync_rename_for_thread(data.as_ref(), cx);
        self.view = self.view.clone().apply_thread(data);
        if *self.view.route() != before_route {
            crate::control_hint::dismiss_all_window_hints(cx);
        }
        if let Some(thread_id) = deleted_thread_id {
            let env_id = self.state.connection.identity.clone().unwrap_or_default();
            let key = crate::local_state::ThreadTextKey::new(env_id, thread_id);
            self.prune_discard_undo_for_deleted_thread(&key, cx);
            self.on_queue_thread_deleted(&key, cx);
        }
        if let Some(gone) = before.as_ref().map(|key| key.thread_id.as_str())
            && self.view.route() == &Route::Home
        {
            self.drop_queue_removes_for_thread(gone);
        }
        if let Some(route) = delete_route
            && self.apply_delete_replacement_route(route, before.clone(), cx)
        {
            self.apply_saved_text_recovery(cx);
            self.check_abandoned_messages(cx);
            return;
        }
        self.maybe_start_home_draft(cx);
        if &before_route != self.view.route() {
            self.commit_rename_for_route_change(None, cx);
        }
        self.sync_work_panel_overlay(None, cx);
        self.sync_thread(before.clone(), cx);
        if before != self.current_thread_key() {
            self.sync_composer_for_route(cx);
        }
        self.apply_saved_text_recovery(cx);
        self.check_abandoned_messages(cx);
        cx.notify();
    }

    pub fn set_early_message(&mut self, early: Option<EarlyMessage>, cx: &mut Context<Self>) {
        let timeline = self.timeline.clone();
        timeline.update(cx, |timeline, cx| timeline.set_early(early, cx));
    }

    pub fn open_timeline_rows(&mut self, ids: &[String], cx: &mut Context<Self>) {
        let timeline = self.timeline.clone();
        timeline.update(cx, |timeline, cx| timeline.open_tool_rows(ids, cx));
    }

    pub fn open_timeline_folds(&mut self, keys: &[String], cx: &mut Context<Self>) {
        let timeline = self.timeline.clone();
        timeline.update(cx, |timeline, cx| timeline.open_fold_keys(keys, cx));
    }

    pub fn timeline_timer_active(&self, cx: &App) -> bool {
        self.timeline.read(cx).run_status_timer_active()
    }

    pub fn timeline_thread_id(&self, cx: &App) -> Option<String> {
        self.timeline.read(cx).model.thread_id().map(str::to_string)
    }

    pub fn timeline_row_ids(&self, cx: &App) -> Vec<String> {
        self.timeline
            .read(cx)
            .model
            .rows()
            .iter()
            .map(|row| row.item_id().to_string())
            .collect()
    }

    pub fn timeline_is_following(&self, cx: &App) -> bool {
        self.timeline.read(cx).model.follow().is_following()
    }

    pub fn timeline_has_selection(&self, cx: &App) -> bool {
        self.timeline.read(cx).model.has_selection()
    }

    pub fn timeline_is_dragging(&self, cx: &App) -> bool {
        self.timeline.read(cx).model.is_selecting()
    }

    pub fn timeline_is_edge_scrolling(&self, cx: &App) -> bool {
        self.timeline.read(cx).selection.edge_scroll_task.is_some()
    }

    pub fn timeline_render_count(&self, cx: &App) -> usize {
        self.timeline.read(cx).selection.render_count
    }

    pub fn timeline_scroll_top_item(&self, cx: &App) -> (usize, f32) {
        let top = self.timeline.read(cx).list.logical_scroll_top();
        (top.item_ix, top.offset_in_item.as_f32())
    }

    pub(crate) fn finish_timeline_selection(&self, cx: &mut App) {
        self.timeline
            .update(cx, |timeline, cx| timeline.finish_text_selection(cx));
    }

    pub(crate) fn finish_timeline_selection_if_hidden(&self, cx: &mut App) {
        let occluded = !self.thread_ready()
            || !self.open_parts.read(cx).is_empty()
            || self.settings_screen().read(cx).is_open();
        if occluded && self.timeline_is_dragging(cx) {
            self.finish_timeline_selection(cx);
        }
    }

    pub(crate) fn thread_frame_flush(&self) -> bool {
        self.app_shown
            && matches!(
                self.view.result(),
                RouteResult::Loading
                    | RouteResult::Failed(_)
                    | RouteResult::Ready(RouteContent::Thread { .. })
            )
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
        let next = notice.as_ref().map(|item| {
            (
                item.kind,
                item.label(),
                item.copy_reason(),
                item.retry_visible,
            )
        });
        self.current_notice = notice;
        self.notice_view = match next {
            Some((kind, label, copy_reason, retry_visible)) => {
                let retry_focus = self.notice_focus.clone();
                let copy_focus = self.notice_copy_focus.clone();
                let mut view = StandingNoticeView::new(kind, label);
                if let Some(reason) = copy_reason {
                    view = view.with_reason(reason, copy_focus);
                }
                if retry_visible {
                    view = view.with_retry(
                        retry_focus,
                        texts::RETRY_LABEL,
                        texts::RETRY_ARIA_LABEL,
                        retry_click,
                    );
                }
                Some(cx.new(move |_cx: &mut Context<StandingNoticeView>| view))
            }
            None => None,
        };
    }

    pub(crate) fn current_thread_id(&self) -> Option<String> {
        self.view.route().thread_id().map(str::to_string)
    }

    pub(crate) fn render_route_area(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.apply_draft_composer_requests(window, cx);
        self.apply_thread_composer_requests(window, cx);
        self.apply_queue_focus_requests(window, cx);
        let thread_composer = self.thread_composer_element(theme, window, cx);
        let window_width = window.viewport_size().width.as_f32();
        let area_width = if self.composer.area_width > 0.0 {
            self.composer.area_width.min(window_width)
        } else {
            window_width
        };
        let focus_origin = window_focus_origin(window, cx);
        let column_width = crate::timeline_layout::column_layout(window_width, area_width).width;
        let stop_line = if self.timeline_shows_queue() {
            None
        } else {
            self.stop_line().cloned().map(|line| {
                let run_id = line.run_id.clone();
                let focus = self.stop.emergency_focus.clone();
                let click =
                    cx.listener(move |this: &mut MainWindow, _: &ClickEvent, _window, cx| {
                        this.handle_emergency_stop_click(run_id.clone(), cx);
                    });
                crate::stop_line_view::render_stop_line(
                    theme,
                    &line,
                    column_width,
                    &focus,
                    focus_origin,
                    click,
                )
                .into_any_element()
            })
        };
        let home_click = cx
            .listener(|this: &mut MainWindow, _: &ClickEvent, window, cx| this.go_home(window, cx));
        let add_click = cx.listener(|this: &mut MainWindow, _: &ClickEvent, window, cx| {
            add_step::open_add_project(this, window, cx);
        });
        let retry_click = cx.listener(|this: &mut MainWindow, _: &ClickEvent, _window, cx| {
            this.retry_home_draft_open(cx);
        });
        let top_notices = self.render_top_notices(theme, window, cx);
        let input = RouteRenderInput {
            home_focus: &self.home_focus,
            focus_origin,
            home_click: Box::new(home_click),
            add_click: Box::new(add_click),
            retry_click: Box::new(retry_click),
            draft: self.draft_render_input(theme, window, cx),
            thread_composer,
            stop_line,
            top_notices,
            home_note: self.home_note,
            timeline: &self.timeline,
        };
        let content = render_route_content(theme, self.view.result(), input);
        self.render_work_panel_route(theme, content, window, cx)
    }

    pub(crate) fn maybe_start_home_draft(&mut self, cx: &mut Context<Self>) {
        if !self.welcome_gate_allows_home(cx) {
            return;
        }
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
        let before = self.current_thread_key();
        let before_route = self.view.route().clone();
        self.view = self
            .view
            .clone()
            .complete_home_draft(request.request_id, result);
        if &before_route != self.view.route() {
            self.commit_rename_for_route_change(None, cx);
        }
        self.sync_thread(before, cx);
        self.sync_composer_for_route(cx);
        cx.notify();
    }

    pub(crate) fn open_project_draft(
        &self,
        project_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let environment_id = self.state.connection.identity.clone().unwrap_or_default();
        let state = local_state(cx).ok_or_else(|| RUNTIME_MISSING_MESSAGE.to_string())?;
        let prior_route = self.view.route().clone();
        let open_choice = self.route_model_choice(&prior_route, &state.drafts);
        let last_choice = state.last_model_choice.clone();
        let (mut next, mut draft) = open_or_create_project_draft(
            state,
            &environment_id,
            project_id,
            wall_clock_ms(),
            || new_draft_id(random_id_source),
        )
        .map_err(|error| error.message().to_string())?;
        let same_draft = matches!(
            &prior_route,
            Route::Draft { draft_id } if draft_id == &draft.draft_id
        );
        if !same_draft {
            let providers = ProviderData::from_environment(&self.environment);
            let choice =
                new_draft_choice(providers.view(), open_choice.as_ref(), last_choice.as_ref());
            draft.configured_provider = choice.provider_id;
            draft.model = choice.model;
            if let Some(slot) = next.drafts.get_mut(&draft.draft_id) {
                *slot = draft.clone();
            }
        }
        set_drafts(cx, next.drafts);
        Ok(draft.draft_id)
    }

    pub(crate) fn sync_thread(
        &mut self,
        before: Option<crate::local_state::ThreadTextKey>,
        cx: &mut Context<Self>,
    ) {
        let after = self.current_thread_key();
        if before != after {
            let before_id = before.as_ref().map(|key| key.thread_id.as_str());
            let after_id = after.as_ref().map(|key| key.thread_id.clone());
            self.sync_queue_for_route_change(cx);
            self.run_failure.column.forget_thread();
            self.on_thread_left_for_mode(before_id);
            self.prune_thread_mode_state(before_id);
            self.on_active_thread_changed_for_approvals(after_id.clone(), cx);
            if let Some(message) = set_shell_thread(cx, after_id.clone()) {
                open_error_window(cx, ErrorOrigin::Running, message);
            }
            self.timeline
                .update(cx, |timeline, cx| timeline.set_thread_route(after_id, cx));
        }
        let data = self.view.thread().cloned();
        if !self.thread_ready() {
            self.finish_timeline_selection(cx);
        }
        self.prepare_approval_hold_for_thread_data(data.as_ref(), cx);
        self.sync_thread_mode_state();
        self.sync_chooser_popup(cx);
        self.sync_queue_and_timeline(data, cx);
        self.notify_decline_pending_updated(cx);
        self.sync_run_failure_notice(cx);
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
    if let Some(message) = retry_shell(cx) {
        open_error_window(cx, ErrorOrigin::Running, message);
    }
}

pub(crate) struct RouteRenderInput<'a> {
    pub home_focus: &'a FocusHandle,
    pub focus_origin: FocusOrigin,
    pub home_click: ClickAction,
    pub add_click: ClickAction,
    pub retry_click: ClickAction,
    pub draft: Option<DraftRenderInput>,
    pub thread_composer: Option<Div>,
    pub stop_line: Option<AnyElement>,
    pub top_notices: Div,
    pub home_note: Option<&'static str>,
    pub timeline: &'a Entity<TimelineView>,
}

pub(crate) fn render_route_content(
    theme: &Theme,
    result: RouteResult,
    input: RouteRenderInput<'_>,
) -> Div {
    match result {
        RouteResult::Loading => route_with_top_notices(
            input.top_notices,
            plain_route_view(theme, texts::ROUTE_LOADING_TEXT),
        ),
        RouteResult::Ready(RouteContent::Home(content)) => render_home_content(
            theme,
            content,
            HomeActions {
                focus: input.home_focus,
                focus_origin: input.focus_origin,
                add_click: input.add_click,
                retry_click: input.retry_click,
                note: input.home_note,
            },
        ),
        RouteResult::Ready(RouteContent::Draft { .. }) => match input.draft {
            Some(draft) => div()
                .flex()
                .flex_col()
                .flex_1()
                .w_full()
                .h_full()
                .min_h(px(0.0))
                .child(input.top_notices)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .w_full()
                        .min_h(px(0.0))
                        .child(render_draft_view(theme, draft)),
                ),
            None => div(),
        },
        RouteResult::Ready(RouteContent::Thread { .. }) => {
            let timeline = div()
                .flex_1()
                .w_full()
                .min_h(px(0.0))
                .child(input.timeline.clone());
            let mut column = div().flex().flex_col().flex_1().w_full().min_h(px(0.0));
            column = column.child(input.top_notices).child(timeline);
            if let Some(stop_line) = input.stop_line {
                column = column.child(stop_line);
            }
            if let Some(composer) = input.thread_composer {
                column = column.child(composer);
            }
            column
        }
        RouteResult::Failed(failure) => {
            route_with_top_notices(input.top_notices, render_thread_failure(theme, failure))
        }
        RouteResult::NotFound => render_not_found(
            theme,
            input.home_focus,
            input.focus_origin,
            input.home_click,
        ),
        // RouteView settle replaces ReturnHome with Route::Home before render.
        RouteResult::ReturnHome => div(),
    }
}

fn route_with_top_notices(top_notices: Div, body: Div) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .w_full()
        .h_full()
        .min_h(px(0.0))
        .child(top_notices)
        .child(main_content_area(body))
}

fn render_thread_failure(theme: &Theme, failure: crate::route_view::ThreadFailure) -> Div {
    let cause = prepare_display_text(&failure.cause);
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(CONTENT_GAP))
        .child(labeled_heading_text(
            theme,
            THREAD_LOAD_FAILED_HEADING_ID,
            texts::THREAD_LOAD_FAILED_HEADING,
        ))
        .child(labeled_body_text(theme, THREAD_LOAD_FAILED_CAUSE_ID, cause))
}

fn render_not_found(
    theme: &Theme,
    home_focus: &FocusHandle,
    origin: FocusOrigin,
    home_click: ClickAction,
) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(CONTENT_GAP))
        .child(labeled_heading_text(
            theme,
            PAGE_NOT_FOUND_HEADING_ID,
            texts::PAGE_NOT_FOUND_HEADING,
        ))
        .child(labeled_body_text(
            theme,
            PAGE_NOT_FOUND_TEXT_ID,
            texts::PAGE_NOT_FOUND_TEXT,
        ))
        .child(home_button(theme, home_focus, origin, home_click))
}

fn plain_route_view(theme: &Theme, text: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .child(labeled_body_text(theme, ROUTE_LOADING_LABEL_ID, text))
}

fn home_button(
    theme: &Theme,
    focus: &FocusHandle,
    origin: FocusOrigin,
    home_click: ClickAction,
) -> impl IntoElement {
    apply_control_look(
        div()
            .id("route-home-control")
            .debug_selector(|| "route-home-control".to_string())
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
            .child(texts::HOME_LABEL),
        Some(focus),
        ControlLook::button(theme.palette, origin, true),
    )
}

impl MainWindow {
    pub(crate) fn apply_thread_shell_event(
        &mut self,
        event: crate::shell_runner::ShellEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::shell_runner::ShellEvent;
        match event {
            ShellEvent::HistoryPage {
                environment_id,
                request_id,
                thread_id,
                token,
                result,
            } => self.apply_history_page_result(
                environment_id,
                request_id,
                thread_id,
                token,
                result,
                cx,
            ),
            ShellEvent::SendMessage { command_id, result } => {
                self.apply_send_result(&command_id, result, cx);
                true
            }
            ShellEvent::ApprovalAnswer { command_id, result } => {
                self.apply_approval_answer(command_id, result, cx)
            }
            ShellEvent::CreateThread { command_id, result } => {
                self.apply_create_thread_result(&command_id, result, cx);
                true
            }
            ShellEvent::ThreadLookup {
                environment_id,
                thread_id,
                answer,
            } => {
                if !crate::thread_data::thread_data_fits_identity(
                    self.state.connection.identity.as_deref(),
                    environment_id.as_deref(),
                ) {
                    return false;
                }
                self.apply_thread_lookup(&thread_id, answer, cx);
                true
            }
            ShellEvent::VisitThread { command_id, result } => {
                self.apply_visit_thread_result(&command_id, result, cx);
                false
            }
            ShellEvent::SetThreadPermissionMode { command_id, result } => {
                self.apply_mode_command_result(command_id, result, cx);
                self.sync_queue_tail_only(cx);
                true
            }
            ShellEvent::EditQueuedMessage {
                command_id,
                attempt_id,
                result,
            } => self.apply_queue_edit_reply(command_id, attempt_id, result, cx),
            ShellEvent::RemoveQueuedMessage { command_id, result } => {
                self.apply_queue_remove_reply(command_id, result, cx)
            }
            event => self.apply_thread_action_reply_event(event, cx),
        }
    }

    fn apply_thread_action_reply_event(
        &mut self,
        event: crate::shell_runner::ShellEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::shell_runner::ShellEvent;
        match event {
            ShellEvent::StopThread { command_id, result } => {
                self.apply_stop_reply(command_id, result, cx)
            }
            ShellEvent::RenameThread { command_id, result } => {
                self.apply_rename_result(&command_id, result, cx)
            }
            ShellEvent::DeleteThread { command_id, result } => {
                self.apply_delete_result(&command_id, result, cx)
            }
            ShellEvent::ThreadsDeleted {
                environment_id,
                thread_ids,
            } => {
                if !crate::thread_data::thread_data_fits_identity(
                    self.state.connection.identity.as_deref(),
                    environment_id.as_deref(),
                ) {
                    return false;
                }
                self.apply_catalog_threads_deleted(&thread_ids, cx);
                true
            }
            ShellEvent::EmergencyStop {
                command_id,
                input,
                result,
            } => self.apply_emergency_reply(command_id, input, result, cx),
            _ => false,
        }
    }
}
