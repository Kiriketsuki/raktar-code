//! Main window wiring for the settings screen, its control and its notice.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{App, AppContext, Context, Div, Entity, FocusHandle, Stateful, Task, Window, div, px};

use crate::appearance::apply_theme;
use crate::main_window::{AppRuntime, MainWindow, runtime_now};
use crate::notice_view::NoticeHost;
use crate::notices::{Notice, NoticeKind};
use crate::open_parts_state::OpenPartsState;
use crate::preferences::PreferenceWriteOutcome;
use crate::settings_model::{SettingsPageId, resolve_preference_write};
use crate::settings_screen::{SettingsScreen, current_preferences};
use crate::settings_texts as texts;
use crate::shell_runner::SHELL_POLL_INTERVAL;

pub struct SettingsUi {
    pub(crate) screen: Entity<SettingsScreen>,
    pub(crate) sidebar_focus: FocusHandle,
    notice_host: Option<Entity<NoticeHost>>,
    pending_notices: Vec<Notice>,
}

impl SettingsUi {
    pub fn new(
        cx: &mut Context<MainWindow>,
        open_parts: Entity<OpenPartsState>,
        fallback_focus: FocusHandle,
    ) -> Self {
        let screen = cx.new(|cx| SettingsScreen::new(cx, open_parts, fallback_focus));
        Self {
            screen,
            sidebar_focus: cx.focus_handle(),
            notice_host: None,
            pending_notices: Vec::new(),
        }
    }

    pub(crate) fn install_notice_host(
        &mut self,
        window: &mut Window,
        cx: &mut Context<MainWindow>,
    ) {
        self.notice_host = Some(cx.new(|cx| NoticeHost::new(window, cx)));
    }

    pub(crate) fn apply_preference_outcomes(
        &mut self,
        outcomes: Vec<PreferenceWriteOutcome>,
        cx: &mut Context<MainWindow>,
    ) {
        let mut changed = false;
        for outcome in outcomes {
            let current = current_preferences(cx);
            let resolution = resolve_preference_write(current, outcome);
            if resolution.show_theme_notice {
                self.pending_notices.push(Notice::timed(
                    texts::THEME_NOTICE_ID,
                    NoticeKind::Error,
                    texts::THEME_NOT_SAVED_NOTICE,
                ));
                changed = true;
            }
            if resolution.preferences != current {
                cx.set_global(resolution.preferences);
                apply_theme(cx, &resolution.preferences);
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn with_layers(
        &mut self,
        mut root: Stateful<Div>,
        window: &mut Window,
        cx: &mut Context<MainWindow>,
    ) -> Stateful<Div> {
        root = root.child(self.screen.clone());
        let Some(host) = self.notice_host.clone() else {
            return root;
        };
        let pending = std::mem::take(&mut self.pending_notices);
        for notice in pending {
            host.update(cx, |host, cx| host.push(notice, window, cx));
        }
        root.child(
            div()
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .size_full()
                .child(host),
        )
    }
}

impl MainWindow {
    pub fn open_settings(
        &mut self,
        page: Option<SettingsPageId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_overlay_for_navigation(window, cx);
        let screen = self.settings_ui.screen.clone();
        screen.update(cx, |screen, cx| screen.open(page, window, cx));
        cx.notify();
    }

    pub(crate) fn on_sidebar_settings_click(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.settings_ui.sidebar_focus, cx);
        self.open_settings(None, window, cx);
    }

    pub fn settings_screen(&self) -> &Entity<SettingsScreen> {
        &self.settings_ui.screen
    }

    pub fn sidebar_settings_focus(&self) -> &FocusHandle {
        &self.settings_ui.sidebar_focus
    }

    pub fn preference_writes_pending(&self, cx: &mut Context<Self>) -> bool {
        cx.read_global(|runtime: &AppRuntime, _| runtime.state_writer.has_pending_preferences())
    }
}

pub(crate) fn poll_state_writer(now: Duration, cx: &mut App) -> Vec<PreferenceWriteOutcome> {
    if !cx.has_global::<AppRuntime>() {
        return Vec::new();
    }
    let now_ms = crate::main_window::duration_ms(now);
    let runtime = cx.global_mut::<AppRuntime>();
    runtime.state_writer.poll(now_ms);
    runtime.state_writer.take_preference_outcomes()
}

pub(crate) fn spawn_poll_task(cx: &mut Context<MainWindow>) -> Task<()> {
    let should_poll = cx
        .try_global::<AppRuntime>()
        .is_some_and(|runtime| runtime.shell.is_some());
    if !should_poll {
        return Task::ready(());
    }
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(SHELL_POLL_INTERVAL).await;
            let alive = this
                .update(&mut *cx, |view, cx| {
                    let now = runtime_now(&*cx);
                    view.poll_at(now, cx);
                })
                .is_ok();
            if !alive {
                break;
            }
        }
    })
}
