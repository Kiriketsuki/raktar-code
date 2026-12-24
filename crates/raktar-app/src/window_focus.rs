//! Main window Tab stepping, sidebar scroll-into-view and B73 focus recovery.

use gpui::{Context, FocusHandle, KeyDownEvent, ScrollStrategy, Window};

use crate::control_look::{
    handle_window_tab, is_plain_tab_key, record_keyboard_focus_step, record_lost_control_focus,
    sync_focus_origin,
};
use crate::control_look_rule::{
    FocusArea, RecoveryAvailability, RecoveryTarget, focus_recovery_target,
};
use crate::main_window::MainWindow;
use crate::sidebar_frame::SidebarMode;
use crate::thread_list_view::thread_row_id;

struct SidebarRowEntry {
    row_key: String,
    list_index: usize,
}

impl MainWindow {
    pub(crate) fn record_current_focus(&mut self, window: &Window, cx: &Context<Self>) {
        let Some(focused) = window.focused(cx) else {
            return;
        };
        if !focused.is_rendered(window) {
            return;
        }
        self.last_focus_area = self.classify_focus_area(&focused, window, cx);
        self.last_focused_handle = Some(focused);
    }

    pub(crate) fn handle_main_window_tab(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !is_plain_tab_key(event) {
            return false;
        }
        let backwards = event.keystroke.modifiers.shift;
        if self.step_sidebar_tab(backwards, window, cx) {
            return true;
        }
        if !handle_window_tab(event, window, cx) {
            return false;
        }
        self.scroll_focused_sidebar_row_into_view(window, cx);
        true
    }

    pub(crate) fn restore_focus_after_loss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(lost) = self.last_focused_handle.clone()
            && !lost.is_rendered(window)
        {
            record_lost_control_focus(lost, cx);
        }
        let rows = self.sidebar_interactive_rows();
        let settings_open = self.settings_ui.screen.read(cx).is_open();
        let settings_dialog_open = settings_open
            && self
                .settings_ui
                .screen
                .read_with(cx, |screen, cx| screen.dialog_is_open(cx));
        let add_step_open = self.add_step.read(cx).is_open();
        let availability = RecoveryAvailability {
            sidebar_rows: rows.len(),
            has_composer: self.active_composer_focus(cx).is_some(),
            has_work_panel: self.work_panel.panel_focus.is_rendered(window)
                || self.work_panel.toggle_focus.is_rendered(window),
            settings_dialog_open,
            settings_open,
            add_step_open,
        };
        let target = focus_recovery_target(self.last_focus_area, availability);
        if self.apply_recovery_target(target, &rows, window, cx) {
            sync_focus_origin(window, cx);
            return;
        }
        if let Some(ancestor) = window.focus_lost_restore_target(cx) {
            window.focus(&ancestor, cx);
            sync_focus_origin(window, cx);
            return;
        }
        if self.root_focus.is_rendered(window) {
            window.focus(&self.root_focus, cx);
            sync_focus_origin(window, cx);
        }
    }

    fn classify_focus_area(
        &self,
        focused: &FocusHandle,
        window: &Window,
        cx: &Context<Self>,
    ) -> FocusArea {
        if self.settings_ui.screen.read(cx).is_open() {
            let dialog_open = self
                .settings_ui
                .screen
                .read_with(cx, |screen, cx| screen.dialog_is_open(cx));
            return if dialog_open {
                FocusArea::SettingsDialog
            } else {
                FocusArea::SettingsScreen
            };
        }
        if self.add_step.read(cx).is_open() {
            return FocusArea::AddStepDialog;
        }
        if let Some(index) = self.sidebar_row_index_for_handle(focused) {
            return FocusArea::SidebarRow { index };
        }
        if focused == self.new_thread_button_focus() || focused == &self.settings_ui.sidebar_focus {
            return FocusArea::SidebarControl;
        }
        if self.timeline.read(cx).owns_focus_handle(focused, cx) {
            return FocusArea::Timeline;
        }
        if self.is_composer_focus(focused, cx) {
            return FocusArea::Composer;
        }
        if self.work_panel.panel_focus.contains_focused(window, cx)
            || focused == &self.work_panel.toggle_focus
        {
            return FocusArea::WorkPanel;
        }
        if focused == &self.sidebar_toggle_focus
            || focused == &self.minimize_focus
            || focused == &self.maximize_focus
            || focused == &self.close_focus
        {
            return FocusArea::TopBar;
        }
        FocusArea::Other
    }

    fn is_composer_focus(&self, focused: &FocusHandle, cx: &Context<Self>) -> bool {
        if self.active_composer_focus(cx).as_ref() == Some(focused) {
            return true;
        }
        focused == &self.composer.chooser_focus
            || focused == &self.composer.mode_focus
            || focused == &self.composer.send_focus
            || focused == &self.stop.emergency_focus
    }

    fn active_composer_focus(&self, cx: &Context<Self>) -> Option<FocusHandle> {
        if !self.route_has_composer() {
            return None;
        }
        self.drafts
            .composer
            .as_ref()
            .map(|composer| composer.read_with(cx, |composer, cx| composer.focus_handle(cx)))
    }

    fn apply_recovery_target(
        &mut self,
        target: RecoveryTarget,
        rows: &[SidebarRowEntry],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match target {
            RecoveryTarget::Composer => self.focus_composer_fallback(window, cx),
            RecoveryTarget::SidebarRow(index) => {
                self.focus_sidebar_row_entry(rows.get(index), window, cx)
            }
            RecoveryTarget::SidebarFallback => self.focus_sidebar_fallback(window, cx),
            RecoveryTarget::WorkPanelFallback => self.focus_work_panel_fallback(window, cx),
            RecoveryTarget::TopBarFallback => self.focus_top_bar_fallback(window, cx),
            RecoveryTarget::SettingsDialogFallback => {
                let screen = self.settings_ui.screen.clone();
                screen.update(cx, |screen, cx| screen.focus_dialog_fallback(window, cx))
            }
            RecoveryTarget::SettingsScreenFallback => {
                let screen = self.settings_ui.screen.clone();
                screen.update(cx, |screen, cx| screen.focus_fallback(window, cx))
            }
            RecoveryTarget::AddStepFallback => {
                let step = self.add_step.clone();
                step.update(cx, |step, cx| step.focus_fallback(window, cx))
            }
            RecoveryTarget::AreaOrRoot => false,
        }
    }

    fn focus_composer_fallback(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(handle) = self.active_composer_focus(cx) else {
            return false;
        };
        if !handle.is_rendered(window) {
            return false;
        }
        window.focus(&handle, cx);
        self.last_focus_area = FocusArea::Composer;
        true
    }

    fn focus_sidebar_row_entry(
        &mut self,
        entry: Option<&SidebarRowEntry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(entry) = entry else {
            return false;
        };
        let handle = self.sidebar_row_focus(entry.row_key.clone(), window, cx);
        self.thread_list
            .scroll_handle
            .scroll_to_item(entry.list_index, ScrollStrategy::Nearest);
        window.focus(&handle, cx);
        cx.notify();
        true
    }

    fn focus_sidebar_fallback(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        for handle in [
            self.new_thread_button_focus(),
            &self.settings_ui.sidebar_focus,
            &self.sidebar_toggle_focus,
        ] {
            if handle.is_rendered(window) {
                window.focus(handle, cx);
                return true;
            }
        }
        false
    }

    fn focus_work_panel_fallback(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(tab) = self
            .work_panel
            .tab_focuses
            .values()
            .find(|pair| pair.tab.is_rendered(window))
        {
            window.focus(&tab.tab, cx);
            return true;
        }
        for handle in [&self.work_panel.panel_focus, &self.work_panel.toggle_focus] {
            if handle.is_rendered(window) {
                window.focus(handle, cx);
                return true;
            }
        }
        false
    }

    fn focus_top_bar_fallback(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        for handle in [
            &self.sidebar_toggle_focus,
            &self.minimize_focus,
            &self.maximize_focus,
            &self.close_focus,
        ] {
            if handle.is_rendered(window) {
                window.focus(handle, cx);
                return true;
            }
        }
        false
    }

    fn step_sidebar_tab(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.frame.view().sidebar == SidebarMode::Nothing {
            return false;
        }
        let rows = self.sidebar_interactive_rows();
        if rows.is_empty() {
            return false;
        }
        let Some(focused) = window.focused(cx) else {
            return false;
        };
        let target = if let Some(index) = self.sidebar_row_index_for_handle(&focused) {
            if backwards {
                index.checked_sub(1).and_then(|next| rows.get(next))
            } else {
                rows.get(index + 1)
            }
        } else if !backwards && focused == *self.new_thread_button_focus() {
            rows.first()
        } else if backwards && focused == self.settings_ui.sidebar_focus {
            rows.last()
        } else {
            None
        };
        let Some(entry) = target else {
            return false;
        };
        let moved = self.focus_sidebar_row_entry(Some(entry), window, cx);
        if moved {
            record_keyboard_focus_step(window, cx);
        }
        moved
    }

    fn scroll_focused_sidebar_row_into_view(&self, window: &Window, cx: &Context<Self>) {
        let Some(focused) = window.focused(cx) else {
            return;
        };
        let rows = self.sidebar_interactive_rows();
        let Some(index) = self.sidebar_row_index_for_handle(&focused) else {
            return;
        };
        if let Some(entry) = rows.get(index) {
            self.thread_list
                .scroll_handle
                .scroll_to_item(entry.list_index, ScrollStrategy::Nearest);
        }
    }

    fn sidebar_interactive_rows(&self) -> Vec<SidebarRowEntry> {
        let draft_keys: Vec<String> = self.thread_list.drafts.row_keys().collect();
        let draft_count = draft_keys.len();
        let mut entries = Vec::with_capacity(draft_count + self.thread_list.rows.len());
        for (index, row_key) in draft_keys.into_iter().enumerate() {
            entries.push(SidebarRowEntry {
                row_key,
                list_index: index,
            });
        }
        let separator = usize::from(draft_count > 0 && !self.thread_list.rows.is_empty());
        let thread_offset = draft_count + separator;
        for (index, row) in self.thread_list.rows.iter().enumerate() {
            entries.push(SidebarRowEntry {
                row_key: thread_row_id(&row.thread_id),
                list_index: thread_offset + index,
            });
        }
        entries
    }

    fn sidebar_row_index_for_handle(&self, handle: &FocusHandle) -> Option<usize> {
        let rows = self.sidebar_interactive_rows();
        rows.iter().position(|entry| {
            self.thread_list
                .focus_handles
                .get(&entry.row_key)
                .is_some_and(|candidate| candidate == handle)
        })
    }
}
