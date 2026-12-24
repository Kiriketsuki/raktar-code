//! Main window wiring for the draft route, composer and saved draft writes.

use gpui::{App, AppContext, Context, Entity, Subscription, Window};

use crate::composer_view::{ComposerEvent, ComposerView};
use crate::draft_model::{draft_composer_width, draft_content, draft_route_missing, draft_top_bar};
use crate::draft_view::DraftRenderInput;
use crate::main_window::{AppRuntime, MainWindow, duration_ms, runtime_now};
use crate::notices::Notice;
use crate::open_parts_state::OpenPartsState;
use crate::route_view::{Route, TopBarContent};
use crate::saved_text::delete_environment_saved_data;
use crate::shell_runner::ShellSnapshot;
use crate::sidebar_frame::SidebarMode;
use crate::theme::{SIDEBAR_WIDTH, TOP_BAR_HEIGHT};

#[derive(Default)]
pub struct DraftHost {
    pub composer: Option<Entity<ComposerView>>,
    pub bound_draft_id: Option<String>,
    pub focus_pending: bool,
    pub reset_pending: bool,
    pub notices: Vec<Notice>,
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

    pub fn push_notice(&mut self, notice: Notice) {
        self.notices.push(notice);
    }

    pub fn pending_notices(&self) -> &[Notice] {
        &self.notices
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

    pub fn pending_notices(&self) -> &[Notice] {
        self.drafts.pending_notices()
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
        let text = cx
            .try_global::<AppRuntime>()
            .and_then(|runtime| runtime.state_writer.state().drafts.get(&draft_id))
            .map(|draft| draft.text.clone())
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
        let now_ms = duration_ms(runtime_now(&*cx));
        if !cx.has_global::<AppRuntime>() {
            return;
        }
        cx.global_mut::<AppRuntime>()
            .state_writer
            .set_draft_text(&draft_id, text, now_ms);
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
        let Some((drafts, thread_texts)) = cx.try_global::<AppRuntime>().map(|runtime| {
            let state = runtime.state_writer.state().clone();
            let next = delete_environment_saved_data(state, &old_identity);
            (next.drafts, next.thread_texts)
        }) else {
            return;
        };
        let draft_gone = draft_route_missing(self.view.route(), &drafts);
        let now_ms = duration_ms(runtime_now(&*cx));
        let runtime = cx.global_mut::<AppRuntime>();
        runtime.state_writer.set_drafts(drafts, now_ms);
        runtime.state_writer.set_thread_texts(thread_texts, now_ms);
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
        let content = {
            let runtime = cx.try_global::<AppRuntime>()?;
            draft_content(
                draft_id,
                self.view.catalog(),
                &runtime.state_writer.state().drafts,
            )?
        };
        let window_width = window.viewport_size().width.as_f32();
        let area_width = self.main_area_width(window_width);
        let composer_width = draft_composer_width(window_width, area_width);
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
        Some(DraftRenderInput {
            content,
            composer,
            composer_height,
            window_height,
            area_height,
        })
    }

    pub fn top_bar_content(&self, cx: &App) -> TopBarContent {
        if let Route::Draft { draft_id } = self.view.route()
            && let Some(runtime) = cx.try_global::<AppRuntime>()
        {
            return draft_top_bar(
                self.view.catalog(),
                &runtime.state_writer.state().drafts,
                draft_id,
            );
        }
        self.view.top_bar()
    }

    pub(crate) fn route_is_missing_draft(&self, cx: &App) -> bool {
        cx.try_global::<AppRuntime>().is_some_and(|runtime| {
            draft_route_missing(self.view.route(), &runtime.state_writer.state().drafts)
        })
    }

    fn main_area_width(&self, window_width: f32) -> f32 {
        match self.frame.view().sidebar {
            SidebarMode::Docked => (window_width - SIDEBAR_WIDTH).max(0.0),
            SidebarMode::Overlay | SidebarMode::Nothing => window_width,
        }
    }
}
