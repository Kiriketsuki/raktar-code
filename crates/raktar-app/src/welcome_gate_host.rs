//! Main window wiring of the welcome gate of spec 07 B16 to B26, B51, B52 and E13 to E15.

use std::time::Duration;

use gpui::{
    App, ClickEvent, Context, Div, FocusHandle, ParentElement, ScrollHandle, Styled, Window, div,
    px,
};
use raktar_client::ProviderRecord;

use crate::app_lifecycle::{
    initial_local_settings, request_local_settings_read, retry_shell, take_local_settings_reads,
};
use crate::appearance::apply_theme;
use crate::environment_data::EnvironmentViewData;
use crate::environment_parts::EnvironmentParts;
use crate::error_notice::ErrorOrigin;
use crate::main_window::{MainWindow, open_error_window};
use crate::route_view::{CatalogData, Route};
use crate::settings_model::SettingsPageId;
use crate::theme::Theme;
use crate::welcome_gate_model::{
    LocalSettingsState, WelcomeAgentSettings, WelcomeEvent, WelcomeGateModel, WelcomeOutput,
    WelcomeProject, WelcomeStartupReport, WelcomeThread,
};
use crate::welcome_gate_view::{self, WelcomeClickAction, WelcomeViewInputs};

const DEFAULT_PROVIDER_ID: &str = "local-acp";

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
    pub(crate) open_providers_focus: FocusHandle,
    pub(crate) start_without_agent_focus: FocusHandle,
    pub(crate) start_primary_focus: FocusHandle,
    pub(crate) retry_focus: FocusHandle,
    pub(crate) reload_focus: FocusHandle,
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
        Self {
            model,
            now: Duration::ZERO,
            scroll: ScrollHandle::new(),
            open_providers_focus: cx.focus_handle().tab_stop(true),
            start_without_agent_focus: cx.focus_handle().tab_stop(true),
            start_primary_focus: cx.focus_handle().tab_stop(true),
            retry_focus: cx.focus_handle().tab_stop(true),
            reload_focus: cx.focus_handle().tab_stop(true),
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
        if matches!(output, WelcomeOutput::Skipped) && self.view.route() == &Route::Home {
            self.maybe_start_home_draft(cx);
        }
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
            return self.render_route_area(theme, window, cx);
        }
        self.apply_welcome_focus(window, cx);
        let clicks = welcome_clicks(cx);
        let input = WelcomeViewInputs {
            open_providers_focus: &self.welcome_gate.open_providers_focus,
            start_without_agent_focus: &self.welcome_gate.start_without_agent_focus,
            start_primary_focus: &self.welcome_gate.start_primary_focus,
            retry_focus: &self.welcome_gate.retry_focus,
            reload_focus: &self.welcome_gate.reload_focus,
            scroll: &self.welcome_gate.scroll,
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
        let now = self.welcome_gate.now;
        matches!(
            self.refresh_welcome_state(cx, now, false),
            WelcomeOutput::Skipped
        )
    }

    fn refresh_welcome_state(
        &mut self,
        cx: &mut Context<Self>,
        now: Duration,
        notify: bool,
    ) -> WelcomeOutput {
        self.welcome_gate.now = now;
        self.sync_welcome_model(cx, now);
        let output = self.welcome_gate.model.output(now);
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

    fn sync_welcome_model(&mut self, cx: &App, now: Duration) {
        let route_home = self.view.route() == &Route::Home;
        let settings_open = self
            .settings_ui
            .screen
            .read_with(cx, |screen, _| screen.is_open());
        let catalog = welcome_catalog_event(self.view.catalog());
        let environment = welcome_environment_facts(&self.environment);
        let model = &mut self.welcome_gate.model;
        model.apply_in_place(WelcomeEvent::SettingsScreenOpen(settings_open), now);
        model.apply_in_place(WelcomeEvent::RouteHome(route_home), now);
        model.apply_in_place(catalog, now);
        model.apply_in_place(WelcomeEvent::EnvironmentLive(environment.live), now);
        model.apply_in_place(WelcomeEvent::StartupReport(environment.startup_report), now);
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

    fn after_welcome_action(&mut self, cx: &mut Context<Self>) {
        let now = self.welcome_gate.now;
        let output = self.refresh_welcome_state(cx, now, false);
        if matches!(output, WelcomeOutput::Skipped) && self.view.route() == &Route::Home {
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
        self.welcome_gate
            .model
            .apply_in_place(WelcomeEvent::Reload, now);
        request_local_settings_read(cx);
        if let Some(message) = retry_shell(cx) {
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

fn welcome_catalog_event(catalog: &CatalogData) -> WelcomeEvent {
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
            has_run_or_active_work: false,
        })
        .collect();
    WelcomeEvent::Catalog {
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
    let record = parts
        .provider_records
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|value| serde_json::from_value::<ProviderRecord>(value.clone()).ok())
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
