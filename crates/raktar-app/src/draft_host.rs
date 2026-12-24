//! Main window wiring for the draft route, composer and saved draft writes.

use gpui::{App, AppContext, Context, Entity, Subscription, Window};

use crate::app_lifecycle::{
    local_state, set_draft_text, set_drafts, set_thread_texts, with_drafts,
};
use crate::composer_view::{ComposerEvent, ComposerView};
use crate::draft_model::{draft_content, draft_route_missing, draft_top_bar};
use crate::draft_view::DraftRenderInput;
use crate::main_window::MainWindow;
use crate::open_parts_state::OpenPartsState;
use crate::route_view::{Route, TopBarContent};
use crate::saved_text::delete_environment_saved_data;
use crate::shell_runner::ShellSnapshot;
use crate::theme::TOP_BAR_HEIGHT;
use crate::timeline_layout::column_layout;

#[derive(Default)]
pub struct DraftHost {
    pub composer: Option<Entity<ComposerView>>,
    pub bound_draft_id: Option<String>,
    pub focus_pending: bool,
    pub reset_pending: bool,
    pub area_width: f32,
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
        focus_lost: Subscription,
    ) {
        let composer =
            cx.new(move |composer_cx| ComposerView::new(window, composer_cx, open_parts, ""));
        self.composer = Some(composer.clone());
        let composer_subscription = cx.subscribe(&composer, |this, _composer, event, cx| {
            this.on_composer_event(event, cx);
        });
        self.subscriptions.push(focus_lost);
        self.subscriptions.push(composer_subscription);
    }
}

impl MainWindow {
    pub(crate) fn install_drafts(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        focus_lost: Subscription,
    ) {
        let open_parts = self.open_parts.clone();
        self.drafts.install(window, cx, open_parts, focus_lost);
    }

    pub(crate) fn apply_snapshot_with_draft_cleanup(
        &mut self,
        snapshot: ShellSnapshot,
        cx: &mut Context<Self>,
    ) {
        let old_identity = self.state.connection.identity.clone();
        self.state.apply_snapshot(snapshot);
        self.on_environment_identity_changed(old_identity, cx);
    }

    pub fn composer_view(&self) -> Option<Entity<ComposerView>> {
        self.drafts.composer.clone()
    }

    pub(crate) fn sync_composer_for_route(&mut self, cx: &mut Context<Self>) {
        let route_draft = self.view.route().draft_id().map(str::to_string);
        if route_draft == self.drafts.bound_draft_id {
            return;
        }
        self.drafts.bound_draft_id = route_draft.clone();
        self.drafts.focus_pending = route_draft.is_some();
        self.drafts.reset_pending = route_draft.is_some();
        let Some(draft_id) = route_draft else {
            return;
        };
        let text = with_drafts(cx, |drafts| {
            drafts.get(&draft_id).map(|draft| draft.text.clone())
        })
        .flatten()
        .unwrap_or_default();
        if let Some(composer) = self.drafts.composer.clone() {
            composer.update(cx, |composer, cx| composer.set_text(&text, cx));
        }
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

    pub(crate) fn on_composer_event(&mut self, event: &ComposerEvent, cx: &mut Context<Self>) {
        if !matches!(event, ComposerEvent::Changed) {
            return;
        }
        let Some(draft_id) = self.view.route().draft_id().map(str::to_string) else {
            return;
        };
        let Some(composer) = self.drafts.composer.clone() else {
            return;
        };
        let text = composer.read_with(cx, |composer, cx| composer.text(cx));
        set_draft_text(cx, &draft_id, text);
    }

    pub(crate) fn on_environment_identity_changed(
        &mut self,
        old_identity: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(old_identity) = old_identity else {
            return;
        };
        let Some(new_identity) = self.state.connection.identity.clone() else {
            return;
        };
        if old_identity == new_identity {
            return;
        }
        let Some(next) =
            local_state(cx).map(|state| delete_environment_saved_data(state, &old_identity))
        else {
            return;
        };
        let draft_gone = draft_route_missing(self.view.route(), &next.drafts);
        set_drafts(cx, next.drafts);
        set_thread_texts(cx, next.thread_texts);
        if draft_gone {
            self.view = self.view.clone().replace(Route::Home);
            self.maybe_start_home_draft(cx);
            self.sync_composer_for_route(cx);
        }
    }

    pub(crate) fn draft_render_input(
        &self,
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
        let composer = self.drafts.composer.clone();
        if let Some(composer) = composer.as_ref() {
            composer.update(cx, |composer, cx| composer.set_width(composer_width, cx));
        }
        let composer_height = composer
            .as_ref()
            .map(|composer| composer.read_with(cx, |composer, cx| composer.height(cx)))
            .unwrap_or(0.0);
        let window_height = window.viewport_size().height.as_f32();
        let area_height = (window_height - TOP_BAR_HEIGHT).max(0.0);
        let weak = cx.weak_entity();
        let on_area_width = Box::new(move |width: f32, cx: &mut App| {
            let _ = weak.update(cx, |view, cx| view.observe_draft_area_width(width, cx));
        });
        Some(DraftRenderInput {
            content,
            composer,
            composer_height,
            window_height,
            area_height,
            on_area_width,
        })
    }

    pub fn top_bar_content(&self, cx: &App) -> TopBarContent {
        if let Route::Draft { draft_id } = self.view.route() {
            if let Some(content) = with_drafts(cx, |drafts| {
                draft_top_bar(self.view.catalog(), drafts, draft_id)
            }) {
                return content;
            }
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
