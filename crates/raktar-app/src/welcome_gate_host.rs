//! Main window wiring of the welcome gate of spec 07 B16 to B26, B51, B52 and E13 to E15.

use std::time::Duration;

use gpui::{
    App, AppContext, ClickEvent, Context, Div, Entity, FocusHandle, ParentElement, ScrollHandle,
    Styled, Window, div, px,
};
use raktar_client::ProviderRecord;

use crate::app_lifecycle::{
    has_shell, initial_local_settings, local_settings_path, request_local_settings_read,
    retry_shell, take_local_settings_reads,
};
use crate::appearance::apply_theme;
use crate::control_look::{control_focus_handle, window_focus_origin};
use crate::environment_data::EnvironmentViewData;
use crate::environment_parts::{EnvironmentParts, parse_provider_records};
use crate::error_notice::ErrorOrigin;
use crate::main_window::{MainWindow, open_error_window};
use crate::providers_form_model::DEFAULT_PROVIDER_ID;
use crate::route_view::{CatalogData, Route};
use crate::scroll_bar_view::{ScrollBarView, ScrollSource};
use crate::settings_model::SettingsPageId;
use crate::text_field::{FieldMode, TextConfig, TextFieldProps, TextFieldView, TextModel};
use crate::theme::{MAIN_CONTENT_PADDING, Theme};
use crate::welcome_gate_model::{
    LocalSettingsState, WelcomeAgentSettings, WelcomeEvent, WelcomeGateModel, WelcomeOutput,
    WelcomeProject, WelcomeStartupReport, WelcomeThread,
};
use crate::welcome_gate_texts as gate_texts;
use crate::welcome_gate_view::{
    self, WELCOME_COLUMN_MAX_WIDTH, WelcomeClickAction, WelcomeViewInputs,
};

const WELCOME_PATH_MIN_WIDTH: f32 = 120.0;
const WELCOME_PATH_WIDTH_TOLERANCE: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WelcomeFocusTarget {
    OpenProviders,
    StartWithoutAgent,
    StartPrimary,
    Retry,
    Reload,
}

pub(crate) struct WelcomeGateHost {
    pub(crate) model: WelcomeGateModel,
    pub(crate) now: Duration,
    pub(crate) scroll: ScrollHandle,
    pub(crate) scroll_bar: Entity<ScrollBarView>,
    pub(crate) open_providers_focus: FocusHandle,
    pub(crate) start_without_agent_focus: FocusHandle,
    pub(crate) start_primary_focus: FocusHandle,
    pub(crate) retry_focus: FocusHandle,
    pub(crate) reload_focus: FocusHandle,
    pub(crate) settings_path: String,
    settings_path_field: Option<Entity<TextFieldView>>,
    catalog_revision: u64,
    environment_revision: u64,
    reload_catalog_revision: u64,
    reload_environment_revision: u64,
    reload_retry_pending: bool,
    last_output: WelcomeOutput,
    focus_target: Option<WelcomeFocusTarget>,
    focus_pending: bool,
}

impl WelcomeGateHost {
    pub(crate) fn new(cx: &mut Context<MainWindow>) -> Self {
        let initial = initial_local_settings(cx);
        let model =
            WelcomeGateModel::new().apply(WelcomeEvent::LocalSettings(initial), Duration::ZERO);
        let last_output = model.output(Duration::ZERO);
        let owner = cx.entity_id();
        let scroll = ScrollHandle::new();
        let scroll_bar = ScrollBarView::spawn(
            ScrollSource::Handle(scroll.clone()),
            "scroll-bar-welcome",
            owner,
            cx,
        );
        Self {
            model,
            now: Duration::ZERO,
            scroll,
            scroll_bar,
            open_providers_focus: control_focus_handle(cx),
            start_without_agent_focus: control_focus_handle(cx),
            start_primary_focus: control_focus_handle(cx),
            retry_focus: control_focus_handle(cx),
            reload_focus: control_focus_handle(cx),
            settings_path: local_settings_path(cx),
            settings_path_field: None,
            catalog_revision: 0,
            environment_revision: 0,
            reload_catalog_revision: 0,
            reload_environment_revision: 0,
            reload_retry_pending: false,
            last_output,
            focus_target: None,
            focus_pending: false,
        }
    }

    fn handle(&self, target: WelcomeFocusTarget) -> &FocusHandle {
        match target {
            WelcomeFocusTarget::OpenProviders => &self.open_providers_focus,
            WelcomeFocusTarget::StartWithoutAgent => &self.start_without_agent_focus,
            WelcomeFocusTarget::StartPrimary => &self.start_primary_focus,
            WelcomeFocusTarget::Retry => &self.retry_focus,
            WelcomeFocusTarget::Reload => &self.reload_focus,
        }
    }

    pub(crate) fn record_catalog_data(&mut self) {
        if self.reload_retry_pending {
            return;
        }
        self.catalog_revision = self.catalog_revision.saturating_add(1);
    }

    pub(crate) fn record_environment_data(&mut self) {
        if self.reload_retry_pending {
            return;
        }
        self.environment_revision = self.environment_revision.saturating_add(1);
    }

    fn apply_reload(&mut self, now: Duration) {
        self.model.apply_in_place(WelcomeEvent::Reload, now);
        self.reload_catalog_revision = self.catalog_revision;
        self.reload_environment_revision = self.environment_revision;
        self.reload_retry_pending = true;
    }

    pub(crate) fn end_reload_wait(&mut self) {
        self.reload_retry_pending = false;
    }
}

struct WelcomeEnvironmentFacts {
    live: bool,
    startup_report: Option<WelcomeStartupReport>,
    settings: WelcomeAgentSettings,
    record: Option<ProviderRecord>,
}

impl MainWindow {
    pub fn welcome_gate_output(&self) -> WelcomeOutput {
        self.welcome_gate.model.output(self.welcome_gate.now)
    }

    pub fn welcome_local_settings_state(&self) -> LocalSettingsState {
        self.welcome_gate.model.local_settings_state()
    }

    pub fn welcome_start_without_agent_focus(&self) -> &FocusHandle {
        &self.welcome_gate.start_without_agent_focus
    }

    pub fn welcome_start_primary_focus(&self) -> &FocusHandle {
        &self.welcome_gate.start_primary_focus
    }

    pub fn welcome_retry_focus(&self) -> &FocusHandle {
        &self.welcome_gate.retry_focus
    }

    pub fn welcome_reload_focus(&self) -> &FocusHandle {
        &self.welcome_gate.reload_focus
    }

    pub fn welcome_reload_waiting(&self) -> bool {
        self.welcome_gate.reload_retry_pending
    }

    pub fn welcome_settings_path_field(&self) -> Option<Entity<TextFieldView>> {
        self.welcome_gate.settings_path_field.clone()
    }

    pub fn welcome_start_without_agent(&mut self, cx: &mut Context<Self>) {
        let now = self.welcome_gate.now;
        self.welcome_gate
            .model
            .apply_in_place(WelcomeEvent::StartWithoutAgent, now);
        self.after_welcome_action(cx);
    }

    pub(crate) fn poll_welcome_gate(&mut self, now: Duration, cx: &mut Context<Self>) {
        self.welcome_gate.now = now;
        let outcomes = take_local_settings_reads(cx);
        for outcome in outcomes {
            match outcome {
                Ok(preferences) => {
                    self.welcome_gate.model.apply_in_place(
                        WelcomeEvent::LocalSettings(LocalSettingsState::Ready),
                        now,
                    );
                    cx.set_global(preferences);
                    apply_theme(cx, &preferences);
                }
                Err(_) => {
                    self.welcome_gate.model.apply_in_place(
                        WelcomeEvent::LocalSettings(LocalSettingsState::Failed),
                        now,
                    );
                }
            }
        }
        let output = self.refresh_welcome_state(cx, now, true);
        if matches!(output, WelcomeOutput::Skipped)
            && self.welcome_gate.model.is_finished()
            && self.view.route() == &Route::Home
        {
            self.maybe_start_home_draft(cx);
        }
    }

    pub(crate) fn install_welcome_gate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parts = self.open_parts.clone();
        let path = self.welcome_gate.settings_path.clone();
        let width = welcome_path_field_width(window, cx);
        let model = TextModel::new(TextConfig::single_line().mode(FieldMode::ReadOnly))
            .set_value_at_start(&path, 0);
        let props = TextFieldProps::new(gate_texts::SETTINGS_PATH_LABEL).width(width);
        let field = cx.new(|cx| TextFieldView::new(window, cx, parts, model, props));
        self.welcome_gate.settings_path_field = Some(field);
    }

    pub(crate) fn render_app_area(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let now = self.welcome_gate.now;
        let output = self.refresh_welcome_state(cx, now, false);
        if matches!(output, WelcomeOutput::Skipped) {
            let bar = self.welcome_gate.scroll_bar.clone();
            bar.update(cx, |bar, cx| bar.cancel_drag(cx));
            return self.render_route_area(theme, window, cx);
        }
        if !matches!(output, WelcomeOutput::Gate(_)) {
            let bar = self.welcome_gate.scroll_bar.clone();
            bar.update(cx, |bar, cx| bar.cancel_drag(cx));
        }
        self.apply_welcome_focus(window, cx);
        self.ensure_welcome_path_field(&output, window, cx);
        let clicks = welcome_clicks(cx);
        let input = WelcomeViewInputs {
            focus_origin: window_focus_origin(window, cx),
            open_providers_focus: &self.welcome_gate.open_providers_focus,
            start_without_agent_focus: &self.welcome_gate.start_without_agent_focus,
            start_primary_focus: &self.welcome_gate.start_primary_focus,
            retry_focus: &self.welcome_gate.retry_focus,
            reload_focus: &self.welcome_gate.reload_focus,
            scroll: &self.welcome_gate.scroll,
            scroll_bar: &self.welcome_gate.scroll_bar,
            settings_path: &self.welcome_gate.settings_path,
            settings_path_field: self.welcome_gate.settings_path_field.clone(),
            open_providers_click: clicks.open_providers,
            start_without_agent_click: clicks.start_without_agent,
            start_primary_click: clicks.start_primary,
            retry_click: clicks.retry,
            reload_click: clicks.reload,
        };
        let output_view = welcome_gate_view::render_welcome_output(theme, &output, input);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .h_full()
            .min_w(px(0.0))
            .child(output_view)
    }

    pub(crate) fn welcome_gate_allows_home(&mut self, cx: &mut Context<Self>) -> bool {
        if self.welcome_gate.model.is_finished() {
            return true;
        }
        let now = self.welcome_gate.now;
        self.refresh_welcome_state(cx, now, false);
        self.welcome_gate.model.is_finished()
    }

    fn refresh_welcome_state(
        &mut self,
        cx: &mut Context<Self>,
        now: Duration,
        notify: bool,
    ) -> WelcomeOutput {
        self.welcome_gate.now = now;
        if !self.welcome_gate.model.needs_fact_sync() {
            return self.finish_welcome_state(cx, notify);
        }
        self.sync_welcome_model(cx, now);
        let output = self.welcome_gate.model.decide(now);
        let mut changed = false;
        let want_sidebar = self.app_shown && matches!(output, WelcomeOutput::Skipped);
        if self.frame.has_sidebar() != want_sidebar {
            self.frame = self.frame.clone().set_has_sidebar(want_sidebar);
            changed = true;
        }
        let target = welcome_focus_target(&output);
        if target != self.welcome_gate.focus_target {
            self.welcome_gate.focus_target = target;
            self.welcome_gate.focus_pending = target.is_some();
            changed = true;
        }
        if output != self.welcome_gate.last_output {
            self.welcome_gate.last_output = output.clone();
            changed = true;
        }
        if notify && changed {
            cx.notify();
        }
        output
    }

    fn finish_welcome_state(&mut self, cx: &mut Context<Self>, notify: bool) -> WelcomeOutput {
        let mut changed = false;
        let want_sidebar = self.app_shown;
        if self.frame.has_sidebar() != want_sidebar {
            self.frame = self.frame.clone().set_has_sidebar(want_sidebar);
            changed = true;
        }
        if self.welcome_gate.focus_target.is_some() {
            self.welcome_gate.focus_target = None;
            self.welcome_gate.focus_pending = false;
            changed = true;
        }
        if self.welcome_gate.last_output != WelcomeOutput::Skipped {
            self.welcome_gate.last_output = WelcomeOutput::Skipped;
            changed = true;
        }
        if notify && changed {
            cx.notify();
        }
        WelcomeOutput::Skipped
    }

    fn sync_welcome_model(&mut self, cx: &App, now: Duration) {
        let route_home = self.view.route() == &Route::Home;
        let settings_open = self
            .settings_ui
            .screen
            .read_with(cx, |screen, _| screen.is_open());
        let connection = self.welcome_gate.model.connection();
        let catalog_fresh =
            self.welcome_gate.catalog_revision > self.welcome_gate.reload_catalog_revision;
        let environment_fresh =
            self.welcome_gate.environment_revision > self.welcome_gate.reload_environment_revision;
        let catalog = welcome_catalog_event(connection, self.view.catalog());
        let environment = welcome_environment_facts(&self.environment);
        let model = &mut self.welcome_gate.model;
        model.apply_in_place(WelcomeEvent::SettingsScreenOpen(settings_open), now);
        model.apply_in_place(WelcomeEvent::RouteHome(route_home), now);
        if catalog_fresh {
            model.apply_in_place(catalog, now);
        }
        if environment_fresh {
            model.apply_in_place(
                WelcomeEvent::EnvironmentLive {
                    connection,
                    live: environment.live,
                },
                now,
            );
            model.apply_in_place(
                WelcomeEvent::StartupReport {
                    connection,
                    report: environment.startup_report,
                },
                now,
            );
        }
        model.apply_in_place(
            WelcomeEvent::Agent {
                settings: environment.settings,
                record: environment.record,
            },
            now,
        );
    }

    fn apply_welcome_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.welcome_gate.focus_pending {
            return;
        }
        self.welcome_gate.focus_pending = false;
        let Some(target) = self.welcome_gate.focus_target else {
            return;
        };
        let handle = self.welcome_gate.handle(target).clone();
        window.focus(&handle, cx);
    }

    fn ensure_welcome_path_field(
        &mut self,
        output: &WelcomeOutput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(output, WelcomeOutput::RecoveryRetry { .. }) {
            return;
        }
        let path = self.welcome_gate.settings_path.clone();
        let width = welcome_path_field_width(window, cx);
        if let Some(field) = self.welcome_gate.settings_path_field.clone() {
            field.update(cx, |field, cx| {
                if field.value() != path {
                    field.set_value_quiet_at_start(&path, cx);
                }
                if (field.width() - width).abs() > WELCOME_PATH_WIDTH_TOLERANCE {
                    field.set_width_quiet(width, cx);
                }
            });
        }
    }

    fn after_welcome_action(&mut self, cx: &mut Context<Self>) {
        let now = self.welcome_gate.now;
        let output = self.refresh_welcome_state(cx, now, false);
        if matches!(output, WelcomeOutput::Skipped)
            && self.welcome_gate.model.is_finished()
            && self.view.route() == &Route::Home
        {
            self.maybe_start_home_draft(cx);
        }
        cx.notify();
    }

    fn on_welcome_start_primary_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.welcome_gate.now;
        let enabled = matches!(
            self.welcome_gate.model.output(now),
            WelcomeOutput::Gate(parts) if parts.primary_enabled
        );
        if !enabled {
            return;
        }
        self.welcome_gate
            .model
            .apply_in_place(WelcomeEvent::Start, now);
        self.after_welcome_action(cx);
        window.focus(&self.root_focus, cx);
    }

    fn on_welcome_start_without_agent_click(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.welcome_start_without_agent(cx);
        window.focus(&self.root_focus, cx);
    }

    fn on_welcome_retry_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.welcome_gate.now;
        let enabled = matches!(
            self.welcome_gate.model.output(now),
            WelcomeOutput::RecoveryRetry {
                retry_enabled: true
            }
        );
        if !enabled {
            return;
        }
        self.welcome_gate
            .model
            .apply_in_place(WelcomeEvent::Retry, now);
        request_local_settings_read(cx);
        self.refresh_welcome_state(cx, now, true);
        window.focus(&self.root_focus, cx);
    }

    fn on_welcome_reload_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.welcome_gate.now;
        if !matches!(
            self.welcome_gate.model.output(now),
            WelcomeOutput::RecoveryReload
        ) {
            return;
        }
        self.welcome_gate.apply_reload(now);
        request_local_settings_read(cx);
        let shell_available = has_shell(cx);
        let message = if shell_available {
            retry_shell(cx)
        } else {
            None
        };
        if !shell_available || message.is_some() {
            self.welcome_gate.end_reload_wait();
        }
        if let Some(message) = message {
            open_error_window(cx, ErrorOrigin::Running, message);
        }
        self.refresh_welcome_state(cx, now, true);
        window.focus(&self.root_focus, cx);
    }

    fn on_welcome_open_providers_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.welcome_gate.now;
        let visible = matches!(
            self.welcome_gate.model.output(now),
            WelcomeOutput::Gate(parts) if parts.open_providers_visible
        );
        if !visible {
            return;
        }
        self.open_settings(Some(SettingsPageId::Providers), window, cx);
        self.refresh_welcome_state(cx, now, true);
    }
}

struct WelcomeClicks {
    open_providers: WelcomeClickAction,
    start_without_agent: WelcomeClickAction,
    start_primary: WelcomeClickAction,
    retry: WelcomeClickAction,
    reload: WelcomeClickAction,
}

fn welcome_clicks(cx: &mut Context<MainWindow>) -> WelcomeClicks {
    WelcomeClicks {
        open_providers: Box::new(cx.listener(
            |this: &mut MainWindow, _: &ClickEvent, window, cx| {
                this.on_welcome_open_providers_click(window, cx);
            },
        )),
        start_without_agent: Box::new(cx.listener(
            |this: &mut MainWindow, _: &ClickEvent, window, cx| {
                this.on_welcome_start_without_agent_click(window, cx);
            },
        )),
        start_primary: Box::new(cx.listener(
            |this: &mut MainWindow, _: &ClickEvent, window, cx| {
                this.on_welcome_start_primary_click(window, cx);
            },
        )),
        retry: Box::new(
            cx.listener(|this: &mut MainWindow, _: &ClickEvent, window, cx| {
                this.on_welcome_retry_click(window, cx);
            }),
        ),
        reload: Box::new(
            cx.listener(|this: &mut MainWindow, _: &ClickEvent, window, cx| {
                this.on_welcome_reload_click(window, cx);
            }),
        ),
    }
}

fn welcome_catalog_event(connection: u64, catalog: &CatalogData) -> WelcomeEvent {
    let projects = catalog
        .projects
        .iter()
        .map(|project| WelcomeProject {
            project_id: project.project_id.clone(),
            workspace_root: project.workspace_root.clone(),
        })
        .collect();
    let threads = catalog
        .threads
        .iter()
        .map(|thread| WelcomeThread {
            thread_id: thread.thread_id.clone(),
            project_id: thread.project_id.clone(),
            has_user_message: thread.last_person_message_at.is_some(),
            has_run_or_active_work: thread.presented_run.is_some(),
        })
        .collect();
    WelcomeEvent::Catalog {
        connection,
        phase: catalog.phase,
        projects,
        threads,
    }
}

fn welcome_environment_facts(environment: &EnvironmentViewData) -> WelcomeEnvironmentFacts {
    let live = matches!(environment, EnvironmentViewData::Live(_));
    let Some(parts) = environment.parts() else {
        return WelcomeEnvironmentFacts {
            live,
            startup_report: None,
            settings: WelcomeAgentSettings::default(),
            record: None,
        };
    };
    let startup_report = (*parts.startup_report)
        .as_ref()
        .and_then(WelcomeStartupReport::from_value);
    let (settings, record) = welcome_agent_and_record(parts);
    WelcomeEnvironmentFacts {
        live,
        startup_report,
        settings,
        record,
    }
}

fn welcome_agent_and_record(
    parts: &EnvironmentParts,
) -> (WelcomeAgentSettings, Option<ProviderRecord>) {
    let stored = parts.local_agent_settings.first();
    let provider_id = stored.map_or(DEFAULT_PROVIDER_ID, |settings| {
        settings.provider_id.as_str()
    });
    let settings = stored.map_or_else(WelcomeAgentSettings::default, |settings| {
        WelcomeAgentSettings {
            display_name: settings.display_name.clone(),
            enabled: settings.enabled,
        }
    });
    let record = parse_provider_records(&parts.provider_records)
        .into_iter()
        .find(|record| record.provider_id == provider_id);
    (settings, record)
}

fn welcome_focus_target(output: &WelcomeOutput) -> Option<WelcomeFocusTarget> {
    match output {
        WelcomeOutput::Gate(parts) => {
            if parts.start_without_agent_visible {
                Some(WelcomeFocusTarget::StartWithoutAgent)
            } else if parts.primary_enabled {
                Some(WelcomeFocusTarget::StartPrimary)
            } else if parts.open_providers_visible {
                Some(WelcomeFocusTarget::OpenProviders)
            } else {
                None
            }
        }
        WelcomeOutput::RecoveryRetry {
            retry_enabled: true,
        } => Some(WelcomeFocusTarget::Retry),
        WelcomeOutput::RecoveryReload => Some(WelcomeFocusTarget::Reload),
        WelcomeOutput::Pending
        | WelcomeOutput::RecoveryRetry {
            retry_enabled: false,
        }
        | WelcomeOutput::Skipped => None,
    }
}

fn welcome_path_field_width(window: &Window, cx: &App) -> f32 {
    let available = crate::window_frame::content_viewport_size_for_window(window, cx)
        .width
        .as_f32()
        - 2.0 * MAIN_CONTENT_PADDING;
    available.clamp(WELCOME_PATH_MIN_WIDTH, WELCOME_COLUMN_MAX_WIDTH)
}

#[cfg(test)]
mod tests {
    use raktar_client::CatalogPhase;

    use super::*;
    use crate::catalog_data::{PresentedRunRow, ThreadRow};

    fn row(thread_id: &str, presented_run: Option<PresentedRunRow>) -> ThreadRow {
        ThreadRow {
            thread_id: thread_id.to_string(),
            project_id: "p1".to_string(),
            title: "Alpha".to_string(),
            retired: false,
            created_at: None,
            last_person_message_at: None,
            provider: String::new(),
            presented_run,
            ..Default::default()
        }
    }

    #[test]
    fn b18_catalog_event_marks_active_work_from_presented_run() {
        let catalog = CatalogData {
            phase: CatalogPhase::Live,
            projects: Vec::new().into(),
            threads: vec![
                row("t1", None),
                row(
                    "t2",
                    Some(PresentedRunRow {
                        run_id: "r1".to_string(),
                        status: "running".to_string(),
                        ..Default::default()
                    }),
                ),
            ]
            .into(),
        };
        let WelcomeEvent::Catalog { threads, .. } = welcome_catalog_event(0, &catalog) else {
            panic!("expected catalog event");
        };
        assert!(!threads[0].has_run_or_active_work);
        assert!(threads[1].has_run_or_active_work);
    }
}
