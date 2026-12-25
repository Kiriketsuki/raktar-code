//! Main window wiring for the draft route, composer and saved draft writes.

use std::sync::Arc;

use gpui::{App, AppContext, Context, Entity, FocusHandle, Subscription, Window};

use crate::app_lifecycle::{
    local_state, saved_unsent_text, set_draft_text, set_drafts, set_thread_text, set_thread_texts,
    with_drafts,
};
use crate::composer_model::{TextCheck, changed_environment_identity, text_check};
use crate::composer_texts;
use crate::composer_view::{ComposerEvent, ComposerView};
use crate::draft_model::{draft_content, draft_route_missing, draft_top_bar};
use crate::draft_rows_model::next_open_draft_text;
use crate::draft_view::DraftRenderInput;
use crate::local_state::{Draft, ThreadTextKey};
use crate::main_window::MainWindow;
use crate::open_parts_state::OpenPartsState;
use crate::route_view::{Route, TopBarContent};
use crate::saved_text::delete_environment_saved_data;
use crate::shell_runner::ShellSnapshot;
use crate::theme::{COMPOSER_BANNER_HEIGHT, TOP_BAR_HEIGHT, Theme};
use crate::timeline_layout::column_layout;
use crate::timeline_view::TimelineView;

#[derive(Default)]
pub struct DraftHost {
    pub composer: Option<Entity<ComposerView>>,
    pub bound_draft_id: Option<String>,
    pub open_draft_text: Option<Arc<str>>,
    pub focus_pending: bool,
    pub reset_pending: bool,
    pub area_width: f32,
    pub text_check: TextCheck,
    pub last_environment_identity: Option<String>,
    subscriptions: Vec<Subscription>,
}

impl DraftHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn install(
        &mut self,
        window: &mut Window,
        cx: &mut Context<MainWindow>,
        open_parts: Entity<OpenPartsState>,
        free_focus: FocusHandle,
    ) {
        let composer = cx
            .new(|composer_cx| ComposerView::new(window, composer_cx, open_parts, free_focus, ""));
        self.composer = Some(composer.clone());
        let composer_subscription =
            cx.subscribe_in(&composer, window, |this, _composer, event, window, cx| {
                this.on_composer_event(event, window, cx);
            });
        self.subscriptions.push(composer_subscription);
    }
}

impl MainWindow {
    pub(crate) fn install_drafts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open_parts = self.open_parts.clone();
        let root_focus = self.root_focus.clone();
        self.drafts.install(window, cx, open_parts, root_focus);
    }

    pub(crate) fn apply_snapshot_with_draft_cleanup(
        &mut self,
        snapshot: ShellSnapshot,
        cx: &mut Context<Self>,
    ) {
        let old_identity = self
            .drafts
            .last_environment_identity
            .clone()
            .or_else(|| crate::app_lifecycle::last_environment_identity(cx))
            .or_else(|| self.state.connection.identity.clone());
        self.state.apply_snapshot(snapshot);
        if let Some(current) = self.state.connection.identity.clone() {
            self.drafts.last_environment_identity = Some(current.clone());
            crate::app_lifecycle::set_last_environment_identity(cx, current);
        }
        self.on_environment_identity_changed(old_identity, cx);
    }

    pub fn composer_view(&self) -> Option<Entity<ComposerView>> {
        self.drafts.composer.clone()
    }

    /// Put drafts in memory for the picture examples.
    pub fn seed_picture_drafts(&mut self, drafts: Vec<Draft>, cx: &mut Context<Self>) {
        let map = drafts
            .into_iter()
            .map(|draft| (draft.draft_id.clone(), draft))
            .collect();
        set_drafts(cx, map);
        cx.notify();
    }

    pub(crate) fn sync_composer_for_route(&mut self, cx: &mut Context<Self>) {
        self.sync_thread_composer(cx);
        let route_draft = self.view.route().draft_id().map(str::to_string);
        if route_draft == self.drafts.bound_draft_id {
            if route_draft.is_some() {
                self.drafts.focus_pending = true;
            }
            return;
        }
        let bound = self.drafts.bound_draft_id.clone();
        let current = self.drafts.open_draft_text.clone();
        self.drafts.open_draft_text = with_drafts(cx, |drafts| {
            next_open_draft_text(
                bound.as_deref(),
                route_draft.as_deref(),
                drafts,
                current.as_deref(),
            )
        })
        .flatten()
        .map(Arc::<str>::from);
        self.drafts.bound_draft_id = route_draft.clone();
        self.drafts.focus_pending = route_draft.is_some();
        self.drafts.reset_pending = route_draft.is_some();
        let Some(draft_id) = route_draft else {
            if self.current_thread_key().is_none() {
                if let Some(composer) = self.drafts.composer.clone() {
                    composer.update(cx, |composer, cx| composer.set_text("", cx));
                }
                self.drafts.text_check = TextCheck::Empty;
                self.drafts.reset_pending = true;
            }
            return;
        };
        let draft = with_drafts(cx, |drafts| drafts.get(&draft_id).cloned()).flatten();
        let text = draft
            .as_ref()
            .map(|draft| promoting_draft_text(draft, cx))
            .unwrap_or_default();
        if let Some(composer) = self.drafts.composer.clone() {
            composer.update(cx, |composer, cx| composer.set_text(&text, cx));
        }
        self.drafts.text_check = text_check(&text);
    }

    pub(crate) fn apply_draft_composer_requests(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.drafts.focus_pending && !self.drafts.reset_pending {
            return;
        }
        let Some(composer) = self.drafts.composer.clone() else {
            return;
        };
        let handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
        if self.drafts.reset_pending {
            window.notify_text_input_changed(&handle);
            window.notify_text_selection_changed(&handle);
            self.drafts.reset_pending = false;
        }
        if self.drafts.focus_pending
            && self.open_parts.read(cx).is_empty()
            && self.view.route().draft_id().is_some()
        {
            window.focus(&handle, cx);
            self.drafts.focus_pending = false;
        }
    }

    pub(crate) fn on_composer_event(
        &mut self,
        event: &ComposerEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ComposerEvent::Changed => {
                if self.current_thread_key().is_some() {
                    self.on_thread_text_changed(window, cx);
                    return;
                }
                if self.save_promoting_draft_text(cx) {
                    return;
                }
            }
            ComposerEvent::Send => {
                self.on_composer_send(cx);
                return;
            }
            ComposerEvent::TimelineScroll { action, is_held } => {
                self.on_composer_scroll(*action, *is_held, cx);
                return;
            }
            ComposerEvent::FocusIn | ComposerEvent::FocusOut => {
                self.sync_composer_focus_for_approvals(window, cx);
                return;
            }
        }
        let Some(draft_id) = self.view.route().draft_id().map(str::to_string) else {
            return;
        };
        let Some(composer) = self.drafts.composer.clone() else {
            return;
        };
        let text = composer.read_with(cx, |composer, cx| composer.text(cx));
        self.drafts.text_check = text_check(&text);
        set_draft_text(cx, &draft_id, text);
    }

    fn save_promoting_draft_text(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(draft_id) = self.view.route().draft_id().map(str::to_string) else {
            return false;
        };
        let target = with_drafts(cx, |drafts| {
            drafts.get(&draft_id).and_then(|draft| {
                draft
                    .is_promoting()
                    .then(|| draft.promotion_target.clone())
                    .flatten()
            })
        })
        .flatten();
        let Some(target) = target else {
            return false;
        };
        let Some(composer) = self.drafts.composer.clone() else {
            return false;
        };
        let text = composer.read_with(cx, |composer, cx| composer.text(cx));
        self.drafts.text_check = text_check(&text);
        let key = ThreadTextKey::new(target.environment_id, target.thread_id);
        set_thread_text(cx, &key, text);
        true
    }

    pub(crate) fn on_environment_identity_changed(
        &mut self,
        old_identity: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(old_identity) = changed_environment_identity(
            old_identity.as_deref(),
            self.state.connection.identity.as_deref(),
        )
        .map(str::to_string) else {
            return;
        };
        self.on_queue_environment_identity_changed(&old_identity, cx);
        let had_pending_save = self.clear_composer_work_for_environment(&old_identity, cx);
        self.on_thread_actions_environment_changed(cx);
        self.view = self.view.clone().clear_thread();
        self.timeline
            .update(cx, |timeline, cx| timeline.reset_for_environment_change(cx));
        self.reset_stop_for_environment_change();
        self.reset_run_failure_for_environment_change(cx);
        self.reset_visits_for_environment_change();
        let Some(next) =
            local_state(cx).map(|state| delete_environment_saved_data(state, &old_identity))
        else {
            self.clear_open_thread_composer_for_environment(&old_identity, cx);
            return;
        };
        let draft_gone = draft_route_missing(self.view.route(), &next.drafts);
        self.prune_discard_undo_for_environment(&old_identity, cx);
        set_drafts(cx, next.drafts);
        set_thread_texts(cx, next.thread_texts);
        self.finish_identity_change_for_environment(
            &old_identity,
            had_pending_save,
            draft_gone,
            cx,
        );
        if draft_gone {
            self.view = self.view.clone().replace(Route::Home);
            self.maybe_start_home_draft(cx);
            self.sync_composer_for_route(cx);
        }
    }

    pub(crate) fn draft_render_input(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<DraftRenderInput> {
        let draft_id = self.view.route().draft_id()?;
        let content = with_drafts(cx, |drafts| {
            draft_content(draft_id, self.view.catalog(), drafts)
        })
        .flatten()?;
        let window_width = window.viewport_size().width.as_f32();
        let area_width = if self.drafts.area_width > 0.0 {
            self.drafts.area_width
        } else {
            window_width
        };
        let composer_width = column_layout(window_width, area_width).width;
        let view = self.chooser_view_model(cx)?;
        let send_row = self.composer_control_row(theme, &view, composer_width, window, cx);
        let below_mode_row = self.draft_below_mode_row(theme, &view, composer_width, window, cx);
        let composer = self.drafts.composer.clone();
        if let Some(composer) = composer.as_ref() {
            composer.update(cx, |composer, cx| composer.set_width(composer_width, cx));
        }
        let composer_height = composer
            .as_ref()
            .map(|composer| composer.read_with(cx, |composer, cx| composer.height(cx)))
            .unwrap_or(0.0);
        let (limit_notice, banner, banner_height) = self.draft_overlays();
        let timeline: Option<Entity<TimelineView>> =
            content.promoting.then(|| self.timeline.clone());
        let window_height = window.viewport_size().height.as_f32();
        let area_height = (window_height - TOP_BAR_HEIGHT - self.top_notice_height()).max(0.0);
        Some(DraftRenderInput {
            content,
            composer,
            composer_height,
            composer_width,
            provider_line: None,
            send_row,
            below_mode_row,
            timeline,
            limit_notice,
            banner,
            banner_height,
            window_height,
            area_height,
            on_area_width: cx.weak_entity(),
        })
    }

    fn draft_overlays(
        &self,
    ) -> (
        Option<String>,
        Option<Entity<crate::notice_view::StandingNoticeView>>,
        f32,
    ) {
        let limit_notice = match self.drafts.text_check {
            TextCheck::TooLong { excess } => Some(composer_texts::too_long_notice(excess)),
            _ => None,
        };
        let banner = if matches!(self.view.route(), Route::Draft { .. }) {
            self.notice_view.clone()
        } else {
            None
        };
        let banner_height = if banner.is_some() {
            COMPOSER_BANNER_HEIGHT
        } else {
            0.0
        };
        (limit_notice, banner, banner_height)
    }

    pub fn top_bar_content(&self, cx: &App) -> TopBarContent {
        if let Route::Draft { draft_id } = self.view.route()
            && let Some(content) = with_drafts(cx, |drafts| {
                draft_top_bar(self.view.catalog(), drafts, draft_id)
            })
        {
            return content;
        }
        self.view.top_bar()
    }

    pub(crate) fn route_is_missing_draft(&self, cx: &App) -> bool {
        with_drafts(cx, |drafts| draft_route_missing(self.view.route(), drafts)).unwrap_or(false)
    }

    pub(crate) fn observe_draft_area_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if width <= 0.0 || (width - self.drafts.area_width).abs() <= f32::EPSILON {
            return;
        }
        self.drafts.area_width = width;
        cx.notify();
    }
}

fn promoting_draft_text(draft: &Draft, cx: &App) -> String {
    if draft.is_promoting()
        && let Some(target) = draft.promotion_target.as_ref()
    {
        let key = ThreadTextKey::new(target.environment_id.clone(), target.thread_id.clone());
        return saved_unsent_text(cx, &key).unwrap_or_default();
    }
    draft.text.clone()
}
